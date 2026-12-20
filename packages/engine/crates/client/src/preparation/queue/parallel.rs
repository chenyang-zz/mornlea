//! A bounded FIFO of immutable snapshots. Only its prefix has worker receipts.
//! A worker never borrows the queue, the world or the published frame.

use super::*;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};

const LANES: usize = 2;
const MAX_IN_FLIGHT: usize = 32;
pub(super) use native::NEAR_DESTINATION as DESTINATION;
const LANE_PEAK: usize = native::STREAMING_SCRATCH_BYTES + DESTINATION;

type Outcome = Result<PreparedGeometry, ClientError>;
type Receipt = Arc<OnceLock<Outcome>>;

struct Request {
    unit: Arc<PendingUnit>,
    reply: Receipt,
}

pub(super) struct Workers {
    stopping: Arc<AtomicBool>,
    senders: Vec<SyncSender<Request>>,
    handles: Vec<JoinHandle<()>>,
    receipts: VecDeque<Receipt>,
}

impl Workers {
    pub(super) fn start(available: usize) -> Option<Self> {
        let mut workers = Self {
            stopping: Arc::new(AtomicBool::new(false)),
            senders: Vec::new(),
            handles: Vec::new(),
            receipts: VecDeque::new(),
        };
        for index in 0..LANES {
            if available.saturating_sub(workers.bytes()) < LANE_PEAK {
                break;
            }
            let (sender, inbox) = mpsc::sync_channel::<Request>(MAX_IN_FLIGHT);
            let stop = Arc::clone(&workers.stopping);
            let Ok(handle) = thread::Builder::new()
                .name(format!("near-mesh-{index}"))
                .spawn(move || {
                    let mut native = native::NativePreparation::new_streaming();
                    while let Ok(Request { unit, reply }) = inbox.recv() {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        let output = if unit.cancelled.load(Ordering::Relaxed) {
                            Err(ClientError::StaleEpoch)
                        } else {
                            catch_unwind(AssertUnwindSafe(|| {
                                native.build_streaming(
                                    unit.job.key(),
                                    unit.job.payload(),
                                    LANE_PEAK,
                                )
                            }))
                            .unwrap_or_else(|_| {
                                // A failed solve can leave a partly updated light cache.
                                native = native::NativePreparation::new_streaming();
                                Err(ClientError::Internal)
                            })
                        };
                        // Release the worker's input before the owner can reclaim it.
                        drop(unit);
                        let _ = reply.set(output);
                    }
                })
            else {
                break;
            };
            workers.senders.push(sender);
            workers.handles.push(handle);
        }
        (!workers.senders.is_empty()).then_some(workers)
    }

    pub(super) fn bytes(&self) -> usize {
        self.scratch_bytes() + self.receipts.len() * DESTINATION
    }

    pub(super) fn scratch_bytes(&self) -> usize {
        self.senders.len() * native::STREAMING_SCRATCH_BYTES
    }

    pub(super) fn in_flight(&self) -> usize {
        self.receipts.len()
    }

    pub(super) fn submit(&mut self, unit: &Arc<PendingUnit>, section: SectionKey) -> bool {
        if self.receipts.len() == MAX_IN_FLIGHT {
            return false;
        }
        // Keep repeated edits on the same worker's light cache, splitting
        // vertically adjacent sections of a new column between workers.
        let chunk = section.chunk();
        let lane =
            (chunk.x() ^ chunk.z() ^ i32::from(section.section())) as usize % self.senders.len();
        let receipt = Arc::new(OnceLock::new());
        let request = Request {
            unit: Arc::clone(unit),
            reply: Arc::clone(&receipt),
        };
        if self.senders[lane].try_send(request).is_err() {
            return false;
        }
        self.receipts.push_back(receipt);
        true
    }

    pub(super) fn pop_ready(&mut self) -> Option<Outcome> {
        // A request owns the only other reference until the worker
        // finishes. A dropped request with no output is a failed worker.
        let slot = Arc::get_mut(self.receipts.front_mut()?)?;
        let outcome = slot.take().unwrap_or(Err(ClientError::Internal));
        self.receipts.pop_front();
        Some(outcome)
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        self.senders.clear();
        // One private, one-slot receipt per task makes joining independent
        // of consumer progress, including when a session closes mid-batch.
        for worker in self.handles.drain(..) {
            let _ = worker.join();
        }
    }
}
