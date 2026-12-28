use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
pub(super) mod serve;
use serve::serve;

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

use crate::abi;
use crate::quad_decode::{self, SectionGeometry, SectionQuadBatch};

pub(crate) const PENDING_BOUND_BYTES: usize =
    abi::MAX_WORLD_BATCH_QUADS as usize * quad_decode::QUAD_BYTES;

pub(crate) const COMPLETED_BOUND_BYTES: usize =
    abi::MAX_WORLD_BATCH_QUADS as usize * quad_decode::QUAD_BYTES;

#[cfg(test)]
fn cost_bytes(packed_quads: usize) -> usize {
    packed_quads.max(1) * quad_decode::QUAD_BYTES
}

fn batch_cost_bytes(batch: &SectionQuadBatch) -> usize {
    batch.byte_len().max(quad_decode::QUAD_BYTES)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SectionId {
    pub(crate) dimension: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) z: i32,
    pub(crate) revision: u64,
}

struct MeshJob {
    epoch: u64,
    id: SectionId,
    batch: SectionQuadBatch,
}

#[derive(Debug)]
pub(crate) struct PreparedSection {
    pub(crate) epoch: u64,
    pub(crate) id: SectionId,
    #[cfg(test)]
    pub(crate) input_quads: usize,
    pub(crate) input_bytes: usize,
    pub(crate) prepare_duration: Duration,
    pub(crate) outcome: Result<SectionGeometry, u32>,
}

#[derive(Debug)]
pub(crate) enum Submit {
    Queued,
    Full { batch: SectionQuadBatch },
    Closed,
}

#[derive(Debug)]
pub(crate) enum Take {
    Output(PreparedSection),
    Empty,
    Closed,
}

type DecodeFn = Box<dyn Fn(&SectionQuadBatch) -> Result<SectionGeometry, u32> + Send>;

fn production_decode(batch: &SectionQuadBatch) -> Result<SectionGeometry, u32> {
    quad_decode::decode_section_batch(batch)
}

struct WorkerState {
    closed: bool,
    current_epoch: Option<u64>,
    retired_through: Option<u64>,
    pending: VecDeque<MeshJob>,
    pending_bytes: usize,
    completed: VecDeque<PreparedSection>,
    completed_bytes: usize,
    result_waits: usize,
}

struct Shared {
    state: Mutex<WorkerState>,
    signal: Condvar,
}

pub(crate) struct MeshWorker {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl MeshWorker {
    pub(crate) fn new() -> Result<Self, u32> {
        Self::start(Box::new(production_decode))
    }

    #[cfg(test)]
    pub(crate) fn with_decode(
        decode: Box<dyn Fn(&[u64]) -> Result<SectionGeometry, u32> + Send>,
    ) -> Result<Self, u32> {
        Self::start(Box::new(move |batch: &SectionQuadBatch| {
            decode(&batch.packed)
        }))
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
        let thread = spawned.map_err(|_| abi::STATUS_INTERNAL)?;
        Ok(Self {
            shared,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub(crate) fn try_submit(
        &self,
        epoch: u64,
        id: SectionId,
        batch: impl Into<SectionQuadBatch>,
    ) -> Submit {
        let batch = batch.into();
        let cost = batch_cost_bytes(&batch);
        let mut state = lock_shared(&self.shared);
        if state.closed {
            return Submit::Closed;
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
                    *pending_bytes -= batch_cost_bytes(&job.batch);
                    false
                } else {
                    true
                }
            });
        }
        if state.pending_bytes + cost > PENDING_BOUND_BYTES {
            return Submit::Full { batch };
        }
        state.pending_bytes += cost;
        state.pending.push_back(MeshJob { epoch, id, batch });
        drop(state);
        self.shared.signal.notify_all();
        Submit::Queued
    }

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
            if job.epoch <= epoch {
                discarded += 1;
                *pending_bytes -= batch_cost_bytes(&job.batch);
                false
            } else {
                true
            }
        });
        drop(state);
        self.shared.signal.notify_all();
        Ok(discarded)
    }

    pub(crate) fn try_take(&self) -> Take {
        let mut state = lock_shared(&self.shared);
        if state.closed {
            return Take::Closed;
        }
        match state.completed.pop_front() {
            Some(prepared) => {
                state.completed_bytes -= prepared.input_bytes;
                drop(state);
                self.shared.signal.notify_all();
                Take::Output(prepared)
            }
            None => Take::Empty,
        }
    }

    pub(crate) fn close(&self) {
        {
            let mut state = lock_shared(&self.shared);
            state.closed = true;
            state.pending.clear();
            state.pending_bytes = 0;
            state.completed.clear();
            state.completed_bytes = 0;
            self.shared.signal.notify_all();
        }
        let handle = self
            .thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }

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
    fn drop(&mut self) {
        self.close();
    }
}

fn lock_shared(shared: &Shared) -> MutexGuard<'_, WorkerState> {
    shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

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
