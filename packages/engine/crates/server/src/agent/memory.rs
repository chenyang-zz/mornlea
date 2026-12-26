//! Companion memory ownership: reconcile, commit, delete, and shutdown
//! finalization over [`AgentHandle`].

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

use domain::CompanionId;

mod commits;
mod deletion;
mod finalization;
mod lease;
mod reconcile;
mod requests;
mod responses;
use requests::{commit_request_for, delete_request_for, reconcile_request_for, unavailable};

mod authority;
use crate::core::state::AuthorityState;
pub use authority::{AuthoritativeMemoryFinalizer, CommitSettlement};

use crate::contracts::{
    AgentHandle, AgentRequest, AgentRequestId, BaseIdentity, ClientInstanceId, Clock,
    CommitRequest, CommitResponse, Deadline, DeleteRequest, DeleteResponse, LeaseId,
    LeasedIdentity, MemoryFinalizationReport, MemoryFinalizer, MemoryState, NamespaceId, Operation,
    OperationId, ReconcileRequest, ReconcileResponse, Resource, ServerError,
};

/// Reconcile retry attempts before the wait saturates.
pub const RECONCILE_MAX_ATTEMPTS: u32 = 6;

/// Fresh memory-finalization context per shutdown attempt.
pub const FINALIZE_CONTEXT_TIMEOUT: Duration = Duration::from_secs(30);

/// Terminal proposal summary ceiling in bytes, matching the host.
pub const MAX_COMMIT_SUMMARY_BYTES: usize = 2048;

/// Dialogue line ceiling in bytes, matching the host.
pub const MAX_COMMIT_LINE_BYTES: usize = 256;

/// Reconcile wait in ticks after `attempts` consecutive failures: `1, 2, 4,
/// 8, 16, 32` capped. Zero attempts means no wait is armed.
pub fn reconcile_wait_ticks(attempts: u32) -> u64 {
    match attempts {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 4,
        4 => 8,
        5 => 16,
        _ => 32,
    }
}

pub(crate) fn valid_memory_text(value: &str, maximum: usize) -> bool {
    value.len() <= maximum && !value.contains('\u{0000}')
}

pub(crate) fn valid_dialogue_line(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_COMMIT_LINE_BYTES
        && !value.contains('\u{0000}')
        && !value.chars().any(char::is_control)
        && value
            .chars()
            .next()
            .is_some_and(|first| !first.is_whitespace())
        && value
            .chars()
            .next_back()
            .is_some_and(|last| !last.is_whitespace())
}

/// Terminal dialogue reservation handed from the host to the memory owner.
///
/// The operation and base revision are reserved by the terminal proposal;
/// the mirror is never updated directly, only through a fenced commit.
#[derive(Clone, Debug, PartialEq)]
pub struct CommitReservation {
    pub companion: CompanionId,
    pub memory_epoch: u64,
    pub operation: OperationId,
    pub base_revision: u64,
    pub summary: String,
    pub line: String,
}

impl CommitReservation {
    /// Freezes one reservation; the summary and line stay within their wire
    /// shapes and the base revision must leave room for `base + 1`.
    pub fn try_new(
        companion: CompanionId,
        memory_epoch: u64,
        operation: OperationId,
        base_revision: u64,
        summary: String,
        line: String,
    ) -> Result<Self, ServerError> {
        if !valid_memory_text(&summary, MAX_COMMIT_SUMMARY_BYTES) || !valid_dialogue_line(&line) {
            return Err(ServerError::InvalidInput {
                field: "memory_proposal",
            });
        }
        if base_revision == u64::MAX {
            return Err(ServerError::InvalidInput {
                field: "base_revision",
            });
        }
        Ok(Self {
            companion,
            memory_epoch,
            operation,
            base_revision,
            summary,
            line,
        })
    }
}

/// Local memory mirror for one companion: the active record or the delete
/// tombstone, exactly like the durable lifecycle the tick side owns.
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryMirror {
    pub active: bool,
    pub epoch: u64,
    pub revision: u64,
    pub operation: Option<OperationId>,
    pub summary: String,
    pub tombstone: Option<OperationId>,
}

impl MemoryMirror {
    pub fn absent() -> Self {
        Self {
            active: true,
            epoch: 0,
            revision: 0,
            operation: None,
            summary: String::new(),
            tombstone: None,
        }
    }

    pub fn state(&self) -> MemoryState {
        if !self.active || self.revision == 0 {
            return MemoryState::Absent;
        }
        let Some(operation) = self.operation else {
            return MemoryState::Absent;
        };
        let Some(revision) = NonZeroU64::new(self.revision) else {
            return MemoryState::Absent;
        };
        MemoryState::Present {
            revision,
            operation_id: operation,
            summary: self.summary.clone(),
        }
    }
}

