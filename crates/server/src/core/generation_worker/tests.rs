use super::*;
use domain::{ChunkPos, Dimension};
use std::sync::{Arc, Condvar, Mutex};

fn key(x: i32) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(x, 0),
    }
}
fn deadline() -> Deadline {
    Deadline::at(Instant::now() + Duration::from_secs(5))
}
fn expired() -> Deadline {
    Deadline::at(Instant::now())
}
type Entry = (thread::ThreadId, ChunkKey, u64);
type Gate = Arc<(Mutex<bool>, Condvar)>;
fn release(gate: &Gate) {
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
}
fn held_ok<T, E: std::fmt::Debug>(result: Result<T, E>, gate: &Gate) -> T {
    if result.is_err() {
        release(gate);
    }
    result.expect("held operation returned successfully")
}
struct ReleaseOnDrop(Gate);
impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        release(&self.0);
    }
}
struct HeldActualCpuOperation {
    native: Native,
    gate: Gate,
    entered: mpsc::Sender<Entry>,
}
impl GenerateOperation for HeldActualCpuOperation {
    fn generate(&mut self, key: ChunkKey, generation: u64) -> Result<PreparedChunk, ServerError> {
        self.entered
            .send((thread::current().id(), key, generation))
            .unwrap();
        let held = self.gate.0.lock().unwrap();
        drop(self.gate.1.wait_while(held, |open| !*open).unwrap());
        self.native.generate(key, generation)
    }
}
fn gated(workers: usize) -> (GenerationPool, Gate, mpsc::Receiver<Entry>) {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (tx, rx) = mpsc::channel();
    let operations = (0..workers)
        .map(|_| {
            Box::new(HeldActualCpuOperation {
                native: Native(
                    ChunkGenerator::try_new(
                        domain::WorldGenSettings::with_defaults(42),
                        domain::ChunkPos::new(0, 0),
                        false,
                    )
                    .unwrap(),
                ),
                gate: gate.clone(),
                entered: tx.clone(),
            }) as Box<dyn GenerateOperation>
        })
        .collect();
    (
        GenerationPool::from_operations(operations).unwrap(),
        gate,
        rx,
    )
}
fn entered(rx: &mpsc::Receiver<Entry>, gate: &Gate) -> Entry {
    let result = rx.recv_timeout(Duration::from_secs(5));
    if result.is_err() {
        release(gate);
    }
    result.expect("actual CPU operation entered")
}
fn ready(pool: &mut GenerationPool, request: ChunkRequestId) -> PreparedChunk {
    pool.wait(deadline()).expect("actual completion");
    match pool.poll_generation(request) {
        GenerationPoll::Ready(value) => value,
        _ => panic!("expected actual prepared result"),
    }
}

#[test]
fn held_actual_generation_returns_to_submitter_before_release() {
    let (pool, gate, entries) = gated(1);
    let (returned_tx, returned_rx) = mpsc::channel();
    let submitter_gate = gate.clone();
    let submitter = thread::spawn(move || {
        let mut pool = pool;
        let request = held_ok(pool.start_generation(key(0), 1), &submitter_gate);
        let driven = pool.drive();
        let pending = matches!(pool.poll_generation(request), GenerationPoll::Pending);
        returned_tx
            .send((pool, request, driven, pending, thread::current().id()))
            .ok();
    });
    let operation_thread = entered(&entries, &gate).0;
    let returned = returned_rx.recv_timeout(Duration::from_millis(50));
    release(&gate);
    submitter.join().expect("submitter joined");
    assert!(
        returned.is_ok(),
        "missing CPU handoff: synchronous actual generation holds submitter until gate release"
    );
    let (mut pool, request, driven, pending, submitter_thread) = returned.unwrap();
    assert_eq!(driven, 0);
    assert!(pending);
    assert_ne!(operation_thread, submitter_thread);
    assert_eq!(ready(&mut pool, request).key(), key(0));
    pool.close(deadline()).unwrap();
}

