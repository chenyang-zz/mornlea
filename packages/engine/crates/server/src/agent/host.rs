//! Companion plan and dialogue task host over [`AgentHandle`] and [`SnapshotPort`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use domain::{BlockPos, CompanionId};

use super::memory::{CommitReservation, valid_dialogue_line, valid_memory_text};
use crate::contracts::{
    AgentErrorCode, AgentHandle, AgentPlan, AgentPoll, AgentRequest, AgentRequestId, AgentResponse,
    BaseIdentity, CancelRequest, ClientInstanceId, Clock, CompanionAction, CompanionActionEnvelope,
    Deadline, DialogueEnvironment, DialogueFact, DialogueRequest, DialogueResponse, LeaseId,
    LeasedIdentity, NamespaceId, PlanRequest, PlanResponse, PlanStep, Resource, RunId, ServerError,
    SnapshotId, SnapshotPort,
};
use crate::core::companion_ingress::CompanionTaskGate;
use crate::core::companion_runner::plan_block_id;
use crate::core::plan_validation::{PlanCheckFailure, validate_plan_against_snapshots};

pub use crate::contracts::CurrentWorld;

mod identity;
use identity::{base64url_unpadded, valid_line, valid_persona};
mod dispatch;
mod install;
mod outcomes;

/// Maximum combined concurrent plan and dialogue workers.
pub const WORKER_CAPACITY: usize = 4;

/// Valid plans waiting for tick install, at most one queue entry per worker.
pub const TASK_CAPACITY: usize = 4;

/// Polled outcomes waiting for tick install.
pub const OUTCOME_CAPACITY: usize = 4;

/// Independent `CancelRun` budget on failure paths; the run exists only after
/// the request was admitted.
pub const CANCEL_RUN_TIMEOUT: Duration = Duration::from_millis(100);

/// Dialogue RPC timeout and snapshot registration horizon.
pub const DIALOGUE_TIMEOUT: Duration = Duration::from_secs(30);

/// Snapshot registration horizon for plan dispatch.
pub const PLAN_REGISTER_TIMEOUT: Duration = Duration::from_secs(30);

/// Hard ceiling for a dialogue RPC deadline.
pub const DIALOGUE_TIMEOUT_MAX: Duration = Duration::from_secs(60);

/// Persona text ceiling in bytes.
pub const MAX_PERSONA_BYTES: usize = 4096;

/// Dialogue line ceiling in bytes.
pub const MAX_LINE_BYTES: usize = 256;

/// Terminal proposal summary ceiling in bytes.
pub const MAX_PROPOSAL_SUMMARY_BYTES: usize = 2048;

const BASE64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

const CANCEL_ID_SALT: u64 = 0x9e37_79b9_7f4a_7c15;

pub struct PlanDispatch {
    pub companion: CompanionId,
    pub generation: u64,
    pub request_id: AgentRequestId,
    pub run_id: RunId,
    pub client: ClientInstanceId,
    pub namespace: NamespaceId,
    pub lease: LeaseId,
    pub lease_fence: u64,
    pub snapshot: crate::contracts::PlanningSnapshot,
    pub source_tick: u64,
    pub deadline_unix_ms: i64,
}

pub struct DialogueDispatch {
    pub companion: CompanionId,
    pub generation: u64,
    pub memory_epoch: u64,
    pub request_id: AgentRequestId,
    pub run_id: RunId,
    pub client: ClientInstanceId,
    pub namespace: NamespaceId,
    pub lease: LeaseId,
    pub lease_fence: u64,
    pub persona: String,
    pub fact: DialogueFact,
    pub environment: DialogueEnvironment,
    pub terminal: bool,
    pub deadline_unix_ms: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlanTicket {
    pub companion: CompanionId,
    pub attempt: u64,
    pub request_id: AgentRequestId,
}

/// Dialogue admission outcome: over-capacity dialogue is skipped, never
/// queued, while invalid input is a hard refusal before any side effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialogueAdmit {
    Admitted {
        companion: CompanionId,
        attempt: u64,
        request_id: AgentRequestId,
    },
    Skipped,
}

