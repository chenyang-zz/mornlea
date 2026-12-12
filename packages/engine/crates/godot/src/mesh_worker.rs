//! Bounded CPU mesh-prepare worker for the pilot Godot terrain path.
//!
//! Design decision 5 of the Godot client migration: after a valid
//! section-mesh batch arrives, the GDExtension performs bounded expansion
//! of packed quads, and that expansion must not consume unbounded
//! Godot-main-thread time. This module owns the prepare half of that
//! ruling: a single background `std::thread` turns one copied per-section
//! packed payload into owned per-surface vertex/index arrays through
//! `quad_decode`, and the Godot main thread later submits prepared arrays
//! under the terrain upload budget owned by the later budget work. Pure
//! data in, pure data out: no unsafe code, no Godot types, no bridge, no
//! RIDs, and no I/O. The only clock this module reads is the per-job
//! prepare-duration recording around the decode call — a reported
//! observation that never gates any queue, ordering, or budget decision.
//! Godot objects are main-thread-only by crate rule, so nothing here may
//! touch them.
//!
//! Threading model: exactly one worker thread. Expansion of one section
//! is bounded by the frozen per-section quad limit, and a single worker
//! keeps both queues FIFO, which is what makes submit order,
//! cancellation, and epoch discard decidable; a worker pool would add
//! ordering and lifetime complexity the pilot's correctness-first
//! terrain goal does not need.
//!
//! Ownership boundary: `try_submit` takes the packed payload by value.
//! `Queued` transfers the bytes to the worker, mirroring the project-wide
//! rule that a message and its slices are immutable after a successful
//! cross-thread send — the move enforces in the type system what the Go
//! rule documents, because the caller is left with nothing to mutate.
//! `Full` and `Closed` hand the payload back untouched, so a rejected
//! submit never drops work silently. Every surfaced result owns its
//! vertex and index arrays outright; nothing aliases worker-internal
//! state.
//!
//! Queue bounds: both queues are accounted in packed-quad bytes and
//! pinned to the frozen maximal world batch — `abi::MAX_WORLD_BATCH_QUADS`
//! eight-byte quads, exactly 4 MiB. The pending queue therefore holds at
//! most one maximal batch of packed input (the largest all-or-nothing
//! unit the frozen presentation contract can publish), and the completed
//! queue at most one maximal batch of expanded output, so retention is
//! tight against the contract instead of an arbitrary number. Every job
//! and result costs at least one quad's bytes, so degenerate streams —
//! for example repeated empty payloads, which decode rejects — cannot
//! occupy unbounded queue slots at zero cost.
//!
//! Backpressure: submission and consumption are both try-style and never
//! block (`Submit::Full` and `Take::Empty` are decidable answers; the
//! vocabulary mirrors the Go client's bounded mesh queues). When the
//! completed queue is at capacity the worker parks on the shared
//! condvar — backpressure lands on the worker thread, never on the
//! Godot main thread — and draining a result or closing the worker
//! unblocks it.
//!
//! Epoch rule: each job carries the world-family session epoch of the
//! `MCW1` batch it came from. A newer epoch on submit becomes current and
//! sweeps still-queued older-epoch jobs (a new session epoch invalidates
//! prior state). A result is surfaced only while its epoch is still
//! current and above every epoch retired by `cancel_pending`; a job
//! already in flight always runs its decode to completion, but its result
//! is discarded under the same rule. Submitting for an older epoch is
//! accepted and discarded the same way: the worker is a pipeline, not an
//! epoch validator — the producer's epochs are monotonic and the bridge
//! owns that contract.
//!
//! Panic isolation: the decode pipeline runs under `catch_unwind`, the
//! same boundary conversion the lifecycle module uses. A panicking job
//! surfaces as that job's stable `abi::STATUS_PANIC` error result, the
//! worker keeps serving, and no shared mutex can be poisoned because no
//! caller code ever runs under a lock (decodes happen lock-free on the
//! worker thread).
//!
//! Close contract: `close` is idempotent. The first call marks the state
//! closed, discards all pending jobs and completed results (close is
//! session teardown — the upload path stops caring about prepared
//! geometry), unblocks every worker wait, and joins the thread, so it may
//! wait for at most the in-flight section's bounded decode. After close,
//! every API answers its stable closed status (`Submit::Closed`,
//! `Take::Closed`, and `abi::STATUS_INVALID_STATE` from `cancel_pending`).
//! `Drop` performs the same close, so forgetting explicit teardown cannot
//! leak the thread or deadlock: the state lock is always released before
//! the join, and the closed flag plus notification unblock every wait.

