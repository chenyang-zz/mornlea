//! Bounded CPU ownership of whole detached chunk destruction.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError, TrySendError};
use std::thread::{self, JoinHandle};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use super::chunk_retirement::{
    ChunkRetirementPort, MAX_CHUNK_RETIREMENTS, RejectedRetiredChunk, RetiredChunk, RetiredChunkId,
};
use super::contracts::{Deadline, Operation, Resource, ServerError, ServerPhase};
use super::worker_support;

// Caller metadata never owns a body, including completed but uncollected jobs.
struct Entry {
    id: RetiredChunkId,
    complete: bool,
}

/// Transfers at most eight whole retired bodies to one CPU owner.
/// Only explicit successful close proves disposal, collection and actual join;
/// caller Drop disconnects without moving queued destructors onto the caller.
pub struct BackgroundChunkRetirement {
    entries: VecDeque<Entry>,
    sender: Option<SyncSender<RetiredChunk>>,
    replies: Receiver<RetiredChunkId>,
    join: Option<JoinHandle<()>>,
    closing: bool,
    joined: bool,
    failed: bool,
}

impl BackgroundChunkRetirement {
    /// Starts exactly one destructor owner; no authority or I/O state crosses it.
    pub fn try_new() -> Result<Self, ServerError> {
        Self::spawn(|commands, replies| {
            run(
                commands,
                replies,
                #[cfg(test)]
                None,
            );
        })
    }

    fn spawn(
        work: impl FnOnce(Receiver<RetiredChunk>, Sender<RetiredChunkId>) + Send + 'static,
    ) -> Result<Self, ServerError> {
        let (sender, commands) = mpsc::sync_channel(MAX_CHUNK_RETIREMENTS);
        let (completions, replies) = mpsc::channel();
        let join = thread::Builder::new()
            .name("chunk-retirement".into())
            .spawn(move || work(commands, completions))
            .map_err(|error| ServerError::Io {
                operation: Operation::Retire,
                kind: error.kind(),
            })?;
        Ok(Self {
            entries: VecDeque::with_capacity(MAX_CHUNK_RETIREMENTS),
            sender: Some(sender),
            replies,
            join: Some(join),
            closing: false,
            joined: false,
            failed: false,
        })
    }

    // Failure never frees a lost obligation or claims a successful close. A
    // running handle remains retryable; a finished handle is explicitly joined.
    fn failed_close(&mut self) -> Result<(), ServerError> {
        drop(self.sender.take());
        if self.join.as_ref().is_some_and(JoinHandle::is_finished) {
            let _ = self
                .join
                .take()
                .expect("finished owner retains its handle")
                .join();
        }
        Err(worker_failure())
    }

    #[cfg(test)]
    fn from_hooks(hooks: Hooks) -> Result<Self, ServerError> {
        Self::spawn(move |commands, replies| run(commands, replies, Some(hooks)))
    }
}

impl ChunkRetirementPort for BackgroundChunkRetirement {
    fn submit(&mut self, owner: RetiredChunk) -> Result<(), RejectedRetiredChunk> {
        let error = if self.closing || self.joined {
            Some(ServerError::InvalidState {
                phase: ServerPhase::Closing,
            })
        } else if self.entries.len() == MAX_CHUNK_RETIREMENTS {
            Some(full())
        } else if self.entries.iter().any(|entry| entry.id == owner.id()) {
            Some(ServerError::InvalidInput {
                field: "chunk_retirement_identity",
            })
        } else {
            None
        };
        if let Some(error) = error {
            return Err(RejectedRetiredChunk { error, owner });
        }
        let Some(sender) = self.sender.as_ref() else {
            return Err(RejectedRetiredChunk {
                error: ServerError::Disconnected,
                owner,
            });
        };
        let id = owner.id();
        match sender.try_send(owner) {
            Ok(()) => {
                // Admission cannot refuse after the irreversible whole-body
                // transfer. The preallocated scalar lane retains its charge.
                self.entries.push_back(Entry {
                    id,
                    complete: false,
                });
                Ok(())
            }
            Err(TrySendError::Full(owner)) => Err(RejectedRetiredChunk {
                error: full(),
                owner,
            }),
            Err(TrySendError::Disconnected(owner)) => Err(RejectedRetiredChunk {
                error: ServerError::Disconnected,
                owner,
            }),
        }
    }

