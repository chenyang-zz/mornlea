use super::{
    COMPLETED_BOUND_BYTES, MeshWorker, PENDING_BOUND_BYTES, PreparedSection, SectionId, Submit,
    Take, cost_bytes,
};
use crate::abi;
use crate::quad_decode::{
    self, CUTOUT_MATERIAL_LEAVES, PLANT_MATERIAL_SHORT_GRASS, SectionGeometry, TestQuad,
    WATER_MATERIAL,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Generous but finite bound for every poll in this suite; a correct
/// worker settles in milliseconds, so hitting this deadline is a bug
/// report, not a race.
const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_STEP: Duration = Duration::from_millis(1);

/// Sentinel word the panicking decode seam aborts on; no fixture word
/// equals it because the seam panics before decode runs.
const POISON_WORD: u64 = 0x0DEA_D000_0000_0001;

/// Bound-filling tests retain one maximal batch of expanded geometry
/// (roughly a hundred mebibytes); serialize them so parallel test
/// threads do not multiply that peak. Poisoning recovery keeps one
/// failing heavy test from masking the real failure in the next.
static HEAVY: Mutex<()> = Mutex::new(());

fn heavy_ticket() -> std::sync::MutexGuard<'static, ()> {
    HEAVY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Deterministic worker-thread coordination: a decode seam parks
/// inside the gate until the test opens it, so tests control exactly
/// when the in-flight job completes without sleep-based races.
/// `entered` and `finished` make the park and its release observable.
#[derive(Clone, Default)]
struct Gate {
    inner: Arc<GateInner>,
}

#[derive(Default)]
struct GateInner {
    open: Mutex<bool>,
    entered: AtomicBool,
    finished: AtomicBool,
    changed: Condvar,
}

impl Gate {
    /// The gated decode: record entry, park until opened (bounded, so
    /// a broken test fails instead of hanging), then decode for real.
    fn decode(&self, packed: &[u64]) -> Result<SectionGeometry, u32> {
        self.inner.entered.store(true, Ordering::SeqCst);
        let mut open = self.inner.open.lock().expect("gate lock");
        let deadline = Instant::now() + TEST_TIMEOUT;
        while !*open {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let (guard, _timed_out) = self
                .inner
                .changed
                .wait_timeout(open, remaining)
                .expect("gate lock");
            open = guard;
            if !*open && Instant::now() >= deadline {
                // A broken flow parked forever; proceed so the missing
                // assertions fail with a message instead of a hang.
                break;
            }
        }
        drop(open);
        self.inner.finished.store(true, Ordering::SeqCst);
        quad_decode::decode_section(packed)
    }

    fn open(&self) {
        let mut open = self.inner.open.lock().expect("gate lock");
        *open = true;
        self.inner.changed.notify_all();
    }

    fn entered(&self) -> bool {
        self.inner.entered.load(Ordering::SeqCst)
    }

    fn finished(&self) -> bool {
        self.inner.finished.load(Ordering::SeqCst)
    }
}

fn gated_worker() -> (MeshWorker, Gate) {
    let gate = Gate::default();
    let decode_gate = gate.clone();
    let worker = MeshWorker::with_decode(Box::new(move |packed| decode_gate.decode(packed)))
        .expect("gated worker starts");
    (worker, gate)
}

fn panicking_worker() -> MeshWorker {
    MeshWorker::with_decode(Box::new(|packed: &[u64]| {
        if packed.contains(&POISON_WORD) {
            panic!("mesh_worker panic-isolation probe");
        }
        quad_decode::decode_section(packed)
    }))
    .expect("panicking worker starts")
}

/// Fixture quads shared with the decode tests: the bit-layout
/// knowledge lives once in `TestQuad::pack`.
fn stone_quad() -> u64 {
    TestQuad::default().pack()
}

fn leaves_quad() -> u64 {
    TestQuad {
        material: CUTOUT_MATERIAL_LEAVES,
        w: 2,
        h: 1,
        ..TestQuad::default()
    }
    .pack()
}

fn water_quad() -> u64 {
    TestQuad {
        material: WATER_MATERIAL,
        corners: [8, 9, 10, 11],
        ..TestQuad::default()
    }
    .pack()
}

fn grass_quad() -> u64 {
    TestQuad {
        face: 6,
        material: PLANT_MATERIAL_SHORT_GRASS,
        ..TestQuad::default()
    }
    .pack()
}

fn section(x: i32, revision: u64) -> SectionId {
    SectionId {
        dimension: if x < 0 { 1 } else { 0 },
        x,
        y: -1,
        z: 2,
        revision,
    }
}

/// Poll `try_take` until `expected` results arrived, failing with a
/// clear message at the deadline instead of hanging.
fn drain(worker: &MeshWorker, expected: usize) -> Vec<PreparedSection> {
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut collected = Vec::new();
    while collected.len() < expected {
        match worker.try_take() {
            Take::Output(prepared) => collected.push(prepared),
            Take::Empty => {
                assert!(
                    Instant::now() < deadline,
                    "mesh_worker drained {}/{} results before the deadline",
                    collected.len(),
                    expected
                );
                thread::sleep(POLL_STEP);
            }
            Take::Closed => panic!("mesh_worker closed with {expected} results pending"),
        }
    }
    collected
}

/// Poll a structural predicate until it holds, with a finite deadline
/// and a named failure message.
fn poll_until(probe: impl Fn() -> bool, what: &str) {
    let deadline = Instant::now() + TEST_TIMEOUT;
    while !probe() {
        assert!(
            Instant::now() < deadline,
            "mesh_worker timed out waiting for {what}"
        );
        thread::sleep(POLL_STEP);
    }
}

/// Fill both queues to exactly the frozen bound: 21 maximal sections
/// plus one 8192-quad section is 524,288 packed quads — one maximal
/// world batch. Waits until the worker parked every result in the
/// completed queue and drained the pending queue, so the caller
/// observes a deterministically full completed queue. Returns the
/// submitted ids in order.
fn fill_to_bound(worker: &MeshWorker) -> Vec<SectionId> {
    let maximal = abi::MAX_SECTION_MESH_QUADS as usize;
    let mut ids = Vec::with_capacity(22);
    for index in 0..21i32 {
        let id = section(index, u64::try_from(index).expect("index fits") + 1);
        let packed = vec![stone_quad(); maximal];
        assert!(
            matches!(worker.try_submit(9, id, packed), Submit::Queued),
            "maximal section {index} must fit the pending bound"
        );
        ids.push(id);
    }
    let tail = section(21, 22);
    let packed = vec![stone_quad(); 8192];
    assert!(matches!(worker.try_submit(9, tail, packed), Submit::Queued));
    ids.push(tail);
    poll_until(
        || {
            let facts = worker.facts();
            facts.pending_jobs == 0 && facts.completed_bytes == COMPLETED_BOUND_BYTES
        },
        "the completed queue to reach the frozen bound",
    );
    ids
}

#[test]
fn mesh_worker_pins_queue_bounds_to_the_frozen_batch_limits() {
    // Both bounds derive from the frozen maximal world batch: the
    // presentation contract's 4 MiB packed payload ceiling.
    assert_eq!(abi::MAX_WORLD_BATCH_QUADS, 524_288);
    assert_eq!(PENDING_BOUND_BYTES, 4 * 1024 * 1024);
    assert_eq!(COMPLETED_BOUND_BYTES, PENDING_BOUND_BYTES);
    // Accounting is in packed-quad bytes and every entry costs at
    // least one quad, so degenerate streams cannot ride for free.
    assert_eq!(cost_bytes(0), quad_decode::QUAD_BYTES);
    assert_eq!(cost_bytes(7), 7 * quad_decode::QUAD_BYTES);
    assert_eq!(
        cost_bytes(abi::MAX_WORLD_BATCH_QUADS as usize),
        PENDING_BOUND_BYTES
    );
}

#[test]
fn mesh_worker_prepares_sections_end_to_end_in_submit_order() {
    let worker = MeshWorker::new().expect("worker starts");
    let first = vec![stone_quad(), leaves_quad()];
    let second = vec![leaves_quad(), water_quad()];
    let third = vec![grass_quad()];
    for (index, packed) in [first, second, third].into_iter().enumerate() {
        assert!(
            matches!(
                worker.try_submit(2, section(index as i32, 7), packed),
                Submit::Queued
            ),
            "section {index} must queue"
        );
    }
    let collected = drain(&worker, 3);
    for (index, prepared) in collected.iter().enumerate() {
        assert_eq!(prepared.id, section(index as i32, 7), "FIFO order");
        assert_eq!(prepared.epoch, 2);
    }
    assert_eq!(collected[0].input_quads, 2);
    assert_eq!(collected[1].input_quads, 2);
    assert_eq!(collected[2].input_quads, 1);

    let one = collected[0].outcome.as_ref().expect("stone+leaves decode");
    assert_eq!(one.opaque.vertices.len(), 4);
    assert_eq!(one.opaque.indices.len(), 6);
    assert_eq!(one.cutout.vertices.len(), 4);
    assert!(one.water.vertices.is_empty());

    let two = collected[1].outcome.as_ref().expect("leaves+water decode");
    assert_eq!(two.cutout.vertices.len(), 4);
    assert_eq!(two.water.vertices.len(), 4);
    assert_eq!(two.water.vertices[0].layer, WATER_MATERIAL);
    assert!(two.opaque.vertices.is_empty());

    let three = collected[2].outcome.as_ref().expect("grass decode");
    assert_eq!(three.cutout.vertices.len(), 4);
    assert!(three.opaque.vertices.is_empty() && three.water.vertices.is_empty());
    worker.close();
}

#[test]
fn mesh_worker_full_pending_queue_answers_full_and_never_drops() {
    let _heavy = heavy_ticket();
    let (worker, gate) = gated_worker();
    // Park the worker on the first job so the pending queue fills
    // deterministically while nothing is decoded.
    let maximal = abi::MAX_SECTION_MESH_QUADS as usize;
    assert!(matches!(
        worker.try_submit(4, section(0, 1), vec![stone_quad(); maximal]),
        Submit::Queued
    ));
    poll_until(
        || gate.entered(),
        "the gated worker to pick up the first job",
    );

    // 21 maximal sections plus one 8192-quad section fill the pending
    // queue to exactly the frozen bound.
    let mut expected = vec![section(0, 1)];
    for index in 1..=21i32 {
        let id = section(index, u64::try_from(index).expect("index fits"));
        assert!(matches!(
            worker.try_submit(4, id, vec![stone_quad(); maximal]),
            Submit::Queued
        ));
        expected.push(id);
    }
    let tail = section(22, 23);
    assert!(matches!(
        worker.try_submit(4, tail, vec![stone_quad(); 8192]),
        Submit::Queued
    ));
    expected.push(tail);

    // One more quad does not fit: Full, with the payload handed back
    // untouched so the caller can retry without re-copying.
    let rejected_id = section(23, 9);
    match worker.try_submit(4, rejected_id, vec![grass_quad()]) {
        Submit::Full { packed } => assert_eq!(packed, vec![grass_quad()]),
        other => panic!("expected Submit::Full, got {other:?}"),
    }
    let facts = worker.facts();
    assert_eq!(facts.pending_bytes, PENDING_BOUND_BYTES);
    assert_eq!(facts.pending_jobs, 22);

    // No silent drop: opening the gate surfaces every accepted job in
    // submit order, and the rejected payload retries successfully
    // once capacity frees.
    gate.open();
    let collected = drain(&worker, expected.len());
    for (prepared, want) in collected.iter().zip(&expected) {
        assert_eq!(&prepared.id, want, "accepted jobs surface in order");
        assert_eq!(prepared.epoch, 4);
    }
    let geometry = collected[0]
        .outcome
        .as_ref()
        .expect("the parked maximal section decodes");
    assert_eq!(geometry.opaque.vertices.len(), maximal * 4);
    assert!(matches!(
        worker.try_submit(4, rejected_id, vec![grass_quad()]),
        Submit::Queued
    ));
    let tail_result = drain(&worker, 1);
    assert_eq!(tail_result[0].id, rejected_id);
    worker.close();
}

#[test]
fn mesh_worker_results_backpressure_parks_the_worker_until_drained() {
    let _heavy = heavy_ticket();
    let worker = MeshWorker::new().expect("worker starts");
    let ids = fill_to_bound(&worker);

    // The pending queue is empty and the completed queue exactly
    // full, so one more accepted job cannot be published until the
    // consumer frees capacity.
    let extra = section(99, 1);
    assert!(matches!(
        worker.try_submit(9, extra, vec![water_quad()]),
        Submit::Queued
    ));
    poll_until(
        || worker.facts().result_waits > 0,
        "the worker to park on results capacity",
    );
    let facts = worker.facts();
    assert_eq!(facts.pending_jobs, 0, "the extra job was decoded");
    assert_eq!(facts.completed_jobs, ids.len());
    assert_eq!(facts.completed_bytes, COMPLETED_BOUND_BYTES);

    // Draining the oldest result frees a maximal section of capacity
    // and the parked worker publishes the waiting result.
    match worker.try_take() {
        Take::Output(prepared) => assert_eq!(prepared.id, ids[0]),
        other => panic!("expected the oldest result, got {other:?}"),
    }
    let rest = drain(&worker, ids.len());
    assert_eq!(rest.len(), ids.len());
    let last = rest.last().expect("the extra result surfaces");
    assert_eq!(last.id, extra);
    let geometry = last.outcome.as_ref().expect("the water section decodes");
    assert_eq!(geometry.water.vertices.len(), 4);
    assert!(geometry.opaque.vertices.is_empty());
    worker.close();
}

#[test]
fn mesh_worker_close_unblocks_a_worker_parked_on_results_capacity() {
    let _heavy = heavy_ticket();
    let worker = MeshWorker::new().expect("worker starts");
    fill_to_bound(&worker);
    assert!(matches!(
        worker.try_submit(9, section(7, 1), vec![stone_quad()]),
        Submit::Queued
    ));
    poll_until(
        || worker.facts().result_waits > 0,
        "the worker to park on results capacity",
    );
    // Close discards everything and must join the parked worker
    // instead of deadlocking against the capacity wait.
    worker.close();
    assert!(matches!(worker.try_take(), Take::Closed));
}

#[test]
fn mesh_worker_cancel_pending_discards_queued_jobs_and_retires_the_epoch() {
    let (worker, gate) = gated_worker();
    assert!(matches!(
        worker.try_submit(5, section(0, 1), vec![stone_quad(); 3]),
        Submit::Queued
    ));
    poll_until(
        || gate.entered(),
        "the gated worker to pick up the in-flight job",
    );
    for index in 1..=3i32 {
        assert!(matches!(
            worker.try_submit(5, section(index, 2), vec![stone_quad()]),
            Submit::Queued
        ));
    }
    // Three queued jobs of the epoch are discarded; the in-flight job
    // keeps running by contract.
    assert_eq!(worker.cancel_pending(5), Ok(3));
    let facts = worker.facts();
    assert_eq!(facts.pending_jobs, 0);
    assert_eq!(facts.pending_bytes, 0);

    // The in-flight decode completes, but a retired epoch's result
    // never surfaces — and a same-epoch resubmit is discarded too.
    gate.open();
    poll_until(|| gate.finished(), "the in-flight decode to complete");
    assert!(matches!(
        worker.try_submit(5, section(9, 2), vec![stone_quad()]),
        Submit::Queued
    ));
    // A newer epoch resumes surfacing; FIFO ordering means its result
    // can only exist after both retired-epoch jobs were processed.
    let fresh = section(10, 1);
    assert!(matches!(
        worker.try_submit(6, fresh, vec![stone_quad()]),
        Submit::Queued
    ));
    let collected = drain(&worker, 1);
    assert_eq!(collected[0].id, fresh);
    assert_eq!(collected[0].epoch, 6);
    // Cancelling an epoch with nothing queued discards nothing.
    assert_eq!(worker.cancel_pending(6), Ok(0));
    worker.close();
}

#[test]
fn mesh_worker_discards_results_of_superseded_epochs() {
    let worker = MeshWorker::new().expect("worker starts");
    let current = section(0, 1);
    assert!(matches!(
        worker.try_submit(2, current, vec![stone_quad()]),
        Submit::Queued
    ));
    let surfaced = drain(&worker, 1);
    assert_eq!(surfaced[0].id, current);
    assert_eq!(surfaced[0].epoch, 2);

    // A stale submit is accepted and never surfaces: the new-epoch
    // sweep may drop it from pending before decode, or the worker may
    // complete it and discard it at publication — both interleavings
    // satisfy this assertion, and the gated sweep test pins the
    // publication-discard path specifically.
    assert!(matches!(
        worker.try_submit(1, section(1, 1), vec![stone_quad()]),
        Submit::Queued
    ));
    let fresh = section(2, 1);
    assert!(matches!(
        worker.try_submit(3, fresh, vec![stone_quad()]),
        Submit::Queued
    ));
    let collected = drain(&worker, 1);
    assert_eq!(collected[0].id, fresh);
    assert_eq!(collected[0].epoch, 3);
    let facts = worker.facts();
    assert_eq!(facts.pending_jobs, 0);
    assert_eq!(facts.completed_jobs, 0);
    worker.close();
}

#[test]
fn mesh_worker_new_epoch_sweeps_queued_prior_state() {
    let (worker, gate) = gated_worker();
    assert!(matches!(
        worker.try_submit(4, section(0, 1), vec![stone_quad(); 2]),
        Submit::Queued
    ));
    poll_until(
        || gate.entered(),
        "the gated worker to pick up the in-flight job",
    );
    assert!(matches!(
        worker.try_submit(4, section(1, 1), vec![stone_quad()]),
        Submit::Queued
    ));
    // A new session epoch invalidates prior state: the queued
    // epoch-4 job is swept on submit, leaving only the new job.
    let fresh = section(2, 1);
    assert!(matches!(
        worker.try_submit(5, fresh, vec![stone_quad()]),
        Submit::Queued
    ));
    let facts = worker.facts();
    assert_eq!(facts.pending_jobs, 1);
    assert_eq!(facts.pending_bytes, quad_decode::QUAD_BYTES);

    // The in-flight epoch-4 job completes but is discarded (its
    // epoch is superseded); only the epoch-5 job surfaces.
    gate.open();
    let collected = drain(&worker, 1);
    assert_eq!(collected[0].id, fresh);
    assert_eq!(collected[0].epoch, 5);
    worker.close();
}

#[test]
fn mesh_worker_surfaces_decode_failures_as_error_results() {
    let worker = MeshWorker::new().expect("worker starts");
    let invalid_batch = vec![stone_quad(), stone_quad() | 1 << 63];
    assert!(matches!(
        worker.try_submit(1, section(0, 1), invalid_batch),
        Submit::Queued
    ));
    // An empty payload is not an upsert: decode fails closed.
    assert!(matches!(
        worker.try_submit(1, section(1, 1), Vec::new()),
        Submit::Queued
    ));
    // A payload above the frozen per-section quad limit decodes to an
    // error result (the whole-batch quad budget is stricter still:
    // a payload that large can never enter the pending queue, because
    // submit answers Full at the byte bound — the worker-side batch
    // guard stays the invariant that fails first if that ever drifts).
    let over_section = vec![stone_quad(); abi::MAX_SECTION_MESH_QUADS as usize + 1];
    assert!(matches!(
        worker.try_submit(1, section(2, 1), over_section),
        Submit::Queued
    ));
    assert!(matches!(
        worker.try_submit(1, section(3, 1), vec![stone_quad()]),
        Submit::Queued
    ));
    let collected = drain(&worker, 4);
    for (index, prepared) in collected.iter().enumerate().take(3) {
        assert_eq!(
            prepared.outcome,
            Err(abi::STATUS_INTERNAL),
            "failing job {index} surfaces its error word"
        );
    }
    assert_eq!(
        collected[0].input_quads, 2,
        "error results keep their input accounting"
    );
    assert_eq!(collected[1].input_quads, 0);
    assert_eq!(
        collected[2].input_quads,
        abi::MAX_SECTION_MESH_QUADS as usize + 1
    );
    let geometry = collected[3]
        .outcome
        .as_ref()
        .expect("the valid job still decodes after failures");
    assert_eq!(geometry.opaque.vertices.len(), 4);
    worker.close();
}

#[test]
fn mesh_worker_converts_panicking_jobs_and_keeps_serving() {
    let worker = panicking_worker();
    assert!(matches!(
        worker.try_submit(1, section(0, 1), vec![POISON_WORD]),
        Submit::Queued
    ));
    let survivor = section(1, 1);
    assert!(matches!(
        worker.try_submit(1, survivor, vec![stone_quad()]),
        Submit::Queued
    ));
    let collected = drain(&worker, 2);
    assert_eq!(
        collected[0].outcome,
        Err(abi::STATUS_PANIC),
        "the panic surfaces as that job's stable error word"
    );
    assert_eq!(collected[1].id, survivor);
    assert!(collected[1].outcome.is_ok(), "the worker kept serving");
    worker.close();
}

#[test]
fn mesh_worker_close_waits_for_the_in_flight_job_then_settles() {
    let (worker, gate) = gated_worker();
    assert!(matches!(
        worker.try_submit(1, section(0, 1), vec![stone_quad(); 4]),
        Submit::Queued
    ));
    poll_until(
        || gate.entered(),
        "the gated worker to pick up the in-flight job",
    );

    // Close runs on a helper thread because it must join the worker,
    // and the in-flight decode is still parked: close cannot return
    // yet by contract, which this bounded window observes.
    let worker = Arc::new(worker);
    let closer = {
        let worker = Arc::clone(&worker);
        thread::spawn(move || worker.close())
    };
    let window = Instant::now() + Duration::from_millis(150);
    while Instant::now() < window {
        assert!(
            !closer.is_finished(),
            "close returned while the in-flight decode was still parked"
        );
        thread::sleep(POLL_STEP);
    }
    // Releasing the decode lets the worker exit and close join it.
    gate.open();
    poll_until(
        || closer.is_finished(),
        "close to join the in-flight decode",
    );
    closer.join().expect("close thread");

    // Idempotent: later calls return immediately with no thread left
    // to join, and every API answers its stable closed status.
    let start = Instant::now();
    worker.close();
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "a second close returns immediately"
    );
    assert!(matches!(
        worker.try_submit(1, section(1, 1), vec![stone_quad()]),
        Submit::Closed
    ));
    assert!(matches!(worker.try_take(), Take::Closed));
    assert_eq!(worker.cancel_pending(1), Err(abi::STATUS_INVALID_STATE));
    worker.close();
}