#[test]
fn capacity_charges_queued_started_and_completed_independent_requests() {
    let (mut pool, gate, entries) = gated(1);
    let _cleanup = ReleaseOnDrop(gate.clone());
    let first = held_ok(pool.start_generation(key(0), 1), &gate);
    entered(&entries, &gate);
    let mut ids = vec![first];
    for _ in 1..8 {
        ids.push(held_ok(pool.start_generation(key(0), 1), &gate));
    }
    let initial = (
        pool.queued_jobs(),
        pool.worker_jobs(),
        pool.held_completions(),
        pool.owned_jobs(),
    );
    let ninth = pool.start_generation(key(0), 1);
    held_ok(pool.cancel_generation(ids[1]), &gate);
    let replacement = held_ok(pool.start_generation(key(0), 1), &gate);
    ids[1] = replacement;
    release(&gate);
    pool.wait(deadline()).unwrap();
    let completed = (
        pool.queued_jobs(),
        pool.worker_jobs(),
        pool.held_completions(),
        pool.owned_jobs(),
    );
    assert_eq!(initial, (7, 1, 0, 8));
    assert_eq!(
        ninth,
        Err(ServerError::Capacity {
            resource: Resource::ChunkResults,
            limit: 8,
            observed: 9
        })
    );
    assert_eq!(completed, (0, 0, 8, 8));
    assert_eq!(entries.try_iter().count(), 7);
    let again = pool.start_generation(key(0), 1);
    assert_eq!(again, ninth);
    for request in ids {
        assert_eq!(ready(&mut pool, request).generation(), 1);
    }
    assert_eq!(pool.owned_jobs(), 0);
    assert!(matches!(
        pool.poll_generation(first),
        GenerationPoll::Pending
    ));
    pool.close(deadline()).unwrap();
}

#[test]
fn cancellation_suppresses_started_and_drops_completed_without_tombstones() {
    let (mut pool, gate, entries) = gated(1);
    let _cleanup = ReleaseOnDrop(gate.clone());
    let started = held_ok(pool.start_generation(key(0), 1), &gate);
    entered(&entries, &gate);
    let queued = held_ok(pool.start_generation(key(1), 2), &gate);
    held_ok(pool.cancel_generation(queued), &gate);
    held_ok(pool.cancel_generation(started), &gate);
    held_ok(pool.cancel_generation(started), &gate);
    let retained = (pool.worker_jobs(), pool.owned_jobs());
    let pending = matches!(pool.poll_generation(started), GenerationPoll::Pending);
    release(&gate);
    pool.wait(deadline()).unwrap();
    assert_eq!(retained, (1, 1));
    assert!(pending);
    assert!(entries.try_iter().next().is_none());
    assert_eq!(pool.owned_jobs(), 0);
    assert!(matches!(
        pool.poll_generation(started),
        GenerationPoll::Pending
    ));
    let complete = held_ok(pool.start_generation(key(2), 3), &gate);
    pool.wait(deadline()).unwrap();
    assert_eq!(pool.held_completions(), 1);
    held_ok(pool.cancel_generation(complete), &gate);
    held_ok(pool.cancel_generation(complete), &gate);
    held_ok(
        pool.cancel_generation(ChunkRequestId::try_new(987).unwrap()),
        &gate,
    );
    assert_eq!(pool.owned_jobs(), 0);
    pool.close(deadline()).unwrap();
}

#[test]
fn expired_wait_and_close_retain_original_owner_until_real_reply_and_join() {
    let (mut pool, gate, entries) = gated(1);
    let _cleanup = ReleaseOnDrop(gate.clone());
    let request = held_ok(pool.start_generation(key(0), 1), &gate);
    let original = entered(&entries, &gate);
    let start = Instant::now();
    let waited = pool.wait(expired());
    let closed = pool.close(expired());
    let elapsed = start.elapsed();
    let ownership = (
        pool.worker_jobs(),
        pool.owned_jobs(),
        pool.workers[0].join.is_some(),
        pool.workers[0].sender.is_some(),
    );
    let refusal = pool.start_generation(key(0), 2);
    release(&gate);
    pool.close(deadline()).unwrap();
    assert_eq!(
        waited,
        Err(ServerError::Timeout {
            operation: Operation::Shutdown
        })
    );
    assert_eq!(
        closed,
        Err(ServerError::Timeout {
            operation: Operation::Close
        })
    );
    assert!(elapsed < Duration::from_millis(50));
    assert_eq!(ownership, (1, 1, true, true));
    assert_eq!(
        refusal,
        Err(ServerError::InvalidState {
            phase: ServerPhase::Closing
        })
    );
    assert_eq!(original.1, key(0));
    assert!(entries.try_iter().next().is_none());
    assert!(
        pool.workers
            .iter()
            .all(|w| w.join.is_none() && w.sender.is_none())
    );
    assert_eq!(pool.owned_jobs(), 0);
    assert!(matches!(
        pool.poll_generation(request),
        GenerationPoll::Pending
    ));
    assert_eq!(
        pool.start_generation(key(0), 1),
        Err(ServerError::InvalidState {
            phase: ServerPhase::Closed
        })
    );
    pool.close(expired()).unwrap();
}