    fn collect(&mut self, max_reports: usize) -> Result<Vec<RetiredChunkId>, ServerError> {
        if self.failed {
            return Err(worker_failure());
        }
        // At most eight jobs can produce replies. Matching and polling remain
        // bounded even for zero reports, and malformed private replies stick.
        for _ in 0..MAX_CHUNK_RETIREMENTS {
            match self.replies.try_recv() {
                Ok(id) => {
                    if let Some(entry) = self
                        .entries
                        .iter_mut()
                        .find(|entry| entry.id == id && !entry.complete)
                    {
                        entry.complete = true;
                    } else {
                        self.failed = true;
                        break;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !self.entries.is_empty() || self.sender.is_some() {
                        self.failed = true;
                    }
                    break;
                }
            }
        }
        if self.sender.is_some() && self.join.as_ref().is_some_and(JoinHandle::is_finished) {
            self.failed = true;
        }
        if self.failed {
            return Err(worker_failure());
        }
        let mut reports = Vec::with_capacity(max_reports.min(MAX_CHUNK_RETIREMENTS));
        while reports.len() < max_reports.min(MAX_CHUNK_RETIREMENTS)
            && self.entries.front().is_some_and(|entry| entry.complete)
        {
            reports.push(
                self.entries
                    .pop_front()
                    .expect("completed FIFO head exists")
                    .id,
            );
        }
        Ok(reports)
    }

    fn occupied(&self) -> usize {
        self.entries.len()
    }

    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        self.closing = true;
        if self.failed {
            return self.failed_close();
        }
        if self.joined {
            return Ok(());
        }
        loop {
            if deadline.expired(Instant::now()) {
                return Err(retirement_timeout());
            }
            if let Err(error) = self.collect(MAX_CHUNK_RETIREMENTS) {
                debug_assert_eq!(error, worker_failure());
                return self.failed_close();
            }
            if self.entries.is_empty() {
                break;
            }
            worker_support::pause(deadline, Operation::Retire)?;
        }
        // Disconnect only after collecting all successful disposal charges.
        // A join-only timeout retains this same handle after disconnection.
        drop(self.sender.take());
        loop {
            if deadline.expired(Instant::now()) {
                return Err(retirement_timeout());
            }
            if self.join.as_ref().is_some_and(JoinHandle::is_finished) {
                if self
                    .join
                    .take()
                    .expect("finished owner retains its handle")
                    .join()
                    .is_err()
                {
                    self.failed = true;
                    return Err(worker_failure());
                }
                self.joined = true;
                return Ok(());
            }
            worker_support::pause(deadline, Operation::Retire)?;
        }
    }
}

impl Drop for BackgroundChunkRetirement {
    fn drop(&mut self) {
        // The sole receiver and every queued body stay on the CPU owner. The
        // handle detaches naturally; Drop makes no explicit-join assertion.
        drop(self.sender.take());
    }
}

fn run(
    commands: Receiver<RetiredChunk>,
    replies: Sender<RetiredChunkId>,
    #[cfg(test)] hooks: Option<Hooks>,
) {
    while let Ok(owner) = commands.recv() {
        let id = owner.id();
        #[cfg(not(test))]
        drop(owner);
        #[cfg(test)]
        if let Some(hooks) = &hooks {
            dispose_with_hooks(owner, hooks);
        } else {
            drop(owner);
        }
        // Replies contain no body. Their logical ceiling is the eight retained
        // charges; caller Drop may lose reports but cannot interrupt drainage.
        let _ = replies.send(id);
    }
    #[cfg(test)]
    if let Some(hooks) = hooks {
        hooks.finish();
    }
    // Unwinding also destroys the receiver's queued owners on this CPU thread.
}

fn full() -> ServerError {
    ServerError::Capacity {
        resource: Resource::ChunkRetirements,
        limit: MAX_CHUNK_RETIREMENTS,
        observed: MAX_CHUNK_RETIREMENTS + 1,
    }
}
fn worker_failure() -> ServerError {
    ServerError::Internal {
        invariant: "chunk retirement worker",
    }
}
fn retirement_timeout() -> ServerError {
    ServerError::Timeout {
        operation: Operation::Retire,
    }
}
// Causal hooks exist only in tests. Every successful or unwinding operation
// still executes the actual whole-owner destructor before its disposal probe.
#[cfg(test)]
#[derive(Debug, PartialEq)]
enum Event {
    Before {
        id: RetiredChunkId,
        thread: thread::ThreadId,
        name: Option<String>,
    },
    Disposed {
        id: RetiredChunkId,
        thread: thread::ThreadId,
        unwinding: bool,
    },
    Teardown {
        thread: thread::ThreadId,
    },
    Exit {
        thread: thread::ThreadId,
    },
}
#[cfg(test)]
struct Hooks {
    probe: Sender<Event>,
    permits: Option<Receiver<()>>,
    teardown: Option<Receiver<()>>,
    panic_before: bool,
    panic_teardown: bool,
    deadline: Deadline,
}
#[cfg(test)]
impl Hooks {
    fn finish(self) {
        let thread = thread::current().id();
        if let Some(gate) = self.teardown {
            let _ = self.probe.send(Event::Teardown { thread });
            gate.recv_timeout(
                self.deadline
                    .instant()
                    .saturating_duration_since(Instant::now()),
            )
            .expect("teardown permit before harness deadline");
        }
        assert!(
            !self.panic_teardown,
            "injected destructor-owner teardown panic"
        );
        let _ = self.probe.send(Event::Exit { thread });
    }
}
#[cfg(test)]
fn dispose_with_hooks(owner: RetiredChunk, hooks: &Hooks) {
    struct ObservedOwner<'a> {
        owner: Option<RetiredChunk>,
        id: RetiredChunkId,
        hooks: &'a Hooks,
    }
    impl Drop for ObservedOwner<'_> {
        fn drop(&mut self) {
            if let Some(owner) = self.owner.take() {
                drop(owner);
            }
            let _ = self.hooks.probe.send(Event::Disposed {
                id: self.id,
                thread: thread::current().id(),
                unwinding: thread::panicking(),
            });
        }
    }
    let guarded = ObservedOwner {
        id: owner.id(),
        owner: Some(owner),
        hooks,
    };
    let _ = hooks.probe.send(Event::Before {
        id: guarded.id,
        thread: thread::current().id(),
        name: thread::current().name().map(str::to_owned),
    });
    if let Some(gate) = &hooks.permits {
        gate.recv_timeout(
            hooks
                .deadline
                .instant()
                .saturating_duration_since(Instant::now()),
        )
        .expect("destructor permit before harness deadline");
    }
    assert!(
        !hooks.panic_before,
        "injected actual disposal operation panic"
    );
    drop(guarded);
}

#[cfg(test)]
mod tests;
