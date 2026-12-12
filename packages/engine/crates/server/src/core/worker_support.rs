//! Shared bounded owner-thread lifecycle for off-tick CPU work.

use std::io;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::contracts::{Deadline, Operation, ServerError};

pub(super) struct Worker<RequestId, Command> {
    pub(super) sender: Option<SyncSender<Command>>,
    pub(super) join: Option<JoinHandle<()>>,
    pub(super) request: Option<RequestId>,
}

impl<RequestId, Command: Send + 'static> Worker<RequestId, Command> {
    pub(super) fn spawn(
        name: &'static str,
        work: impl FnOnce(Receiver<Command>) + Send + 'static,
    ) -> io::Result<Self> {
        let (sender, commands) = mpsc::sync_channel(1);
        let join = thread::Builder::new()
            .name(name.into())
            .spawn(move || work(commands))?;
        Ok(Self {
            sender: Some(sender),
            join: Some(join),
            request: None,
        })
    }
}

pub(super) fn disconnect_all<RequestId, Command>(workers: &mut [Worker<RequestId, Command>]) {
    for worker in workers {
        worker.sender.take();
    }
}

/// Construction has admitted no work, so disconnected owners must be idle and
/// can be joined without a deadline before returning a spawn refusal.
pub(super) fn join_idle_all<RequestId, Command>(workers: &mut [Worker<RequestId, Command>]) {
    for worker in workers {
        if let Some(join) = worker.join.take() {
            let _ = join.join();
        }
    }
}

/// Disconnects all owners before joining any. A timeout retains every not-yet-
/// joined handle so a later close can retry on the same pool.
pub(super) fn join_all<RequestId, Command>(
    workers: &mut [Worker<RequestId, Command>],
    deadline: Deadline,
    operation: Operation,
    join_failed: &mut bool,
    invariant: &'static str,
) -> Result<(), ServerError> {
    disconnect_all(workers);
    for worker in workers {
        if let Some(join) = worker.join.as_ref() {
            while !join.is_finished() {
                pause(deadline, operation)?;
            }
        }
        if let Some(join) = worker.join.take()
            && join.join().is_err()
        {
            *join_failed = true;
        }
    }
    if *join_failed {
        return Err(ServerError::Internal { invariant });
    }
    Ok(())
}

pub(super) fn pause(deadline: Deadline, operation: Operation) -> Result<(), ServerError> {
    let remaining = deadline.instant().saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(ServerError::Timeout { operation });
    }
    thread::sleep(remaining.min(Duration::from_millis(1)));
    Ok(())
}