#[test]
fn two_workers_bound_fanout_and_reuse_original_owners() {
    let (mut pool, gate, entries) = gated(2);
    let _cleanup = ReleaseOnDrop(gate.clone());
    let a = held_ok(pool.start_generation(key(1), 1), &gate);
    let b = held_ok(pool.start_generation(key(2), 2), &gate);
    let owner_a = entered(&entries, &gate).0;
    let owner_b = entered(&entries, &gate).0;
    let c = held_ok(pool.start_generation(key(3), 3), &gate);
    let occupancy = (pool.worker_jobs(), pool.queued_jobs());
    let extra = entries.try_recv().is_ok();
    release(&gate);
    pool.wait(deadline()).unwrap();
    let owner_c = entries.recv_timeout(Duration::from_secs(5)).unwrap().0;
    assert_ne!(owner_a, owner_b);
    assert_eq!(occupancy, (2, 1));
    assert!(!extra);
    assert!([owner_a, owner_b].contains(&owner_c));
    for (id, expected) in [(a, key(1)), (b, key(2)), (c, key(3))] {
        assert_eq!(ready(&mut pool, id).key(), expected);
    }
    pool.close(deadline()).unwrap();
}

#[test]
fn invalid_inputs_and_request_overflow_preserve_occupancy() {
    for count in [0, 3, usize::MAX] {
        assert!(matches!(
            GenerationPool::try_new(
                domain::WorldGenSettings::with_defaults(42),
                domain::ChunkPos::new(0, 0),
                false,
                count
            ),
            Err(ServerError::InvalidInput {
                field: "generation_workers"
            })
        ));
    }
    let mut pool = GenerationPool::try_new(
        domain::WorldGenSettings::with_defaults(42),
        domain::ChunkPos::new(0, 0),
        false,
        1,
    )
    .unwrap();
    assert_eq!(
        pool.start_generation(key(0), 0),
        Err(ServerError::InvalidInput {
            field: "chunk_generation"
        })
    );
    assert_eq!(pool.owned_jobs(), 0);
    assert_eq!(pool.last_request, 0);
    pool.last_request = u64::MAX;
    assert_eq!(
        pool.start_generation(key(0), 1),
        Err(ServerError::Internal {
            invariant: "generation request space"
        })
    );
    assert_eq!(pool.owned_jobs(), 0);
    pool.stop_new().unwrap();
    pool.stop_new().unwrap();
    assert_eq!(
        pool.start_generation(key(0), 1),
        Err(ServerError::InvalidState {
            phase: ServerPhase::Closing
        })
    );
    pool.close(deadline()).unwrap();
}

struct ScriptedActual {
    native: Native,
    attempt: usize,
}
impl GenerateOperation for ScriptedActual {
    fn generate(&mut self, k: ChunkKey, generation: u64) -> Result<PreparedChunk, ServerError> {
        self.attempt += 1;
        match self.attempt {
            1 => panic!("injected CPU panic"),
            2 => Err(ServerError::Internal {
                invariant: "injected generation error",
            }),
            3 => self.native.generate(k, generation + 1),
            4 => self.native.generate(key(99), generation),
            _ => self.native.generate(k, generation),
        }
    }
}
#[test]
fn panic_error_and_wrong_identity_fail_only_original_job_then_native_succeeds() {
    let mut pool = GenerationPool::from_operations(vec![Box::new(ScriptedActual {
        native: Native(
            ChunkGenerator::try_new(
                domain::WorldGenSettings::with_defaults(42),
                domain::ChunkPos::new(0, 0),
                false,
            )
            .unwrap(),
        ),
        attempt: 0,
    })])
    .unwrap();
    for expected in [
        ServerError::Internal {
            invariant: "generation owner panic",
        },
        ServerError::Internal {
            invariant: "injected generation error",
        },
        ServerError::InvalidInput {
            field: "generation result",
        },
        ServerError::InvalidInput {
            field: "generation result",
        },
    ] {
        let request = pool.start_generation(key(0), 7).unwrap();
        pool.wait(deadline()).unwrap();
        assert!(
            matches!(pool.poll_generation(request), GenerationPoll::Failed(error) if error == expected)
        );
        assert_eq!(pool.owned_jobs(), 0);
    }
    let actual = pool.start_generation(key(0), 8).unwrap();
    assert_eq!(ready(&mut pool, actual).generation(), 8);
    pool.close(deadline()).unwrap();
}

