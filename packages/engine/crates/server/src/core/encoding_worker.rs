//! Bounded off-tick chunk framing with independent codecs and retryable joins.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
#[cfg(test)]
use std::thread;
#[cfg(test)]
use std::time::{Duration, Instant};

use super::chunk_encoding::{
    ChunkEncodePoll, ChunkEncodePort, ChunkEncodeRequestId, EncodedChunkSnapshot,
    MAX_CHUNK_ENCODE_REQUESTS,
};
use super::contracts::{Deadline, Operation, Resource, ServerError, ServerPhase, WorkerLifecycle};
use super::worker_support::{self, Worker};
use super::world::ChunkSaveView;
use protocol::ProtocolCodec;

// Public construction exclusively creates real codec owners; this private seam
// lets causal tests hold or fault an actual operation without a production bypass.
trait EncodeOperation: Send {
    fn encode(&mut self, capture: ChunkSaveView) -> Result<EncodedChunkSnapshot, ServerError>;
}
struct CodecOperation(ProtocolCodec);
impl EncodeOperation for CodecOperation {
    fn encode(&mut self, capture: ChunkSaveView) -> Result<EncodedChunkSnapshot, ServerError> {
        EncodedChunkSnapshot::encode(capture, &mut self.0)
    }
}
struct Command {
    capture: ChunkSaveView,
    reply: SyncSender<Result<EncodedChunkSnapshot, ServerError>>,
}

type EncodingWorker = Worker<ChunkEncodeRequestId, Command>;

// Large completed records remain whole in the same capped ownership lane.
#[allow(clippy::large_enum_variant)]
enum RequestState {
    Queued,
    Started {
        worker: usize,
        reply: Receiver<Result<EncodedChunkSnapshot, ServerError>>,
        cancelled: bool,
    },
    Complete(Result<EncodedChunkSnapshot, ServerError>),
}
struct Request {
    id: ChunkEncodeRequestId,
    capture: ChunkSaveView,
    state: RequestState,
}

/// Owns at most eight encoding requests and one job per codec CPU thread.
/// Admission and completion collection only move bounded ownership records;
/// explicit successful close is the boundary that proves every thread joined.
pub struct ChunkEncodingPool {
    workers: Vec<EncodingWorker>,
    requests: VecDeque<Request>,
    last_request: u64,
    stopping: bool,
    closed: bool,
    join_failed: bool,
}