// This module's `#![allow(dead_code)]` era ended when the bridge terrain
// surface became its production consumer: the terrain budget stage owns a
// worker through `MeshWorker::new`, so the service surface below is
// production code except for the explicitly `#[cfg(test)]` seams.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
pub(super) mod serve;
use serve::serve;

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

use crate::abi;
use crate::quad_decode::{self, SectionGeometry};

/// Pending-queue retention bound in packed-quad bytes: exactly the frozen
/// maximal world batch ([`abi::MAX_WORLD_BATCH_QUADS`] eight-byte quads,
/// 4 MiB). The producer publishes world state as all-or-nothing batches,
/// so one maximal batch is the largest pending set the frozen contract
/// can ever legitimately hand the worker; holding less would reject
/// submits of a legal batch, and holding more would be retention without
/// a producer-side counterpart.
pub(crate) const PENDING_BOUND_BYTES: usize =
    abi::MAX_WORLD_BATCH_QUADS as usize * quad_decode::QUAD_BYTES;

/// Completed-queue retention bound in packed-quad bytes, pinned to the
/// same frozen maximal batch. The consumer drains under the terrain
/// upload budget, so one maximal batch of prepared-but-unconsumed output
/// is the retention ceiling; beyond it the worker parks instead of
/// expanding more (backpressure), which bounds steady-state memory by the
/// main thread's drain rate.
pub(crate) const COMPLETED_BOUND_BYTES: usize =
    abi::MAX_WORLD_BATCH_QUADS as usize * quad_decode::QUAD_BYTES;

/// Retention cost of one job or result, in packed-quad bytes. Every entry
/// costs at least one quad's bytes so degenerate streams (empty payloads,
/// which decode fails closed on) cannot occupy unbounded queue slots at
/// zero cost.
fn cost_bytes(packed_quads: usize) -> usize {
    packed_quads.max(1) * quad_decode::QUAD_BYTES
}

/// Identity of one prepared section: the world-family record vocabulary
/// of `core.SectionKey` plus the presentation revision — dimension,
/// signed section X/Y/Z, revision — matching the `MCW1` operation record
/// and `presentation.SectionMeshUpsert`. The worker treats the identity
/// as opaque producer-validated data; section-domain rules stay owned by
/// the producer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SectionId {
    pub(crate) dimension: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) z: i32,
    pub(crate) revision: u64,
}

/// One queued prepare job: the session epoch of the world batch the
/// upsert arrived in, the target section identity, and the owned packed
/// payload of that one section upsert.
struct MeshJob {
    epoch: u64,
    id: SectionId,
    packed: Vec<u64>,
}

/// One completed prepare result. `outcome` owns every vertex and index
/// array outright on success and carries the stable `abi` failure word
/// otherwise; nothing aliases worker-internal state. `input_quads` is the
/// packed-quad count the result was prepared from: the pilot report's
/// packed-input accounting reads it, and the completed queue charges the
/// same retention cost the job paid on submit. `prepare_duration` is the
/// worker-side wall time of this section's decode, measured around the
/// panic-isolated decode call on the worker thread — recording only, so
/// the frame budget report can attribute prepare cost where it actually
/// happens instead of estimating it on the main thread; it never gates
/// any queue, ordering, or budget decision.
#[derive(Debug)]
pub(crate) struct PreparedSection {
    pub(crate) epoch: u64,
    pub(crate) id: SectionId,
    pub(crate) input_quads: usize,
    pub(crate) prepare_duration: Duration,
    pub(crate) outcome: Result<SectionGeometry, u32>,
}

