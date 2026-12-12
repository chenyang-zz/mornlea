use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseIdentity {
    pub request_id: AgentRequestId,
    pub client_instance_id: ClientInstanceId,
    pub namespace_id: NamespaceId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeasedIdentity {
    pub base: BaseIdentity,
    pub lease_id: LeaseId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanRequest {
    pub leased: LeasedIdentity,
    pub run_id: RunId,
    pub companion_id: CompanionId,
    pub generation: u64,
    pub snapshot_id: SnapshotId,
    pub snapshot_digest: [u8; 32],
    pub deadline_unix_ms: i64,
    pub mcp_endpoint: String,
    pub capability: String,
    pub instruction: CommandText,
}

impl PlanRequest {
    // The leased plan request mirrors the Agent HTTP contract record; fields
    // are validated as one unit before the request becomes visible.
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        leased: LeasedIdentity,
        run_id: RunId,
        companion_id: CompanionId,
        generation: u64,
        snapshot_id: SnapshotId,
        snapshot_digest: [u8; 32],
        deadline_unix_ms: i64,
        mcp_endpoint: String,
        capability: String,
        instruction: CommandText,
    ) -> Result<Self, ServerError> {
        if generation == 0 || deadline_unix_ms < 1 {
            return Err(ServerError::InvalidInput { field: "plan" });
        }
        checked_text(&mcp_endpoint, 1, 256, true)?;
        checked_text(&capability, 1, 512, true)?;
        Ok(Self {
            leased,
            run_id,
            companion_id,
            generation,
            snapshot_id,
            snapshot_digest,
            deadline_unix_ms,
            mcp_endpoint,
            capability,
            instruction,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanBlock {
    Brick,
    Chest,
    Clay,
    Cobblestone,
    Dirt,
    Furnace,
    Glass,
    Grass,
    Gravel,
    IronBlock,
    Leaves,
    LightBlock,
    MossyCobblestone,
    OakLog,
    OakPlanks,
    RoofTile,
    Sand,
    SmoothStone,
    SnowBlock,
    Stone,
    StoneBrick,
    WhiteWool,
    Workbench,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanStep {
    GoTo {
        x: i32,
        y: i32,
        z: i32,
    },
    Mine {
        x: i32,
        y: i32,
        z: i32,
    },
    Place {
        x: i32,
        y: i32,
        z: i32,
        block: PlanBlock,
    },
    Follow {
        player_id: PlayerId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentPlan {
    pub summary: String,
    pub steps: Vec<PlanStep>,
}

impl AgentPlan {
    pub fn try_new(summary: String, steps: Vec<PlanStep>) -> Result<Self, ServerError> {
        if steps.is_empty() || steps.len() > PLAN_STEP_LIMIT {
            return Err(ServerError::InvalidInput {
                field: "plan_steps",
            });
        }
        checked_text(&summary, 1, 512, true)?;
        for step in &steps {
            let y = match step {
                PlanStep::GoTo { y, .. } | PlanStep::Mine { y, .. } | PlanStep::Place { y, .. } => {
                    Some(*y)
                }
                PlanStep::Follow { .. } => None,
            };
            if let Some(y) = y
                && !(BLOCK_Y_MIN..=BLOCK_Y_MAX).contains(&y)
            {
                return Err(ServerError::InvalidInput { field: "plan_y" });
            }
        }
        if let Some(index) = steps
            .iter()
            .position(|step| matches!(step, PlanStep::Follow { .. }))
            && (index + 1 != steps.len()
                || steps
                    .iter()
                    .filter(|step| matches!(step, PlanStep::Follow { .. }))
                    .count()
                    != 1)
        {
            return Err(ServerError::InvalidInput {
                field: "plan_follow",
            });
        }
        Ok(Self { summary, steps })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialogueProgress {
    GoTo,
    Mine,
    Place,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialogueFact {
    Start,
    Progress(DialogueProgress),
    FirstArrival,
    Idle,
    Terminal {
        failed: bool,
        reason: DialogueFailure,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DialogueFailure {
    None,
    PlannerUnavailable,
    InvalidPlan,
    PathUnreachable,
    WorldChanged,
    InventoryFull,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogueEnvironment {
    pub exposed_blocks: Vec<(BlockPos, u16)>,
    pub heights: Vec<(i32, i32, i32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogueRequest {
    pub leased: LeasedIdentity,
    pub run_id: RunId,
    pub companion_id: CompanionId,
    pub generation: u64,
    pub memory_epoch: u64,
    pub deadline_unix_ms: i64,
    pub persona: String,
    pub fact_node: DialogueFact,
    pub environment: DialogueEnvironment,
    pub terminal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemoryState {
    Absent,
    Present {
        revision: NonZeroU64,
        operation_id: OperationId,
        summary: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReconcileRequest {
    Active {
        leased: LeasedIdentity,
        companion_id: CompanionId,
        memory_epoch: u64,
        mirror: MemoryState,
    },
    Inactive {
        leased: LeasedIdentity,
        companion_id: CompanionId,
        memory_epoch: u64,
        tombstone_operation_id: OperationId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRequest {
    pub leased: LeasedIdentity,
    pub companion_id: CompanionId,
    pub memory_epoch: u64,
    pub base_revision: u64,
    pub operation_id: OperationId,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteRequest {
    pub leased: LeasedIdentity,
    pub companion_id: CompanionId,
    pub old_memory_epoch: u64,
    pub new_memory_epoch: u64,
    pub tombstone_operation_id: OperationId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CancelRequest {
    pub leased: LeasedIdentity,
    pub run_id: RunId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentRequest {
    Acquire(BaseIdentity),
    Heartbeat(LeasedIdentity),
    Release(LeasedIdentity),
    Plan(PlanRequest),
    Cancel(CancelRequest),
    Dialogue(DialogueRequest),
    Reconcile(ReconcileRequest),
    Commit(CommitRequest),
    Delete(DeleteRequest),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanResponse {
    pub leased: LeasedIdentity,
    pub run_id: RunId,
    pub companion_id: CompanionId,
    pub generation: u64,
    pub snapshot_id: SnapshotId,
    pub snapshot_digest: [u8; 32],
    pub plan: AgentPlan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogueResponse {
    pub leased: LeasedIdentity,
    pub run_id: RunId,
    pub companion_id: CompanionId,
    pub generation: u64,
    pub memory_epoch: u64,
    pub line: String,
    pub memory_proposal: Option<MemoryProposal>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryProposal {
    pub operation_id: OperationId,
    pub base_revision: u64,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReconcileResponse {
    Active {
        leased: LeasedIdentity,
        companion_id: CompanionId,
        memory_epoch: u64,
        memory: MemoryState,
    },
    Inactive {
        leased: LeasedIdentity,
        companion_id: CompanionId,
        memory_epoch: u64,
        tombstone_operation_id: OperationId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitResponse {
    pub leased: LeasedIdentity,
    pub companion_id: CompanionId,
    pub memory_epoch: u64,
    pub operation_id: OperationId,
    pub committed_revision: NonZeroU64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteResponse {
    pub leased: LeasedIdentity,
    pub companion_id: CompanionId,
    pub memory_epoch: u64,
    pub tombstone_operation_id: OperationId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CancelResponse {
    pub leased: LeasedIdentity,
    pub run_id: RunId,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaseResponse {
    pub leased: LeasedIdentity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentResponse {
    Acquire(LeaseResponse),
    Heartbeat(LeaseResponse),
    Release(LeaseResponse),
    Plan(PlanResponse),
    Cancel(CancelResponse),
    Dialogue(DialogueResponse),
    Reconcile(ReconcileResponse),
    Commit(CommitResponse),
    Delete(DeleteResponse),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentPoll {
    Pending,
    Completed(AgentResponse),
    Failed(ServerError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrozenLease {
    pub client: ClientInstanceId,
    pub namespace: NamespaceId,
    pub lease: LeaseId,
    pub lease_fence: u64,
    pub expires_at: Instant,
}

pub trait AgentHandle {
    fn submit(&mut self, request: AgentRequest) -> Result<AgentRequestId, ServerError>;
    fn poll(&mut self, id: AgentRequestId) -> AgentPoll;
    /// Retires local request ownership. Already absent ownership succeeds without
    /// wire work; a first join error may be reported after ownership is reclaimed.
    fn cancel(&mut self, id: AgentRequestId, deadline: Deadline) -> Result<(), ServerError>;
    fn freeze(&mut self, clock: &dyn Clock) -> Option<FrozenLease>;
    fn release(&mut self, lease: &FrozenLease, deadline: Deadline) -> Result<(), ServerError>;
    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError>;
}
