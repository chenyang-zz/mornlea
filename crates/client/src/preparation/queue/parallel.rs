use super::*;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};

const MIN_LANES: usize = 2;
const MAX_LANES: usize = 3;
const MAX_IN_FLIGHT: usize = 32;
pub(super) use native::NEAR_DESTINATION as DESTINATION;
pub(super) const LANE_PEAK: usize = native::STREAMING_SCRATCH_BYTES + DESTINATION;
const FAR_LANE_PEAK: usize = native::FAR_SCRATCH_BYTES + native::FAR_DESTINATION;

type Outcome = Result<PreparedGeometry, ClientError>;
type Receipt = Arc<OnceLock<Outcome>>;

struct Request {
    unit: Arc<PendingUnit>,
    reply: Receipt,
}

struct FarWorker {
    sender: SyncSender<Request>,
    handle: Option<JoinHandle<()>>,
    in_flight: usize,
}

pub(super) struct Workers {
    stopping: Arc<AtomicBool>,
    senders: Vec<SyncSender<Request>>,
    handles: Vec<JoinHandle<()>>,
    far: Option<FarWorker>,
    receipts: VecDeque<(Receipt, usize, bool)>,
    in_flight_bytes: usize,
}

fn near_lane_count(parallelism: usize) -> usize {
    parallelism.div_ceil(3).clamp(MIN_LANES, MAX_LANES)
}

impl Workers {
    pub(super) fn start(available: usize) -> Option<Self> {
        let target_lanes =
            near_lane_count(thread::available_parallelism().map_or(MIN_LANES, |n| n.get()));
        let mut workers = Self {
            stopping: Arc::new(AtomicBool::new(false)),
            senders: Vec::new(),
            handles: Vec::new(),
            far: None,
            receipts: VecDeque::new(),
            in_flight_bytes: 0,
        };
        for index in 0..target_lanes {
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
                                native = native::NativePreparation::new_streaming();
                                Err(ClientError::Internal)
                            })
                        };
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
        self.scratch_bytes() + self.in_flight_bytes
    }

    pub(super) fn scratch_bytes(&self) -> usize {
        self.senders.len() * native::STREAMING_SCRATCH_BYTES
            + usize::from(self.far.is_some()) * native::FAR_SCRATCH_BYTES
    }

    pub(super) fn in_flight(&self) -> usize {
        self.receipts.len()
    }

    pub(super) fn submit_near(&mut self, unit: &Arc<PendingUnit>, section: SectionKey) -> bool {
        if self.receipts.len() == MAX_IN_FLIGHT {
            return false;
        }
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
        self.in_flight_bytes += DESTINATION;
        self.receipts.push_back((receipt, DESTINATION, false));
        true
    }

    pub(super) fn submit_far(&mut self, unit: &Arc<PendingUnit>, available: usize) -> bool {
        if self.receipts.len() == MAX_IN_FLIGHT {
            return false;
        }
        let needed = if self.far.is_none() {
            FAR_LANE_PEAK
        } else {
            native::FAR_DESTINATION
        };
        if available < needed {
            return false;
        }
        if self.far.is_none() {
            let (sender, inbox) = mpsc::sync_channel::<Request>(MAX_IN_FLIGHT);
            let stop = Arc::clone(&self.stopping);
            let Ok(handle) =
                thread::Builder::new()
                    .name("far-lod-0".to_string())
                    .spawn(move || {
                        let mut native = native::NativePreparation::default();
                        while let Ok(Request { unit, reply }) = inbox.recv() {
                            if stop.load(Ordering::Acquire) {
                                break;
                            }
                            let output = if unit.cancelled.load(Ordering::Relaxed) {
                                Err(ClientError::StaleEpoch)
                            } else {
                                catch_unwind(AssertUnwindSafe(|| {
                                    native.build(unit.job.payload(), FAR_LANE_PEAK)
                                }))
                                .unwrap_or_else(|_| {
                                    native = native::NativePreparation::default();
                                    Err(ClientError::Internal)
                                })
                            };
                            drop(unit);
                            let _ = reply.set(output);
                        }
                    })
            else {
                return false;
            };
            self.far = Some(FarWorker {
                sender,
                handle: Some(handle),
                in_flight: 0,
            });
        }
        let far = self.far.as_mut().expect("initialized far worker");
        let receipt = Arc::new(OnceLock::new());
        let request = Request {
            unit: Arc::clone(unit),
            reply: Arc::clone(&receipt),
        };
        if far.sender.try_send(request).is_err() {
            return false;
        }
        far.in_flight += 1;
        self.in_flight_bytes += native::FAR_DESTINATION;
        self.receipts
            .push_back((receipt, native::FAR_DESTINATION, true));
        true
    }

    pub(super) fn stop_far_if_idle(&mut self) {
        if self.far.as_ref().is_some_and(|far| far.in_flight == 0)
            && let Some(mut far) = self.far.take()
        {
            drop(far.sender);
            if let Some(handle) = far.handle.take() {
                let _ = handle.join();
            }
        }
    }

    pub(super) fn pop_ready(&mut self) -> Option<Outcome> {
        let (receipt, _, _) = self.receipts.front_mut()?;
        let slot = Arc::get_mut(receipt)?;
        let outcome = slot.take().unwrap_or(Err(ClientError::Internal));
        let (_, bytes, is_far) = self.receipts.pop_front().expect("checked front");
        self.in_flight_bytes -= bytes;
        if is_far && let Some(far) = self.far.as_mut() {
            far.in_flight -= 1;
        }
        Some(outcome)
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        self.senders.clear();
        if let Some(mut far) = self.far.take() {
            drop(far.sender);
            if let Some(handle) = far.handle.take() {
                let _ = handle.join();
            }
        }
        for worker in self.handles.drain(..) {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::near_lane_count;

    #[test]
    fn near_lane_count_scales_within_bounds_without_oversubscribing() {
        for (cores, expected) in [(1, 2), (2, 2), (4, 2), (6, 2), (7, 3), (8, 3), (16, 3)] {
            assert_eq!(near_lane_count(cores), expected, "cores={cores}");
        }
    }
}