/// The try-style answer of [`MeshWorker::try_submit`]. Submission never
/// blocks and never drops work silently: the payload's ownership moves to
/// the worker only on `Queued`, and every rejecting variant hands the
/// bytes back untouched.
#[derive(Debug)]
pub(crate) enum Submit {
    /// The job was queued; the worker now owns the payload bytes.
    Queued,
    /// The pending queue is at its packed-byte bound; the payload is
    /// returned so the caller can retry without re-copying.
    Full { packed: Vec<u64> },
    /// The worker is closed; the payload is returned untouched.
    Closed { packed: Vec<u64> },
}

/// The try-style answer of [`MeshWorker::try_take`]. The consumer side of
/// the completed queue never blocks: the Godot main thread polls once per
/// frame under the terrain upload budget instead of waiting on the
/// worker.
#[derive(Debug)]
pub(crate) enum Take {
    /// One completed result, in submit order.
    Output(PreparedSection),
    /// No completed result is ready right now.
    Empty,
    /// The worker is closed; no result will ever follow.
    Closed,
}

/// The decode pipeline the worker runs per job. A boxed closure (not a
/// fn pointer) so tests can close over deterministic coordination state;
/// production always installs [`production_decode`].
type DecodeFn = Box<dyn Fn(&[u64]) -> Result<SectionGeometry, u32> + Send>;

/// Production decode pipeline: the frozen batch guard first, then the
/// combined-payload decode. One section upsert is exactly one world-batch
/// operation, so the guard's operation count is the literal `1` and the
/// payload length is that operation's packed-quad total; this rejects a
/// whole-batch-sized payload before any per-section decode spends work.
fn production_decode(packed: &[u64]) -> Result<SectionGeometry, u32> {
    quad_decode::check_world_batch(1, packed.len())?;
    quad_decode::decode_pilot_section(packed)
}

/// All mutable worker state, under one mutex so every cross-thread
/// transition is a single consistent step. `current_epoch` is the newest
/// session epoch ever submitted; `retired_through` is the highest epoch
/// explicitly cancelled; a result surfaces only while its epoch equals
/// `current_epoch` and sits above `retired_through`.
struct WorkerState {
    closed: bool,
    current_epoch: Option<u64>,
    retired_through: Option<u64>,
    pending: VecDeque<MeshJob>,
    pending_bytes: usize,
    completed: VecDeque<PreparedSection>,
    completed_bytes: usize,
    /// How many times the worker entered the results-capacity wait; the
    /// deterministic observable the backpressure tests poll for.
    result_waits: usize,
}

/// The shared mutex plus the single condvar every worker wait uses (an
/// empty pending queue, a full completed queue). Each mutator notifies
/// after changing any wait predicate, and each wait re-checks its own
/// loop condition, so one signal domain cannot miss a wakeup.
struct Shared {
    state: Mutex<WorkerState>,
    signal: Condvar,
}