#[test]
fn mesh_worker_drop_without_close_still_joins_the_worker() {
    let (worker, gate) = gated_worker();
    assert!(matches!(
        worker.try_submit(1, section(0, 1), vec![stone_quad(); 2]),
        Submit::Queued
    ));
    poll_until(
        || gate.entered(),
        "the gated worker to pick up the in-flight job",
    );
    // Drop waits for the in-flight decode (it is `close`), so it
    // cannot return while the decode is parked — and once released,
    // it must complete instead of deadlocking or leaking the thread.
    let dropper = thread::spawn(move || drop(worker));
    let window = Instant::now() + Duration::from_millis(150);
    while Instant::now() < window {
        assert!(
            !dropper.is_finished(),
            "drop returned while the in-flight decode was still parked"
        );
        thread::sleep(POLL_STEP);
    }
    gate.open();
    poll_until(
        || dropper.is_finished(),
        "drop to join the in-flight decode",
    );
    dropper.join().expect("drop thread");
}

#[test]
fn mesh_worker_drops_retired_epoch_parked_under_backpressure() {
    let _heavy = heavy_ticket();
    let worker = MeshWorker::new().expect("worker starts");
    let filled = fill_to_bound(&worker);
    assert!(matches!(
        worker.try_submit(9, section(99, 1), vec![water_quad()]),
        Submit::Queued
    ));
    poll_until(
        || worker.facts().result_waits > 0,
        "the worker to park on results capacity",
    );

    assert_eq!(worker.cancel_pending(9), Ok(0));
    for _ in 0..filled.len() {
        assert!(matches!(worker.try_take(), Take::Output(p) if p.epoch == 9));
    }

    let fresh = section(100, 1);
    assert!(matches!(
        worker.try_submit(10, fresh, vec![stone_quad()]),
        Submit::Queued
    ));
    let collected = drain(&worker, 1);
    assert_eq!(collected[0].epoch, 10);
    assert_eq!(collected[0].id, fresh);
    assert!(matches!(worker.try_take(), Take::Empty));
    worker.close();
}
