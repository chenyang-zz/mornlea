//! Companion memory ownership: reconcile, commit, delete, and shutdown
//! finalization over the loopback Agent boundary.
//!
//! The owner consumes the accepted wire and lease provider through
//! [`AgentHandle`]. Reconcile runs on lease acquire and reacquire; a commit
//! must echo the epoch and operation with `revision == base + 1`, and an
//! unknown commit retries the same operation instead of opening a new
//! dialogue. Delete advances the epoch by exactly one and bars the old epoch
//! from resurrection. One companion's reconcile failure never stops the
//! later companions, and retries back off `1, 2, 4, 8, 16, 32` ticks capped.
//! Shutdown finalization uses a fresh context of at most 30 seconds per
//! attempt and retains every unresolved operation identity.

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

/// Reports whether text fits the memory wire shape: byte-bounded with no
/// NUL, mirroring the accepted `memory_summary` and `persona_text` rules.
pub(crate) fn valid_memory_text(value: &str, maximum: usize) -> bool {
    value.len() <= maximum && !value.contains('\u{0000}')
}

/// Reports whether a dialogue line fits the wire shape: bounded nonempty
/// text with no NUL, no controls, and no edge whitespace, mirroring the
/// accepted `dialogue_line` codec rule.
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
    /// Companion the memory belongs to.
    pub companion: CompanionId,
    /// Epoch the reservation was composed under.
    pub memory_epoch: u64,
    /// Reserved operation identity.
    pub operation: OperationId,
    /// Revision the commit must advance from.
    pub base_revision: u64,
    /// Proposed summary text.
    pub summary: String,
    /// Dialogue line the commit carries.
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
    /// Whether the mirror holds live memory rather than a tombstone.
    pub active: bool,
    /// Epoch of the mirror.
    pub epoch: u64,
    /// Committed revision, zero when memory is absent.
    pub revision: u64,
    /// Operation that wrote the revision, if any.
    pub operation: Option<OperationId>,
    /// Committed summary text.
    pub summary: String,
    /// Tombstone operation for an inactive mirror, if any.
    pub tombstone: Option<OperationId>,
}

impl MemoryMirror {
    /// Absent memory at the zero epoch.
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

    /// Renders the mirror as the reconcile wire state.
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
    /// Commit applied with the committed revision.
    Applied {
        /// Companion the commit belonged to.
        companion: CompanionId,
        /// Committed revision.
        revision: u64,
    },
    /// Response identities did not match the reservation; it is kept.
    Fenced {
        /// Companion the commit belonged to.
        companion: CompanionId,
    },
    /// Commit RPC failed; the same operation stays reserved for retry.
    Failed {
        /// Companion the commit belonged to.
        companion: CompanionId,
        /// Wire failure that keeps the reservation.
        error: ServerError,
    },
}

/// Settled reconcile outcome for one companion.
#[derive(Clone, Debug, PartialEq)]
pub enum ReconcileSettled {
    /// Mirror converged with the service; an optional fulfilled reservation
    /// carries the dialogue line the caller may now present.
    Ready {
        /// Companion the reconcile belonged to.
        companion: CompanionId,
        /// Reservation the remote state confirmed, if any.
        fulfilled: Option<CommitReservation>,
    },
    /// Mirror diverged or the RPC failed; the companion retries on backoff
    /// while later companions proceed.
    NotReady {
        /// Companion the reconcile belonged to.
        companion: CompanionId,
    },
    /// Response epoch did not match the request; nothing changed.
    Fenced {
        /// Companion the reconcile belonged to.
        companion: CompanionId,
    },
}

/// Settled delete outcome.
#[derive(Clone, Debug, PartialEq)]
pub enum DeleteSettled {
    /// Tombstone installed with the advanced epoch.
    Deleted {
        /// Companion the delete belonged to.
        companion: CompanionId,
        /// Epoch after the exact `+1` advance.
        epoch: u64,
    },
    /// Response identities did not match; the mirror is kept.
    Fenced {
        /// Companion the delete belonged to.
        companion: CompanionId,
    },
    /// Delete RPC failed; the mirror is kept.
    Failed {
        /// Companion the delete belonged to.
        companion: CompanionId,
        /// Wire failure that keeps the mirror.
        error: ServerError,
    },
}

/// Reconcile admission outcome: an armed backoff waits instead of erroring.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReconcileAdmit {
    /// Request admitted.
    Admitted,
    /// Retry wait still armed; no request was sent.
    Waiting {
        /// Ticks still armed before the next attempt.
        ticks: u64,
    },
}

/// Per-companion reconcile retry state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct ReconcileRetry {
    attempts: u32,
    wait_ticks: u64,
}

/// Admitted reconcile record for response binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ReconcileInflight {
    request_id: AgentRequestId,
    epoch: u64,
}

/// Admitted commit record for response binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CommitInflight {
    request_id: AgentRequestId,
}

/// Admitted delete record for response binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DeleteInflight {
    request_id: AgentRequestId,
    new_epoch: u64,
    tombstone: OperationId,
}

/// A delete's semantic identity survives retirement of its HTTP attempt.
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
    /// Creates an owner over the Agent provider with the current lease.
    pub fn new(
        agent: Box<dyn AgentHandle>,
        clock: Arc<dyn Clock + Send + Sync>,
        client: ClientInstanceId,
        namespace: NamespaceId,
        lease: LeaseId,
    ) -> Self {
        Self::new_with_lease(agent, clock, client, namespace, Some(lease))
    }

    /// Creates an owner before the asynchronous lease worker has acquired a
    /// namespace lease. Pending semantic work is retained until `set_lease`.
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
