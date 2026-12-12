//! Companion plan and dialogue task host over the loopback Agent boundary.
//!
//! The host consumes the accepted wire and lease provider through
//! [`AgentHandle`] and the accepted frozen-snapshot provider through
//! [`SnapshotPort`]; it never touches the Python Agent process, embeds no
//! interpreter, and opens no channel other than the loopback HTTP and MCP
//! contracts. Dispatch freezes the authoritative snapshot, the private
//! `source_tick`, and a `u64` attempt, registers the snapshot before the
//! request, and records the exact dispatch identities. Outcomes are polled
//! off the tick and installed at the tick boundary, where the active slot,
//! generation, attempt, fence, run, snapshot, and digest are checked and the
//! current world is revalidated before any action is emitted. The task runner
//! alone emits [`CompanionActionEnvelope`] values for the sessionless
//! ingress; a stale outcome can never clear another in-flight gate. Worker,
//! queue, and outcome capacity are bounded; admission refuses before any side
//! effect once a bound is reached.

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

/// Shared bound for plan and dialogue workers, matching the Go companion
/// `MaxActive` model slots.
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

/// Snapshot registration horizon for plan dispatch; same value as the
/// dialogue timeout by packet, named separately so the plan path does not
/// read as dialogue-coupled.
pub const PLAN_REGISTER_TIMEOUT: Duration = Duration::from_secs(30);

/// Hard ceiling for a dialogue RPC deadline.
pub const DIALOGUE_TIMEOUT_MAX: Duration = Duration::from_secs(60);

/// Persona text ceiling in bytes.
pub const MAX_PERSONA_BYTES: usize = 4096;

/// Dialogue line ceiling in bytes.
pub const MAX_LINE_BYTES: usize = 256;

/// Terminal proposal summary ceiling in bytes.
pub const MAX_PROPOSAL_SUMMARY_BYTES: usize = 2048;

/// Unpadded base64url alphabet for the snapshot capability bearer.
const BASE64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Salt mixing the host cancel counter into distinct v4 correlation ids.
const CANCEL_ID_SALT: u64 = 0x9e37_79b9_7f4a_7c15;

/// Plan dispatch frozen by the caller: the snapshot carries the instruction
/// and the frozen context, while the surrounding identities are separate
/// correlation records that never travel on the wire.
pub struct PlanDispatch {
    /// Companion the plan is for.
    pub companion: CompanionId,
    /// Task generation the plan belongs to.
    pub generation: u64,
    /// Caller-minted business request id.
    pub request_id: AgentRequestId,
    /// Caller-minted run id.
    pub run_id: RunId,
    /// Client instance owning the lease.
    pub client: ClientInstanceId,
    /// Namespace owning the lease.
    pub namespace: NamespaceId,
    /// Lease the business request names.
    pub lease: LeaseId,
    /// Fence observed with the lease.
    pub lease_fence: u64,
    /// Authoritative snapshot to freeze and register.
    pub snapshot: crate::contracts::PlanningSnapshot,
    /// Private authority tick the snapshot was taken at.
    pub source_tick: u64,
    /// Business deadline as unix milliseconds.
    pub deadline_unix_ms: i64,
}

/// Dialogue dispatch frozen by the caller.
pub struct DialogueDispatch {
    /// Companion the line is for.
    pub companion: CompanionId,
    /// Task generation the dialogue belongs to.
    pub generation: u64,
    /// Memory epoch the dialogue was composed under.
    pub memory_epoch: u64,
    /// Caller-minted business request id.
    pub request_id: AgentRequestId,
    /// Caller-minted run id.
    pub run_id: RunId,
    /// Client instance owning the lease.
    pub client: ClientInstanceId,
    /// Namespace owning the lease.
    pub namespace: NamespaceId,
    /// Lease the business request names.
    pub lease: LeaseId,
    /// Fence observed with the lease.
    pub lease_fence: u64,
    /// Persona text, at most [`MAX_PERSONA_BYTES`] bytes with no NUL.
    pub persona: String,
    /// Dialogue fact node driving the line.
    pub fact: DialogueFact,
    /// Frozen environment facts for the line.
    pub environment: DialogueEnvironment,
    /// Whether this is the terminal node of the dialogue.
    pub terminal: bool,
    /// Business deadline as unix milliseconds, at most 60 seconds out.
    pub deadline_unix_ms: i64,
}

/// Admission receipt for one plan dispatch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlanTicket {
    /// Companion the plan was dispatched for.
    pub companion: CompanionId,
    /// Attempt allocated to this dispatch.
    pub attempt: u64,
    /// Business request id carrying the plan RPC.
    pub request_id: AgentRequestId,
}

/// Dialogue admission outcome: over-capacity dialogue is skipped, never
/// queued, while invalid input is a hard refusal before any side effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialogueAdmit {
    /// Request admitted with the allocated attempt.
    Admitted {
        /// Companion the dialogue was dispatched for.
        companion: CompanionId,
        /// Attempt allocated to this dispatch.
        attempt: u64,
        /// Business request id carrying the dialogue RPC.
        request_id: AgentRequestId,
    },
    /// Skipped because a dialogue is already in flight or workers are full.
    Skipped,
}