/// Bounded single-worker CPU mesh-prepare service; see the module
/// documentation for the threading, bound, epoch, panic, and close
/// contracts.
pub(crate) struct MeshWorker {
    shared: Arc<Shared>,
    /// The worker join handle, taken exactly once by `close` (or `Drop`)
    /// so both are idempotent, and never held while the state lock is
    /// taken.
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl MeshWorker {
    /// Start the prepare worker with the production decode pipeline.
    pub(crate) fn new() -> Result<Self, u32> {
        Self::start(Box::new(production_decode))
    }

    /// Test seam: start a worker whose decode pipeline is injected, in the
    /// Go producer's `worldBatchEncode` style — production always runs
    /// [`production_decode`]; tests substitute gated or panicking
    /// pipelines to control in-flight timing deterministically.
    #[cfg(test)]
    pub(crate) fn with_decode(decode: DecodeFn) -> Result<Self, u32> {
        Self::start(decode)
    }

    fn start(decode: DecodeFn) -> Result<Self, u32> {
        let shared = Arc::new(Shared {
            state: Mutex::new(WorkerState {
                closed: false,
                current_epoch: None,
                retired_through: None,
                pending: VecDeque::new(),
                pending_bytes: 0,
                completed: VecDeque::new(),
                completed_bytes: 0,
                result_waits: 0,
            }),
            signal: Condvar::new(),
        });
        let worker_shared = Arc::clone(&shared);
        let spawned = Builder::new()
            .name("mornlea-mesh-prepare".into())
            .spawn(move || serve(worker_shared, decode));
        // Thread spawn failure is an OS resource failure with no narrower
        // stable classification; the internal word is the honest answer.
        let thread = spawned.map_err(|_| abi::STATUS_INTERNAL)?;
        Ok(Self {
            shared,
            thread: Mutex::new(Some(thread)),
        })
    }

    /// Submit one section upsert for preparation. Try-style by contract:
    /// the answer is decidable in bounded time (a new-epoch submit sweeps
    /// the pending queue once) and the call never blocks, so the Godot
    /// main thread pays no queue wait.
    ///
    /// Ownership boundary: `packed` is the copied packed-quad payload of
    /// the one section upsert, passed by value. After `Queued` the bytes
    /// belong to the worker — mirroring the project-wide rule that a
    /// message and its slices are immutable after a successful
    /// cross-thread send; the move makes that rule unbreakable in the
    /// type system because the caller is left with nothing to mutate.
    /// `Full` and `Closed` return the payload untouched, so a rejected
    /// submit never drops work silently.
    ///
    /// Epoch handling: a session epoch newer than any seen before becomes
    /// current and sweeps still-queued older-epoch jobs (a new session
    /// epoch invalidates prior state). A submit for an older epoch is
    /// accepted — the worker is a pipeline, not an epoch validator — and
    /// its result is discarded at completion like any superseded work.
    pub(crate) fn try_submit(&self, epoch: u64, id: SectionId, packed: Vec<u64>) -> Submit {
        let cost = cost_bytes(packed.len());
        let mut state = lock_shared(&self.shared);
        if state.closed {
            return Submit::Closed { packed };
        }
        if state.current_epoch.is_none_or(|current| epoch > current) {
            state.current_epoch = Some(epoch);
            let WorkerState {
                pending,
                pending_bytes,
                ..
            } = &mut *state;
            pending.retain(|job| {
                if job.epoch < epoch {
                    *pending_bytes -= cost_bytes(job.packed.len());
                    false
                } else {
                    true
                }
            });
        }
        if state.pending_bytes + cost > PENDING_BOUND_BYTES {
            return Submit::Full { packed };
        }
        state.pending_bytes += cost;
        state.pending.push_back(MeshJob { epoch, id, packed });
        drop(state);
        self.shared.signal.notify_all();
        Submit::Queued
    }

    /// Discard every queued job of `epoch` and retire that epoch; the
    /// answer is the count of discarded queued jobs. A job of the epoch
    /// already in flight is not preempted — its decode always runs to
    /// completion — but the result is discarded at publication because a
    /// retired epoch's results are never surfaced. Retiring stays in
    /// force: later submits for the same epoch complete and are discarded
    /// the same way until a newer session epoch becomes current.
    pub(crate) fn cancel_pending(&self, epoch: u64) -> Result<usize, u32> {
        let mut state = lock_shared(&self.shared);
        if state.closed {
            return Err(abi::STATUS_INVALID_STATE);
        }
        state.retired_through = state.retired_through.max(Some(epoch));
        let mut discarded = 0;
        let WorkerState {
            pending,
            pending_bytes,
            ..
        } = &mut *state;
        pending.retain(|job| {
            if job.epoch == epoch {
                discarded += 1;
                *pending_bytes -= cost_bytes(job.packed.len());
                false
            } else {
                true
            }
        });
        drop(state);
        self.shared.signal.notify_all();
        Ok(discarded)
    }

    /// Take one completed result. Never blocks: `Empty` means no result is
    /// ready right now (the frame loop polls again next frame under the
    /// terrain upload budget) and `Closed` is the stable answer after
    /// `close`. Taking a result frees completed-queue capacity and wakes
    /// the worker if it was parked on that capacity.
    pub(crate) fn try_take(&self) -> Take {
        let mut state = lock_shared(&self.shared);
        if state.closed {
            return Take::Closed;
        }
        match state.completed.pop_front() {
            Some(prepared) => {
                state.completed_bytes -= cost_bytes(prepared.input_quads);
                drop(state);
                self.shared.signal.notify_all();
                Take::Output(prepared)
            }
            None => Take::Empty,
        }
    }

    /// Close the worker. Idempotent: the first call marks the state
    /// closed, discards all pending jobs and completed results (close is
    /// session teardown — the upload path stops caring about prepared
    /// geometry), unblocks every worker wait, and joins the thread, so it
    /// may block for at most the in-flight section's bounded decode.
    /// Later calls find the join handle already taken and return
    /// immediately. After `close`, every API answers its stable closed
    /// status.
    pub(crate) fn close(&self) {
        {
            let mut state = lock_shared(&self.shared);
            state.closed = true;
            state.pending.clear();
            state.pending_bytes = 0;
            state.completed.clear();
            state.completed_bytes = 0;
            // Wake every parked worker wait: both wait loops re-check the
            // closed flag first and exit without touching the cleared
            // queues.
            self.shared.signal.notify_all();
        }
        // Never join while holding the state lock: the worker must take
        // that lock to observe `closed` and exit.
        let handle = self
            .thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = handle {
            // The worker converts its own decode panics into per-job
            // results, so an errored join has no recoverable meaning: the
            // thread is gone either way and the closed state above is
            // already final.
            let _ = handle.join();
        }
    }

    /// Test-only snapshot of the queue state, so tests can poll for
    /// structural facts (a full completed queue, an empty pending queue)
    /// instead of timing.
    #[cfg(test)]
    pub(crate) fn facts(&self) -> WorkerFacts {
        let state = lock_shared(&self.shared);
        WorkerFacts {
            pending_jobs: state.pending.len(),
            pending_bytes: state.pending_bytes,
            completed_jobs: state.completed.len(),
            completed_bytes: state.completed_bytes,
            result_waits: state.result_waits,
        }
    }
}

/// The test-only observable of [`MeshWorker::facts`].
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct WorkerFacts {
    pub(crate) pending_jobs: usize,
    pub(crate) pending_bytes: usize,
    pub(crate) completed_jobs: usize,
    pub(crate) completed_bytes: usize,
    pub(crate) result_waits: usize,
}

impl Drop for MeshWorker {
    /// Drop is `close`: an owner that forgets explicit teardown still gets
    /// a deterministic thread join, bounded by the in-flight decode, and
    /// cannot deadlock — the state lock is released before the join, and
    /// the closed flag plus notification unblock every worker wait.
    fn drop(&mut self) {
        self.close();
    }
}

/// Lock the shared state, recovering from poisoning. No caller code runs
/// under this mutex — decodes happen lock-free on the worker thread — so
/// poisoning is impossible by construction and recovery is a documented
/// invariant, not a reachable path.
fn lock_shared(shared: &Shared) -> MutexGuard<'_, WorkerState> {
    shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Re-park on the shared condvar, recovering the guard from poisoning the
/// same way [`lock_shared`] does.
fn wait_while<'a>(
    shared: &'a Shared,
    guard: MutexGuard<'a, WorkerState>,
) -> MutexGuard<'a, WorkerState> {
    shared
        .signal
        .wait(guard)
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
#[path = "mesh_worker/tests.rs"]
mod tests;