impl ChunkEncodingPool {
    /// Builds independent codec scratch off the tick before spawning owners.
    pub fn try_new(workers: usize) -> Result<Self, ServerError> {
        if !(1..=2).contains(&workers) {
            return Err(ServerError::InvalidInput {
                field: "chunk_encode_workers",
            });
        }
        let operations = (0..workers)
            .map(|_| {
                ProtocolCodec::new()
                    .map(|codec| Box::new(CodecOperation(codec)) as Box<dyn EncodeOperation>)
                    .map_err(|_| ServerError::InvalidInput { field: "packet" })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Self::from_operations(operations)
    }

    fn from_operations(operations: Vec<Box<dyn EncodeOperation>>) -> Result<Self, ServerError> {
        if !(1..=2).contains(&operations.len()) {
            return Err(ServerError::InvalidInput {
                field: "chunk_encode_workers",
            });
        }
        let mut pool = Self {
            workers: Vec::with_capacity(operations.len()),
            requests: VecDeque::with_capacity(MAX_CHUNK_ENCODE_REQUESTS),
            last_request: 0,
            stopping: false,
            closed: false,
            join_failed: false,
        };
        for mut operation in operations {
            let spawned = EncodingWorker::spawn("chunk-encoding", move |commands| {
                while let Ok(command) = commands.recv() {
                    // A CPU failure belongs to this request and must not kill
                    // the reusable owner or invent a successful encoded result.
                    let expected = command.capture.clone();
                    let result = catch_unwind(AssertUnwindSafe(|| {
                        let encoded = operation.encode(command.capture)?;
                        if encoded.capture() != &expected {
                            return Err(ServerError::Internal {
                                invariant: "chunk encode result",
                            });
                        }
                        Ok(encoded)
                    }))
                    .unwrap_or(Err(ServerError::Internal {
                        invariant: "chunk encode owner panic",
                    }));
                    let _ = command.reply.send(result);
                }
            });
            match spawned {
                Ok(worker) => pool.workers.push(worker),
                Err(error) => {
                    // Construction has admitted nothing: prior idle owners can be joined safely.
                    worker_support::disconnect_all(&mut pool.workers);
                    worker_support::join_idle_all(&mut pool.workers);
                    return Err(ServerError::Io {
                        operation: Operation::Encode,
                        kind: error.kind(),
                    });
                }
            }
        }
        Ok(pool)
    }

    /// Collects available replies, fills free owners in FIFO order, and collects
    /// once more. No extraction or encoding runs on this caller.
    pub fn drive(&mut self) -> usize {
        let collected = self.collect();
        self.dispatch();
        collected + self.collect()
    }
    pub fn queued_jobs(&self) -> usize {
        self.requests
            .iter()
            .filter(|r| matches!(r.state, RequestState::Queued))
            .count()
    }
    pub fn worker_jobs(&self) -> usize {
        self.requests
            .iter()
            .filter(|r| matches!(r.state, RequestState::Started { .. }))
            .count()
    }
    pub fn held_completions(&self) -> usize {
        self.requests
            .iter()
            .filter(|r| matches!(r.state, RequestState::Complete(_)))
            .count()
    }
    pub fn owned_jobs(&self) -> usize {
        self.requests.len()
    }

    fn collect(&mut self) -> usize {
        let mut collected = 0;
        let mut index = 0;
        while index < self.requests.len() {
            let completion = match &self.requests[index].state {
                RequestState::Started {
                    worker,
                    reply,
                    cancelled,
                } => match reply.try_recv() {
                    Ok(result) => Some((*worker, *cancelled, result)),
                    Err(TryRecvError::Disconnected) => Some((
                        *worker,
                        *cancelled,
                        Err(ServerError::Internal {
                            invariant: "chunk encode owner disconnected",
                        }),
                    )),
                    Err(TryRecvError::Empty) => None,
                },
                _ => None,
            };
            if let Some((worker, cancelled, result)) = completion {
                self.workers[worker].request = None;
                collected += 1;
                if cancelled {
                    self.requests.remove(index);
                    continue;
                }
                self.requests[index].state = RequestState::Complete(result);
            }
            index += 1;
        }
        collected
    }

    fn dispatch(&mut self) {
        for (worker_index, worker) in self.workers.iter_mut().enumerate() {
            if worker.request.is_some() {
                continue;
            }
            let Some(request) = self
                .requests
                .iter_mut()
                .find(|r| matches!(r.state, RequestState::Queued))
            else {
                break;
            };
            let (reply, receiver) = mpsc::sync_channel(1);
            let command = Command {
                capture: request.capture.clone(),
                reply,
            };
            let sent = worker
                .sender
                .as_ref()
                .map(|sender| sender.try_send(command));
            match sent {
                Some(Ok(())) => {
                    worker.request = Some(request.id);
                    request.state = RequestState::Started {
                        worker: worker_index,
                        reply: receiver,
                        cancelled: false,
                    };
                }
                Some(Err(TrySendError::Full(_))) => break,
                Some(Err(TrySendError::Disconnected(_))) | None => {
                    request.state = RequestState::Complete(Err(ServerError::Internal {
                        invariant: "chunk encode owner disconnected",
                    }));
                }
            }
        }
    }

    fn wait_for_work(
        &mut self,
        deadline: Deadline,
        operation: Operation,
    ) -> Result<(), ServerError> {
        loop {
            self.drive();
            if self.queued_jobs() == 0 && self.worker_jobs() == 0 {
                return Ok(());
            }
            worker_support::pause(deadline, operation)?;
        }
    }
}

impl ChunkEncodePort for ChunkEncodingPool {
    fn start_encode(
        &mut self,
        capture: ChunkSaveView,
    ) -> Result<ChunkEncodeRequestId, ServerError> {
        if self.stopping || self.closed {
            return Err(ServerError::InvalidState {
                phase: if self.closed {
                    ServerPhase::Closed
                } else {
                    ServerPhase::Closing
                },
            });
        }
        if capture.generation() == 0 || capture.revision() == 0 {
            return Err(ServerError::InvalidInput {
                field: "chunk_network_snapshot",
            });
        }
        if self.requests.len() == MAX_CHUNK_ENCODE_REQUESTS {
            return Err(ServerError::Capacity {
                resource: Resource::ChunkEncodes,
                limit: MAX_CHUNK_ENCODE_REQUESTS,
                observed: MAX_CHUNK_ENCODE_REQUESTS + 1,
            });
        }
        let next = self
            .last_request
            .checked_add(1)
            .ok_or(ServerError::Internal {
                invariant: "chunk encode request space",
            })?;
        let id = ChunkEncodeRequestId::try_new(next)?;
        self.requests.push_back(Request {
            id,
            capture,
            state: RequestState::Queued,
        });
        self.last_request = next;
        self.dispatch();
        Ok(id)
    }

    fn poll_encode(&mut self, request: ChunkEncodeRequestId) -> ChunkEncodePoll {
        self.drive();
        let Some(index) = self
            .requests
            .iter()
            .position(|r| r.id == request && matches!(r.state, RequestState::Complete(_)))
        else {
            return ChunkEncodePoll::Pending;
        };
        match self.requests.remove(index).map(|r| r.state) {
            Some(RequestState::Complete(Ok(prepared))) => ChunkEncodePoll::Ready(prepared),
            Some(RequestState::Complete(Err(error))) => ChunkEncodePoll::Failed(error),
            _ => unreachable!("selected a completed request"),
        }
    }

    fn cancel_encode(&mut self, request: ChunkEncodeRequestId) -> Result<(), ServerError> {
        let Some(index) = self.requests.iter().position(|r| r.id == request) else {
            return Ok(());
        };
        if let RequestState::Started { cancelled, .. } = &mut self.requests[index].state {
            *cancelled = true;
        } else {
            self.requests.remove(index);
        }
        Ok(())
    }
}

impl WorkerLifecycle for ChunkEncodingPool {
    fn stop_new(&mut self) -> Result<(), ServerError> {
        self.stopping = true;
        Ok(())
    }
    fn cancel(&mut self) -> Result<(), ServerError> {
        let mut index = 0;
        while index < self.requests.len() {
            if let RequestState::Started { cancelled, .. } = &mut self.requests[index].state {
                *cancelled = true;
                index += 1;
            } else {
                self.requests.remove(index);
            }
        }
        Ok(())
    }
    fn wait(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        self.wait_for_work(deadline, Operation::Shutdown)
    }
    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        if self.closed {
            return Ok(());
        }
        self.stop_new()?;
        self.cancel()?;
        self.wait_for_work(deadline, Operation::Close)?;
        worker_support::join_all(
            &mut self.workers,
            deadline,
            Operation::Close,
            &mut self.join_failed,
            "chunk encode owner join",
        )?;
        self.closed = true;
        Ok(())
    }
}

impl Drop for ChunkEncodingPool {
    fn drop(&mut self) {
        // Drop disconnects owners but makes no quiescence or join claim.
        worker_support::disconnect_all(&mut self.workers);
    }
}

#[cfg(test)]
mod tests;