/// Tick install rejection cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallReject {
    StaleIdentities,
    WorldChanged,
    InvalidPlan,
    TaskFull,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstallRejection {
    pub companion: CompanionId,
    pub attempt: u64,
    pub reason: InstallReject,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DialogueLine {
    pub companion: CompanionId,
    pub line: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstalledPlan {
    pub companion: CompanionId,
    pub attempt: u64,
    pub plan: AgentPlan,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstallReport {
    pub installed: usize,
    pub envelopes: Vec<CompanionActionEnvelope>,
    pub lines: Vec<DialogueLine>,
    pub reservations: Vec<CommitReservation>,
    pub rejected: Vec<InstallRejection>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DrainReport {
    pub completed: usize,
    pub failed: usize,
}

/// Failure classification for a business outcome: an invalid model output
/// fails the plan, while malformed, protocol, lease, or transport failures
/// only mark the plan unavailable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanFailKind {
    InvalidPlan,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlanFailure {
    pub companion: CompanionId,
    pub attempt: u64,
    pub kind: PlanFailKind,
}

fn classify_failure(error: &ServerError) -> PlanFailKind {
    match error {
        ServerError::Agent {
            code: AgentErrorCode::InvalidModelOutput,
            ..
        } => PlanFailKind::InvalidPlan,
        _ => PlanFailKind::Unavailable,
    }
}

struct PlanSlot {
    companion: CompanionId,
    generation: u64,
    attempt: u64,
    request_id: AgentRequestId,
    run_id: RunId,
    snapshot_id: SnapshotId,
    digest: [u8; 32],
    lease: LeaseId,
    fence: u64,
    client: ClientInstanceId,
    namespace: NamespaceId,
    frozen: crate::contracts::PlanningSnapshot,
    terminal_transferred: bool,
}

struct DialogueSlot {
    companion: CompanionId,
    generation: u64,
    memory_epoch: u64,
    attempt: u64,
    request_id: AgentRequestId,
    run_id: RunId,
    lease: LeaseId,
    fence: u64,
    client: ClientInstanceId,
    namespace: NamespaceId,
    terminal: bool,
    terminal_transferred: bool,
}

enum QueuedOutcome {
    Plan {
        companion: CompanionId,
        attempt: u64,
        response: PlanResponse,
    },
    Dialogue {
        companion: CompanionId,
        attempt: u64,
        response: DialogueResponse,
    },
}

struct QueuedPlan {
    companion: CompanionId,
    attempt: u64,
    plan: AgentPlan,
}

/// Companion plan and dialogue task host with bounded worker, task, and outcome queues.
/// Polling runs off-tick; [`PlanHost::install`] runs at the tick boundary without I/O.
pub struct PlanHost {
    plans: BTreeMap<CompanionId, PlanSlot>,
    dialogues: BTreeMap<CompanionId, DialogueSlot>,
    attempts: BTreeMap<CompanionId, u64>,
    dialogue_attempts: BTreeMap<CompanionId, u64>,
    tasks: VecDeque<QueuedPlan>,
    outcomes: VecDeque<QueuedOutcome>,
    failures: Vec<PlanFailure>,
    cancel_counter: u64,
    pending_retirements: BTreeSet<AgentRequestId>,
}

impl PlanHost {
    pub fn new() -> Self {
        Self {
            plans: BTreeMap::new(),
            dialogues: BTreeMap::new(),
            attempts: BTreeMap::new(),
            dialogue_attempts: BTreeMap::new(),
            tasks: VecDeque::new(),
            outcomes: VecDeque::new(),
            failures: Vec::new(),
            cancel_counter: 0,
            pending_retirements: BTreeSet::new(),
        }
    }

    pub fn plan_inflight(&self, companion: CompanionId) -> bool {
        self.plans.contains_key(&companion)
    }

    pub fn dialogue_inflight(&self, companion: CompanionId) -> bool {
        self.dialogues.contains_key(&companion)
    }

    /// Companions with a polled plan outcome waiting for tick install,
    /// in outcome order. Dialogue outcomes are not listed.
    pub fn outcome_companions(&self) -> Vec<CompanionId> {
        let mut companions = Vec::new();
        for outcome in &self.outcomes {
            if let QueuedOutcome::Plan { companion, .. } = outcome
                && !companions.contains(companion)
            {
                companions.push(*companion);
            }
        }
        companions
    }

    /// Releases one companion's plan gate when it still names this
    /// attempt, returning whether a gate was released. A newer slot is
    /// never cleared by an older attempt.
    pub fn clear_plan_gate(&mut self, companion: CompanionId, attempt: u64) -> bool {
        if self
            .plans
            .get(&companion)
            .is_some_and(|slot| slot.attempt == attempt)
        {
            self.plans.remove(&companion);
            return true;
        }
        false
    }

    pub fn task_len(&self) -> usize {
        self.tasks.len()
    }

    pub fn outcome_len(&self) -> usize {
        self.outcomes.len()
    }

    pub fn attempt(&self, companion: CompanionId) -> Option<u64> {
        self.attempts.get(&companion).copied()
    }

    pub fn take_failures(&mut self) -> Vec<PlanFailure> {
        std::mem::take(&mut self.failures)
    }

    pub fn take_installed(&mut self) -> Vec<InstalledPlan> {
        self.tasks
            .drain(..)
            .map(|queued| InstalledPlan {
                companion: queued.companion,
                attempt: queued.attempt,
                plan: queued.plan,
            })
            .collect()
    }
}

impl Default for PlanHost {
    fn default() -> Self {
        Self::new()
    }
}
