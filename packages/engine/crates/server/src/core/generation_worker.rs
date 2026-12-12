//! Bounded CPU generation ownership separate from the authoritative tick.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
#[cfg(test)]
use std::thread;
#[cfg(test)]
use std::time::{Duration, Instant};

use super::contracts::{
    ChunkKey, ChunkRequestId, Deadline, GenerationPoll, GenerationPort, Operation, RecoveredChunk,
    Resource, ServerError, ServerPhase, WorkerLifecycle,
};
use super::generation::ChunkGenerator;
use super::worker_support::{self, Worker};
use super::world::PreparedChunk;

const MAX_REQUESTS: usize = 8;

// This private CPU dependency permits causal unit tests; public construction
// always uses the accepted native generator with exclusively owned scratch.
trait GenerateOperation: Send {
    fn generate(&mut self, key: ChunkKey, generation: u64) -> Result<PreparedChunk, ServerError>;
}

struct Native(ChunkGenerator);
impl GenerateOperation for Native {
    fn generate(&mut self, key: ChunkKey, generation: u64) -> Result<PreparedChunk, ServerError> {
        let chunk = self.0.generate(key)?;
        PreparedChunk::try_new(
            key,
            generation,
            RecoveredChunk {
                chunk,
                revision: 1,
                persisted_revision: 0,
                needs_rewrite: false,
                recovered: false,
            },
        )
    }
}

struct Command {
    key: ChunkKey,
    generation: u64,
    reply: SyncSender<Result<PreparedChunk, ServerError>>,
}

type GenerationWorker = Worker<ChunkRequestId, Command>;

// Large completed records remain whole in the same capped ownership lane.
#[allow(clippy::large_enum_variant)]
enum RequestState {
    Queued,
    Started {
        worker: usize,
        reply: Receiver<Result<PreparedChunk, ServerError>>,
        cancelled: bool,
    },
    Complete(Result<PreparedChunk, ServerError>),
}
struct Request {
    id: ChunkRequestId,
    key: ChunkKey,
    generation: u64,
    state: RequestState,
}

/// Owns at most eight generation requests and one job per native CPU thread.
/// Admission and completion collection only move bounded ownership records;
/// explicit successful close is the boundary that proves every thread joined.
pub struct GenerationPool {
    workers: Vec<GenerationWorker>,
    requests: VecDeque<Request>,
    last_request: u64,
    stopping: bool,
    closed: bool,
    join_failed: bool,
}

impl GenerationPool {
    /// Builds independent native scratch off the tick before spawning owners.
    pub fn try_new(seed: i64, fluid_enabled: bool, workers: usize) -> Result<Self, ServerError> {
        if !(1..=2).contains(&workers) {
            return Err(ServerError::InvalidInput {
                field: "generation_workers",
            });
        }
        let operations = (0..workers)
            .map(|_| {
                ChunkGenerator::try_new(seed, fluid_enabled)
                    .map(|generator| Box::new(Native(generator)) as Box<dyn GenerateOperation>)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Self::from_operations(operations)
    }

    fn from_operations(operations: Vec<Box<dyn GenerateOperation>>) -> Result<Self, ServerError> {
        let mut pool = Self {
            workers: Vec::with_capacity(operations.len()),
            requests: VecDeque::with_capacity(MAX_REQUESTS),
            last_request: 0,
            stopping: false,
            closed: false,
            join_failed: false,
        };
        for mut operation in operations {
            let spawned = GenerationWorker::spawn("chunk-generation", move |commands| {
                while let Ok(command) = commands.recv() {
                    // A CPU failure belongs to this request and must not kill
                    // the reusable owner or invent a successfully prepared base.
                    let result = catch_unwind(AssertUnwindSafe(|| {
                        let prepared = operation.generate(command.key, command.generation)?;
                        if prepared.key() != command.key
                            || prepared.generation() != command.generation
                        {
                            return Err(ServerError::InvalidInput {
                                field: "generation result",
                            });
                        }
                        Ok(prepared)
                    }))
                    .unwrap_or(Err(ServerError::Internal {
                        invariant: "generation owner panic",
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
                        operation: Operation::Load,
                        kind: error.kind(),
                    });
                }
            }
        }
        Ok(pool)
    }

    /// Collects available replies, fills free owners in FIFO order, and collects
    /// once more. No generation or preparation runs on this caller.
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
                            invariant: "generation owner disconnected",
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
                key: request.key,
                generation: request.generation,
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
                        invariant: "generation owner disconnected",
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

impl GenerationPort for GenerationPool {
    fn start_generation(
        &mut self,
        key: ChunkKey,
        generation: u64,
    ) -> Result<ChunkRequestId, ServerError> {
        if self.stopping {
            return Err(ServerError::InvalidState {
                phase: if self.closed {
                    ServerPhase::Closed
                } else {
                    ServerPhase::Closing
                },
            });
        }
        if generation == 0 {
            return Err(ServerError::InvalidInput {
                field: "chunk_generation",
            });
        }
        if self.requests.len() == MAX_REQUESTS {
            return Err(ServerError::Capacity {
                resource: Resource::ChunkResults,
                limit: MAX_REQUESTS,
                observed: MAX_REQUESTS + 1,
            });
        }
        let next = self
            .last_request
            .checked_add(1)
            .ok_or(ServerError::Internal {
                invariant: "generation request space",
            })?;
        let id = ChunkRequestId::try_new(next)?;
        self.requests.push_back(Request {
            id,
            key,
            generation,
            state: RequestState::Queued,
        });
        self.last_request = next;
        self.dispatch();
        Ok(id)
    }

    fn poll_generation(&mut self, request: ChunkRequestId) -> GenerationPoll {
        self.drive();
        let Some(index) = self
            .requests
            .iter()
            .position(|r| r.id == request && matches!(r.state, RequestState::Complete(_)))
        else {
            return GenerationPoll::Pending;
        };
        match self.requests.remove(index).map(|r| r.state) {
            Some(RequestState::Complete(Ok(prepared))) => GenerationPoll::Ready(prepared),
            Some(RequestState::Complete(Err(error))) => GenerationPoll::Failed(error),
            _ => unreachable!("selected a completed request"),
        }
    }

    fn cancel_generation(&mut self, request: ChunkRequestId) -> Result<(), ServerError> {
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

impl WorkerLifecycle for GenerationPool {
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
            "generation owner join",
        )?;
        self.closed = true;
        Ok(())
    }
}

impl Drop for GenerationPool {
    fn drop(&mut self) {
        // Drop disconnects owners but makes no quiescence or join claim.
        worker_support::disconnect_all(&mut self.workers);
    }
}

#[cfg(test)]
mod tests;