#[test]
fn full_command_channel_retains_fifo_queue_and_wait_refuses_false_quiescence() {
    let mut pool = GenerationPool::try_new(
        domain::WorldGenSettings::with_defaults(42),
        domain::ChunkPos::new(0, 0),
        false,
        1,
    )
    .unwrap();
    let (sender, commands) = mpsc::sync_channel(1);
    let (reply, _reply_rx) = mpsc::sync_channel(1);
    sender
        .try_send(Command {
            key: key(9),
            generation: 9,
            reply,
        })
        .unwrap();
    pool.workers[0].sender = Some(sender);
    let first = pool.start_generation(key(1), 1).unwrap();
    let second = pool.start_generation(key(2), 2).unwrap();
    assert_eq!(
        (pool.queued_jobs(), pool.worker_jobs(), pool.owned_jobs()),
        (2, 0, 2)
    );
    assert_eq!(pool.drive(), 0);
    assert_eq!(
        pool.wait(expired()),
        Err(ServerError::Timeout {
            operation: Operation::Shutdown
        })
    );
    assert_eq!(pool.requests[0].id, first);
    assert_eq!(pool.requests[1].id, second);
    commands.recv().unwrap();
    pool.drive();
    let dispatched = commands.recv().unwrap();
    assert_eq!((dispatched.key, dispatched.generation), (key(1), 1));
    drop(dispatched.reply);
    pool.drive();
    let dispatched = commands.recv().unwrap();
    assert_eq!((dispatched.key, dispatched.generation), (key(2), 2));
    drop(dispatched.reply);
    pool.drive();
    for request in [first, second] {
        assert!(matches!(
            pool.poll_generation(request),
            GenerationPoll::Failed(ServerError::Internal {
                invariant: "generation owner disconnected"
            })
        ));
    }
    assert_eq!(pool.owned_jobs(), 0);
    pool.close(deadline()).unwrap();
}

#[test]
fn disconnected_command_channel_keeps_original_request_failure() {
    let mut pool = GenerationPool::try_new(
        domain::WorldGenSettings::with_defaults(42),
        domain::ChunkPos::new(0, 0),
        false,
        1,
    )
    .unwrap();
    let (sender, commands) = mpsc::sync_channel(1);
    drop(commands);
    pool.workers[0].sender = Some(sender);
    let request = pool.start_generation(key(4), 12).unwrap();
    assert_eq!(
        (
            pool.requests[0].id,
            pool.requests[0].key,
            pool.requests[0].generation
        ),
        (request, key(4), 12)
    );
    assert!(matches!(
        pool.poll_generation(request),
        GenerationPoll::Failed(ServerError::Internal {
            invariant: "generation owner disconnected"
        })
    ));
    assert!(matches!(
        pool.poll_generation(request),
        GenerationPoll::Pending
    ));
    pool.close(deadline()).unwrap();
}

struct HeldDrop {
    native: Native,
    gate: Gate,
    entered: mpsc::Sender<()>,
}
impl GenerateOperation for HeldDrop {
    fn generate(&mut self, key: ChunkKey, generation: u64) -> Result<PreparedChunk, ServerError> {
        self.native.generate(key, generation)
    }
}
impl Drop for HeldDrop {
    fn drop(&mut self) {
        self.entered.send(()).ok();
        let held = self.gate.0.lock().unwrap();
        drop(self.gate.1.wait_while(held, |open| !*open).unwrap());
    }
}
#[test]
fn close_join_timeout_retains_disconnected_handle_and_retries_same_owner() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (entered_tx, entered_rx) = mpsc::channel();
    let mut pool = GenerationPool::from_operations(vec![Box::new(HeldDrop {
        native: Native(
            ChunkGenerator::try_new(
                domain::WorldGenSettings::with_defaults(42),
                domain::ChunkPos::new(0, 0),
                false,
            )
            .unwrap(),
        ),
        gate: gate.clone(),
        entered: entered_tx,
    })])
    .unwrap();
    let _cleanup = ReleaseOnDrop(gate.clone());
    let closed = pool.close(Deadline::at(Instant::now() + Duration::from_millis(10)));
    let entered = entered_rx.recv_timeout(Duration::from_secs(5));
    let retained = (
        pool.workers[0].sender.is_none(),
        pool.workers[0].join.is_some(),
        pool.closed,
    );
    release(&gate);
    pool.close(deadline()).unwrap();
    assert!(entered.is_ok());
    assert_eq!(
        closed,
        Err(ServerError::Timeout {
            operation: Operation::Close
        })
    );
    assert_eq!(retained, (true, true, false));
    assert!(pool.workers[0].join.is_none());
    assert!(pool.closed);
}

