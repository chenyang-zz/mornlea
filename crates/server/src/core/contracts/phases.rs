use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RulePhase {
    PlayerCommand,
    CompanionIntent,
    Acquire,
    PlayerRegenStarvation,
    Eating,
    BowDraw,
    PlayerPrePhysicsOxygen,
    PlayerMotion,
    PlayerPostPhysics,
    CompanionMotion,
    HostileActions,
    HostileMotion,
    Combat,
    HostileBurnDistant,
    ProjectileStep,
    FallingBlockStep,
    HostilePlayerDeaths,
    PassiveStepDeaths,
    CompanionPlacement,
    Interaction,
    SleepSettlement,
    DropStep,
    FurnaceStep,
    FluidRescan,
    FluidUpdate,
    Trample,
    SnowFootprint,
    RandomBlock,
    ContainerMove,
    MiningStep,
    WorkbenchLifecycle,
    Support,
    Publish,
    EnvironmentEnd,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuleCall<'a> {
    pub phase: RulePhase,
    pub actor: Option<ActorKey>,
    pub command: Option<&'a CommandEnvelope>,
    pub internal: Option<&'a AuthorityInteraction>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InteractionKind {
    Door,
    Bed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuthorityInteraction {
    pub session: SessionKey,
    pub look: LookAngles,
    pub kind: InteractionKind,
    pub sequence: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhaseReport {
    pub examined: usize,
    pub applied: usize,
    pub carried: usize,
    pub rejected: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CompanionAction {
    Move {
        move_x: i8,
        move_z: i8,
        jump: bool,
        yaw: f32,
    },
    MineHold {
        target: BlockPos,
    },
    MineRelease,
    Place {
        target: BlockPos,
        block: u16,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompanionActionEnvelopeParts {
    pub companion_id: CompanionId,
    pub source_tick: u64,
    pub request_id: AgentRequestId,
    pub run_id: RunId,
    pub snapshot_id: SnapshotId,
    pub generation: u64,
    pub attempt: u64,
    pub snapshot_digest: [u8; 32],
    pub action: CompanionAction,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompanionActionEnvelope {
    pub companion_id: CompanionId,
    pub source_tick: u64,
    pub request_id: AgentRequestId,
    pub run_id: RunId,
    pub snapshot_id: SnapshotId,
    pub generation: u64,
    pub attempt: u64,
    pub snapshot_digest: [u8; 32],
    pub action: CompanionAction,
}

impl CompanionActionEnvelope {
    pub fn try_new(parts: CompanionActionEnvelopeParts) -> Result<Self, ServerError> {
        let CompanionActionEnvelopeParts {
            companion_id,
            source_tick,
            request_id,
            run_id,
            snapshot_id,
            generation,
            attempt,
            snapshot_digest,
            action,
        } = parts;
        if generation == 0 || attempt == 0 {
            return Err(ServerError::InvalidInput {
                field: "companion_generation",
            });
        }
        if let CompanionAction::Move { yaw, .. } = action
            && !yaw.is_finite()
        {
            return Err(ServerError::InvalidInput { field: "yaw" });
        }
        if let CompanionAction::Place { block, .. } = action
            && !registered_block(block)
        {
            return Err(ServerError::InvalidInput { field: "block" });
        }
        Ok(Self {
            companion_id,
            source_tick,
            request_id,
            run_id,
            snapshot_id,
            generation,
            attempt,
            snapshot_digest,
            action,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScheduledInput {
    pub earliest_tick: u64,
    pub session: SessionKey,
    pub intent: PlayIntent,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FixtureInput {
    Human(ScheduledInput),
    Companion {
        earliest_tick: u64,
        value: CompanionActionEnvelope,
    },
    Internal {
        earliest_tick: u64,
        value: AuthorityInteraction,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct FixtureState {
    pub runtime: Vec<ActorRuntime>,
    pub actors: Vec<ActorRecord>,
    pub chunks: Vec<(ChunkKey, u64, u64, Chunk)>,
    pub inventories: Vec<(ActorKey, InventoryRecord)>,
    pub containers: Vec<ContainerRecord>,
    pub work: WorkState,
    pub sleep: SleepState,
    pub projectiles: Vec<ProjectileRecord>,
    pub drops: Vec<DropRecord>,
    pub world: WorldState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expected {
    pub events: Vec<RoutedEvent>,
    pub state_sha256: [u8; 32],
    pub class: Option<RuleReject>,
    pub counters: TickCounters,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Observed {
    pub events: Vec<RoutedEvent>,
    pub counters: TickCounters,
    pub state_sha256: [u8; 32],
    pub class: Option<RuleReject>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fixture {
    pub seed: u64,
    pub initial: FixtureState,
    pub schedule: Vec<FixtureInput>,
    pub expected: Expected,
    pub budgets: Vec<(u64, TickBudget)>,
}