/// Tick install rejection cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallReject {
    /// Outcome identities do not match the active slot; the slot is kept.
    StaleIdentities,
    /// Current world drifted from the frozen plan; the slot is released.
    WorldChanged,
    /// Plan or dialogue payload is invalid; the slot is released.
    InvalidPlan,
    /// Task queue is full; the validated plan is dropped and the slot freed.
    TaskFull,
}

/// One rejected outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct InstallRejection {
    /// Companion the outcome named.
    pub companion: CompanionId,
    /// Attempt the outcome named.
    pub attempt: u64,
    /// Why the outcome was rejected.
    pub reason: InstallReject,
}

/// Non-terminal speech effect for the caller to present.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogueLine {
    /// Companion speaking the line.
    pub companion: CompanionId,
    /// Line text, within [`MAX_LINE_BYTES`] bytes.
    pub line: String,
}

/// Valid plan admitted to the task queue for the downstream task runner.
#[derive(Clone, Debug, PartialEq)]
pub struct InstalledPlan {
    /// Companion the plan belongs to.
    pub companion: CompanionId,
    /// Attempt that produced the plan.
    pub attempt: u64,
    /// Validated plan steps.
    pub plan: AgentPlan,
}

/// Tick install summary: installed plans with their first actions, speech
/// lines, terminal memory reservations, and rejections.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstallReport {
    /// Valid plans moved into the task queue.
    pub installed: usize,
    /// First actions emitted by the task runner, in install order.
    pub envelopes: Vec<CompanionActionEnvelope>,
    /// Speech lines to present, in install order.
    pub lines: Vec<DialogueLine>,
    /// Terminal reservations for the memory owner, in install order.
    pub reservations: Vec<CommitReservation>,
    /// Rejected outcomes, in install order.
    pub rejected: Vec<InstallRejection>,
}

/// Drain summary: polled business outcomes now awaiting tick install.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DrainReport {
    /// Newly queued outcomes.
    pub completed: usize,
    /// Cleaned failure paths.
    pub failed: usize,
}

/// Failure classification for a business outcome: an invalid model output
/// fails the plan, while malformed, protocol, lease, or transport failures
/// only mark the plan unavailable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanFailKind {
    /// Model output refused by the contract.
    InvalidPlan,
    /// Request never produced a usable answer.
    Unavailable,
}

/// One cleaned business failure for the tick-side task lanes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlanFailure {
    /// Companion the failed request belonged to.
    pub companion: CompanionId,
    /// Attempt the failed request belonged to.
    pub attempt: u64,
    /// How the failure classifies.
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

/// One active plan slot: the frozen dispatch identities plus the frozen
/// snapshot the install revalidation reads.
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

/// One active dialogue: the frozen dispatch identities for outcome binding.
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

/// Queued successful outcome awaiting tick install.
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

/// Queued valid plan awaiting the task runner.
struct QueuedPlan {
    companion: CompanionId,
    attempt: u64,
    plan: AgentPlan,
}

/// Companion plan and dialogue task host.
///
/// The host owns at most [`WORKER_CAPACITY`] combined plan and dialogue
/// workers, one plan plus one dialogue slot per companion, a task queue of
/// at most [`TASK_CAPACITY`] valid plans, and an outcome queue of at most
/// [`OUTCOME_CAPACITY`] polled outcomes. Polling and cleanup run off the
/// tick; only [`PlanHost::install`] runs at the tick boundary and it performs
/// no I/O.
pub struct PlanHost {
    plans: BTreeMap<CompanionId, PlanSlot>,
    dialogues: BTreeMap<CompanionId, DialogueSlot>,
    attempts: BTreeMap<CompanionId, u64>,
    dialogue_attempts: BTreeMap<CompanionId, u64>,
    tasks: VecDeque<QueuedPlan>,
    outcomes: VecDeque<QueuedOutcome>,
    failures: Vec<PlanFailure>,
    cancel_counter: u64,
    // Retirement retains HTTP ownership independently of tick install slots.
    pending_retirements: BTreeSet<AgentRequestId>,
}

impl PlanHost {
    /// Creates an empty host; no workers exist until the first dispatch.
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

    /// Whether the companion holds an in-flight plan gate.
    pub fn plan_inflight(&self, companion: CompanionId) -> bool {
        self.plans.contains_key(&companion)
    }

    /// Whether the companion holds an in-flight dialogue request.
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

    /// Number of valid plans waiting for the task runner.
    pub fn task_len(&self) -> usize {
        self.tasks.len()
    }

    /// Number of polled outcomes waiting for tick install.
    pub fn outcome_len(&self) -> usize {
        self.outcomes.len()
    }

    /// Attempt most recently allocated for the companion, if any.
    pub fn attempt(&self, companion: CompanionId) -> Option<u64> {
        self.attempts.get(&companion).copied()
    }

    /// Takes cleaned business failures for the tick-side task lanes.
    pub fn take_failures(&mut self) -> Vec<PlanFailure> {
        std::mem::take(&mut self.failures)
    }

    /// Takes validated plans for the task runner, in install order.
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