struct PanicDrop(Native);
impl GenerateOperation for PanicDrop {
    fn generate(&mut self, key: ChunkKey, generation: u64) -> Result<PreparedChunk, ServerError> {
        self.0.generate(key, generation)
    }
}
impl Drop for PanicDrop {
    fn drop(&mut self) {
        panic!("injected owner teardown panic");
    }
}
#[test]
fn join_panic_retains_failed_boundary_and_never_marks_closed() {
    let mut pool = GenerationPool::from_operations(vec![Box::new(PanicDrop(Native(
        ChunkGenerator::try_new(
            domain::WorldGenSettings::with_defaults(42),
            domain::ChunkPos::new(0, 0),
            false,
        )
        .unwrap(),
    )))])
    .unwrap();
    for _ in 0..2 {
        assert_eq!(
            pool.close(deadline()),
            Err(ServerError::Internal {
                invariant: "generation owner join"
            })
        );
        assert!(!pool.closed);
        assert!(pool.join_failed);
        assert_eq!(
            pool.start_generation(key(0), 1),
            Err(ServerError::InvalidState {
                phase: ServerPhase::Closing
            })
        );
    }
}

struct StepActual {
    native: Native,
    permits: mpsc::Receiver<()>,
    entered: mpsc::Sender<Entry>,
}
impl GenerateOperation for StepActual {
    fn generate(&mut self, key: ChunkKey, generation: u64) -> Result<PreparedChunk, ServerError> {
        self.entered
            .send((thread::current().id(), key, generation))
            .unwrap();
        self.permits.recv().ok();
        self.native.generate(key, generation)
    }
}
fn step_ok<T, E: std::fmt::Debug>(
    result: Result<T, E>,
    permit: &mut Option<mpsc::Sender<()>>,
) -> T {
    if result.is_err() {
        permit.take();
    }
    result.expect("stepped operation returned successfully")
}
#[test]
fn mixed_completed_started_queued_occupancy_and_actual_fifo_are_bounded() {
    let (permit_tx, permit_rx) = mpsc::channel();
    let (entered_tx, entered_rx) = mpsc::channel();
    let mut pool = GenerationPool::from_operations(vec![Box::new(StepActual {
        native: Native(
            ChunkGenerator::try_new(
                domain::WorldGenSettings::with_defaults(42),
                domain::ChunkPos::new(0, 0),
                false,
            )
            .unwrap(),
        ),
        permits: permit_rx,
        entered: entered_tx,
    })])
    .unwrap();
    let mut permit_tx = Some(permit_tx);
    let ids = (1..=8)
        .map(|generation| {
            step_ok(
                pool.start_generation(key(generation as i32), generation),
                &mut permit_tx,
            )
        })
        .collect::<Vec<_>>();
    let first = entered_rx.recv_timeout(Duration::from_secs(5));
    let sent = permit_tx.as_ref().unwrap().send(());
    step_ok(sent, &mut permit_tx);
    let until = Instant::now() + Duration::from_secs(5);
    while pool.held_completions() == 0 && Instant::now() < until {
        pool.drive();
        thread::sleep(Duration::from_millis(1));
    }
    let second = entered_rx.recv_timeout(Duration::from_secs(5));
    let occupancy = (
        pool.held_completions(),
        pool.worker_jobs(),
        pool.queued_jobs(),
        pool.owned_jobs(),
    );
    let refused = pool.start_generation(key(9), 9);
    drop(permit_tx);
    pool.wait(deadline()).unwrap();
    assert_eq!(occupancy, (1, 1, 6, 8));
    assert_eq!(
        refused,
        Err(ServerError::Capacity {
            resource: Resource::ChunkResults,
            limit: 8,
            observed: 9
        })
    );
    let mut observed = vec![first.unwrap().2, second.unwrap().2];
    observed.extend(entered_rx.try_iter().map(|entry| entry.2));
    assert_eq!(observed, (1..=8).collect::<Vec<_>>());
    for (index, id) in ids.into_iter().enumerate() {
        assert_eq!(ready(&mut pool, id).generation(), index as u64 + 1);
    }
    pool.close(deadline()).unwrap();
}