/// Settled commit outcome.
#[derive(Clone, Debug, PartialEq)]
pub enum CommitSettled {
    Applied {
        companion: CompanionId,
        revision: u64,
    },
    Fenced {
        companion: CompanionId,
    },
    Failed {
        companion: CompanionId,
        error: ServerError,
    },
}

/// Settled reconcile outcome for one companion.
#[derive(Clone, Debug, PartialEq)]
pub enum ReconcileSettled {
    Ready {
        companion: CompanionId,
        fulfilled: Option<CommitReservation>,
    },
    NotReady {
        companion: CompanionId,
    },
    Fenced {
        companion: CompanionId,
    },
}

/// Settled delete outcome.
#[derive(Clone, Debug, PartialEq)]
pub enum DeleteSettled {
    Deleted {
        companion: CompanionId,
        epoch: u64,
    },
    Fenced {
        companion: CompanionId,
    },
    Failed {
        companion: CompanionId,
        error: ServerError,
    },
}

/// Reconcile admission outcome: an armed backoff waits instead of erroring.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReconcileAdmit {
    Admitted,
    Waiting { ticks: u64 },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct ReconcileRetry {
    attempts: u32,
    wait_ticks: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ReconcileInflight {
    request_id: AgentRequestId,
    epoch: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CommitInflight {
    request_id: AgentRequestId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DeleteInflight {
    request_id: AgentRequestId,
    new_epoch: u64,
    tombstone: OperationId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DeleteIntent {
    new_epoch: u64,
    tombstone: OperationId,
}

/// Companion memory owner: mirrors, reservations, admitted RPCs, retry
/// backoff, and shutdown finalization for every companion.
pub struct MemoryOwner {
    agent: Box<dyn AgentHandle>,
    clock: Arc<dyn Clock + Send + Sync>,
    client: ClientInstanceId,
    namespace: NamespaceId,
    lease: Option<LeaseId>,
    mirrors: BTreeMap<CompanionId, MemoryMirror>,
    reservations: BTreeMap<CompanionId, CommitReservation>,
    commits: BTreeMap<CompanionId, CommitInflight>,
    reconciles: BTreeMap<CompanionId, ReconcileInflight>,
    deletes: BTreeMap<CompanionId, DeleteInflight>,
    delete_intents: BTreeMap<CompanionId, DeleteIntent>,
    pending_retirements: BTreeSet<AgentRequestId>,
    retries: BTreeMap<CompanionId, ReconcileRetry>,
    ready: BTreeMap<CompanionId, bool>,
    attempt: u64,
    attempt_deadline: Option<Deadline>,
    attempt_wall_deadline: Option<Instant>,
    confirmed_bases: BTreeSet<CompanionId>,
    finalize_cursor: Option<CompanionId>,
}

impl MemoryOwner {
    pub fn new(
        agent: Box<dyn AgentHandle>,
        clock: Arc<dyn Clock + Send + Sync>,
        client: ClientInstanceId,
        namespace: NamespaceId,
        lease: LeaseId,
    ) -> Self {
        Self::new_with_lease(agent, clock, client, namespace, Some(lease))
    }

    pub(crate) fn new_waiting_for_lease(
        agent: Box<dyn AgentHandle>,
        clock: Arc<dyn Clock + Send + Sync>,
        client: ClientInstanceId,
        namespace: NamespaceId,
    ) -> Self {
        Self::new_with_lease(agent, clock, client, namespace, None)
    }

    fn new_with_lease(
        agent: Box<dyn AgentHandle>,
        clock: Arc<dyn Clock + Send + Sync>,
        client: ClientInstanceId,
        namespace: NamespaceId,
        lease: Option<LeaseId>,
    ) -> Self {
        Self {
            agent,
            clock,
            client,
            namespace,
            lease,
            mirrors: BTreeMap::new(),
            reservations: BTreeMap::new(),
            commits: BTreeMap::new(),
            reconciles: BTreeMap::new(),
            deletes: BTreeMap::new(),
            delete_intents: BTreeMap::new(),
            pending_retirements: BTreeSet::new(),
            retries: BTreeMap::new(),
            ready: BTreeMap::new(),
            attempt: 0,
            attempt_deadline: None,
            attempt_wall_deadline: None,
            confirmed_bases: BTreeSet::new(),
            finalize_cursor: None,
        }
    }
}
