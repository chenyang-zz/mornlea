//! Checked server contracts.
//!
//! Field names and constructor ceilings come from the authoritative-server
//! execution and seam plans. A constructor that rejects a value does so before
//! it allocates. These types are not wire records and not save records.

use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::time::{Duration, Instant};

use domain::{
    BlockPos, ChunkPos, CommandEnvelope, CommandText, CompanionId, ContainerRef, CraftingSize,
    Dimension, DragMode, DropId, FiniteVec3, HostileId, HotbarSlot, LookAngles, MenuTarget,
    MotionState, PassiveId, PlayerControl, PlayerId, ProjectileId, ProjectileKind, RejectReason,
    RoutedEvent, SurvivalState, Weather, WorldState, registered_block,
};
use engine::native::contracts::PhysicsTuning;
use protocol::{AdmittedLogin, PlayIntent, ServerPacket};
use storage::{
    Chunk, ChunkSave, CompanionBody, CompanionSave, HostileMob, HostileMobs, ItemStack, Metadata,
    PassiveMob, PassiveMobs, PlayerSave, StoredCompanionTask,
};

mod errors;
pub use errors::{
    AgentErrorCode, CloseReason, Operation, Resource, RuleReject, ServerError, ServerPhase,
    SessionPhase, StorageFailure, TransportKind,
};
mod limits;
use limits::check_ceiling;
pub use limits::{SaveOccupancy, ServerLimits, StoreLimits};
mod session;
pub use session::{
    ChunkKey, ChunkResult, Clock, CompanionReceipt, ControlReply, Deadline, FrozenAuthority,
    SaveKey, ServerEndpoint, SessionFacts, SubmissionReceipt, TickCounters, TickPublication,
};
mod actors;
pub use actors::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, CapturedContainer, ContainerRecord,
    ContainerSlots, InventoryPatch, InventoryRecord, ViewLease,
};
mod combat;
pub use combat::{
    DamageCause, DamageIntent, DropBatch, DropRecord, DropSource, HostileMeleeAttack,
    HostileMeleeBatch, MiningEntry, MiningProgress, ProjectileRecord, SleepState,
};
mod mutation;
pub(crate) use mutation::MutationReadBasis;
pub use mutation::{
    BlockObservation, BlockTxn, BlockWrite, FarmlandWork, FluidWork, MutationOutcome,
    MutationProducer, RescanWork, ResolvedMining, ResolvedPlacement, RuleEffect, SystemRule,
    WorkKind, WorkState,
};
mod simulation;
pub use simulation::{
    ActorAux, ActorRuntime, BowProgress, CompletedCompanionMine, EatingProgress, EnvironmentState,
    MenuDragState, PathState, RuleTunables,
};
mod phases;
pub use phases::{
    AuthorityInteraction, CompanionAction, CompanionActionEnvelope, Expected, Fixture,
    FixtureInput, FixtureState, InteractionKind, Observed, PhaseReport, RuleCall, RulePhase,
    ScheduledInput,
};
mod persistence;
pub use persistence::{
    AckReport, DiskBackend, DiskWriteOutcome, FlushReport, IoFaultPoint, LoadedValue,
    OwnedSnapshot, RecoveredChunk, SaveAuthority, SaveBudget, SaveCompletion, SaveMode, SavePoll,
    SaveRequest, SaveScheduleReport, SaveStats, SaveUrgency, SaveValue, StoreHandle,
    SubmitSaveError,
};
mod agent;
pub use agent::{
    AgentHandle, AgentPlan, AgentPoll, AgentRequest, AgentResponse, BaseIdentity, CancelRequest,
    CancelResponse, CommitRequest, CommitResponse, DeleteRequest, DeleteResponse,
    DialogueEnvironment, DialogueFact, DialogueFailure, DialogueProgress, DialogueRequest,
    DialogueResponse, FrozenLease, LeaseResponse, LeasedIdentity, MemoryProposal, MemoryState,
    PlanBlock, PlanRequest, PlanResponse, PlanStep, ReconcileRequest, ReconcileResponse,
};
mod snapshot;
pub use snapshot::{
    CurrentWorld, PlanningSnapshot, SnapshotBlock, SnapshotChunkRevision, SnapshotCompanion,
    SnapshotIssuer, SnapshotPlayer, SnapshotPort, SnapshotRegistration, SnapshotTaskStatusText,
    SnapshotTerrain,
};
mod lifecycle;
pub use lifecycle::{
    ActorPersistence, ChunkLoadPoll, ChunkLoadPort, ConnectionProgress, FinalReducer,
    GenerationPoll, GenerationPort, LifecyclePort, LoadPoll, LoginPoll, MailboxPort, McpLifecycle,
    MemoryFinalizationReport, MemoryFinalizer, PlayerLoadPort, PublicationPort, SessionPort,
    ShutdownFailure, ShutdownPhase, ShutdownReport, WorkerLifecycle,
};

/// Structural ceiling on concurrently online players. Every fixed-capacity
/// per-tick buffer that holds one slot per online player derives from this
/// value, so raising it resizes those buffers instead of silently truncating.
pub(crate) const MAX_PLAYERS: u8 = 8;
/// Go keeps a single trusted-observer slot (`server.trustedObserver`); overflow is Capacity.
pub(crate) const MAX_TRUSTED_OBSERVERS: usize = 1;
const MAX_QUEUED_COMMANDS: usize = 4096;
const MAX_SESSION_OUTBOX: usize = 512;
const MAX_READY_CHUNK_RESULTS: usize = 64;
const MAX_SNAPSHOT_CHUNKS: usize = 64;
const MAX_SNAPSHOT_BYTES: usize = 1_048_576;
const MAX_FLUID_UPDATES: usize = 512;
const MAX_FLUID_RESCAN_TARGET: usize = 65_536;
const MAX_CONFIGURED_FLUID_UPDATES: usize = 65_536;
const MAX_CONFIGURED_FLUID_RESCAN_TARGET: usize = 1_048_576;
const MAX_FARMLAND: usize = 65_536;
const MAX_EFFECTS: usize = 4096;
const RESCAN_SECTION_CELLS: usize = 4096;
const RESCAN_OVERSHOOT: usize = 4095;
const MAX_STORE_WORKERS: usize = 2;
const MAX_PLAYER_SNAPSHOTS: usize = 16;
const MAX_COMPANION_SNAPSHOTS: usize = 3;
const MAX_HOSTILE_SNAPSHOTS: usize = 3;
const MAX_PASSIVE_SNAPSHOTS: usize = 3;
const MAX_METADATA_SNAPSHOTS: usize = 1;
/// Hard ceiling on chunk snapshots the store owns at once across every
/// in-flight save job.
pub(crate) const MAX_OWNED_CHUNKS: usize = 8;
const MAX_OWNED_ENCODED_BYTES: usize = 4_194_304;
const MAX_SAVE_JOBS: usize = 4;
const DEFAULT_SAVE_CHUNKS: usize = 8;
const DEFAULT_SAVE_BYTES: usize = 4_194_304;
const MAX_DROP_STACKS: usize = 36;
const MAX_PROJECTILES: usize = 128;
/// Night skip requires every online player asleep, so the sleep roster must
/// hold one bed per concurrently online player.
const MAX_SLEEP_BEDS: usize = MAX_PLAYERS as usize;
const _: () = assert!(MAX_SLEEP_BEDS >= MAX_PLAYERS as usize);
const MAX_DROP_LIFETIME: u32 = 120_000;
const MAX_RANDOM_ATTEMPTS: u8 = 64;
const MAX_CROP_GROWTH_PERCENT: u8 = 100;
const MAX_FURNACE_SMELT: u8 = 200;
const MAX_FURNACE_BURN: u16 = 1600;
const TERRAIN_X: u8 = 33;
const TERRAIN_Y: u8 = 17;
const TERRAIN_Z: u8 = 33;
const TERRAIN_READY_COLUMNS: usize = 137;
const TERRAIN_HEIGHTS: usize = 1089;
const TERRAIN_BLOCKS: usize = 18_513;
const PLAN_STEP_LIMIT: usize = 5000;
const BLOCK_Y_MIN: i32 = -64;
const BLOCK_Y_MAX: i32 = 319;

/// Process-local session identity. Values are nonzero, monotonic, and never reused.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SessionKey(NonZeroU64);

impl SessionKey {
    pub(crate) fn from_raw(raw: u64) -> Option<Self> {
        NonZeroU64::new(raw).map(Self)
    }

    pub fn get(self) -> u64 {
        self.0.get()
    }
}

/// Nonzero save-ticket identity allocated by the store mailbox.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SaveTicket(NonZeroU64);

impl SaveTicket {
    pub fn try_from_raw(raw: u64) -> Result<Self, ServerError> {
        NonZeroU64::new(raw)
            .map(Self)
            .ok_or(ServerError::InvalidInput {
                field: "save_ticket",
            })
    }

    pub fn get(self) -> u64 {
        self.0.get()
    }
}

/// Nonzero chunk-request identity.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChunkRequestId(NonZeroU64);

impl ChunkRequestId {
    pub fn try_new(raw: u64) -> Result<Self, ServerError> {
        NonZeroU64::new(raw)
            .map(Self)
            .ok_or(ServerError::InvalidInput {
                field: "chunk_request",
            })
    }

    pub fn get(self) -> u64 {
        self.0.get()
    }
}

/// Nonzero connection identity reserved before login.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ConnectionId(NonZeroU64);

impl ConnectionId {
    pub fn try_from_raw(raw: u64) -> Result<Self, ServerError> {
        NonZeroU64::new(raw)
            .map(Self)
            .ok_or(ServerError::InvalidInput {
                field: "connection_id",
            })
    }

    pub fn get(self) -> u64 {
        self.0.get()
    }
}

/// Login ticket pairing a prepared session with one load.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LoginTicket(NonZeroU64);

impl LoginTicket {
    pub fn try_from_raw(raw: u64) -> Result<Self, ServerError> {
        NonZeroU64::new(raw)
            .map(Self)
            .ok_or(ServerError::InvalidInput {
                field: "login_ticket",
            })
    }

    pub fn get(self) -> u64 {
        self.0.get()
    }
}

macro_rules! uuid_id {
    ($name:ident, $field:literal) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name([u8; 16]);

        impl $name {
            pub fn try_from_bytes(bytes: [u8; 16]) -> Result<Self, ServerError> {
                if bytes == [0; 16] || bytes[6] >> 4 != 4 || bytes[8] & 0xc0 != 0x80 {
                    return Err(ServerError::InvalidInput { field: $field });
                }
                Ok(Self(bytes))
            }

            pub fn bytes(self) -> [u8; 16] {
                self.0
            }
        }
    };
}

uuid_id!(AgentRequestId, "agent_request_id");
uuid_id!(RunId, "run_id");
uuid_id!(SnapshotId, "snapshot_id");
uuid_id!(LeaseId, "lease_id");
uuid_id!(NamespaceId, "namespace_id");
uuid_id!(ClientInstanceId, "client_instance_id");
uuid_id!(OperationId, "operation_id");

/// HTTP contract version written by the agent codec. It is not a stored field.
pub const AGENT_CONTRACT_VERSION: &str = "v1";
/// Lease TTL written by the agent codec. It is not a stored field.
pub const LEASE_EXPIRES_IN_MS: u64 = 15_000;

/// Zero work is legal. Legacy ceilings are 4096 / 512 / 65536 / 65536 / 65536.
///
/// Constructors are crate-visible (`pub(crate)`). Outside this crate they
/// appear only with the `test-support` feature (server integration
/// tests only; no other workspace `Cargo.toml` may enable it). Production
/// assembly goes through [`crate::runtime::tick_loop::TickStartup`] or the
/// serve / final-reducer host. Out-of-crate harnesses use
/// [`crate::state::AuthorityState::advance_tick_full`] instead. Visibility is
/// pinned by `runtime::config` source guards (doctest `compile_fail` cannot
/// prove this while the self `dev-dependency` unifies `test-support`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TickBudget {
    commands: usize,
    fluid_updates_per_dimension: usize,
    fluid_rescan_target_per_dimension: usize,
    farmland_checks: usize,
    farmland_block_reads: usize,
}

impl TickBudget {
    /// Checked budget. Crate-private; `test-support` / unit tests see `pub`.
    #[cfg(feature = "test-support")]
    pub fn try_new(
        commands: usize,
        fluid_updates_per_dimension: usize,
        fluid_rescan_target_per_dimension: usize,
        farmland_checks: usize,
        farmland_block_reads: usize,
    ) -> Result<Self, ServerError> {
        Self::try_new_inner(
            commands,
            fluid_updates_per_dimension,
            fluid_rescan_target_per_dimension,
            farmland_checks,
            farmland_block_reads,
        )
    }

    #[cfg(not(feature = "test-support"))]
    pub(crate) fn try_new(
        commands: usize,
        fluid_updates_per_dimension: usize,
        fluid_rescan_target_per_dimension: usize,
        farmland_checks: usize,
        farmland_block_reads: usize,
    ) -> Result<Self, ServerError> {
        Self::try_new_inner(
            commands,
            fluid_updates_per_dimension,
            fluid_rescan_target_per_dimension,
            farmland_checks,
            farmland_block_reads,
        )
    }

    pub(crate) fn try_new_configured(
        commands: usize,
        fluid_updates_per_dimension: usize,
        fluid_rescan_target_per_dimension: usize,
        farmland_checks: usize,
        farmland_block_reads: usize,
    ) -> Result<Self, ServerError> {
        Self::try_new_with_fluid_ceilings(
            commands,
            fluid_updates_per_dimension,
            fluid_rescan_target_per_dimension,
            farmland_checks,
            farmland_block_reads,
            MAX_CONFIGURED_FLUID_UPDATES,
            MAX_CONFIGURED_FLUID_RESCAN_TARGET,
        )
    }

    fn try_new_with_fluid_ceilings(
        commands: usize,
        fluid_updates_per_dimension: usize,
        fluid_rescan_target_per_dimension: usize,
        farmland_checks: usize,
        farmland_block_reads: usize,
        max_fluid_updates: usize,
        max_fluid_rescan_target: usize,
    ) -> Result<Self, ServerError> {
        check_ceiling(Resource::Commands, commands, MAX_QUEUED_COMMANDS)?;
        check_ceiling(
            Resource::Commands,
            fluid_updates_per_dimension,
            max_fluid_updates,
        )?;
        check_ceiling(
            Resource::Commands,
            fluid_rescan_target_per_dimension,
            max_fluid_rescan_target,
        )?;
        check_ceiling(Resource::Commands, farmland_checks, MAX_FARMLAND)?;
        check_ceiling(Resource::Commands, farmland_block_reads, MAX_FARMLAND)?;
        Ok(Self {
            commands,
            fluid_updates_per_dimension,
            fluid_rescan_target_per_dimension,
            farmland_checks,
            farmland_block_reads,
        })
    }

    fn try_new_inner(
        commands: usize,
        fluid_updates_per_dimension: usize,
        fluid_rescan_target_per_dimension: usize,
        farmland_checks: usize,
        farmland_block_reads: usize,
    ) -> Result<Self, ServerError> {
        Self::try_new_with_fluid_ceilings(
            commands,
            fluid_updates_per_dimension,
            fluid_rescan_target_per_dimension,
            farmland_checks,
            farmland_block_reads,
            MAX_FLUID_UPDATES,
            MAX_FLUID_RESCAN_TARGET,
        )
    }

    pub(crate) fn validate(self) -> Result<(), ServerError> {
        Self::try_new_configured(
            self.commands,
            self.fluid_updates_per_dimension,
            self.fluid_rescan_target_per_dimension,
            self.farmland_checks,
            self.farmland_block_reads,
        )?;
        Ok(())
    }

    /// Full ceilings. Crate-private; `test-support` / unit tests see `pub`.
    #[cfg(feature = "test-support")]
    pub fn full() -> Self {
        Self::full_inner()
    }

    #[cfg(not(feature = "test-support"))]
    pub(crate) fn full() -> Self {
        Self::full_inner()
    }

    fn full_inner() -> Self {
        Self {
            commands: MAX_QUEUED_COMMANDS,
            fluid_updates_per_dimension: MAX_FLUID_UPDATES,
            fluid_rescan_target_per_dimension: MAX_FLUID_RESCAN_TARGET,
            farmland_checks: MAX_FARMLAND,
            farmland_block_reads: MAX_FARMLAND,
        }
    }

    pub fn commands(self) -> usize {
        self.commands
    }
    pub fn fluid_updates_per_dimension(self) -> usize {
        self.fluid_updates_per_dimension
    }
    /// Shared target for the complete mixed-dimension rescan pass. The
    /// existing getter spelling remains compatible with accepted callers.
    pub fn fluid_rescan_target_per_dimension(self) -> usize {
        self.fluid_rescan_target_per_dimension
    }
    pub fn farmland_checks(self) -> usize {
        self.farmland_checks
    }
    pub fn farmland_block_reads(self) -> usize {
        self.farmland_block_reads
    }
}

fn checked_text(
    text: &str,
    min: usize,
    max: usize,
    reject_controls: bool,
) -> Result<(), ServerError> {
    if text.len() < min || text.len() > max {
        return Err(ServerError::InvalidInput { field: "text" });
    }
    if reject_controls && text.chars().any(|ch| ch.is_control()) {
        return Err(ServerError::InvalidInput { field: "text" });
    }
    Ok(())
}

pub const MAX_PROJECTILE_RECORDS: usize = MAX_PROJECTILES;
pub const RESCAN_SECTION: usize = RESCAN_SECTION_CELLS;
pub const RESCAN_MAX_OVERSHOOT: usize = RESCAN_OVERSHOOT;
pub const EFFECT_BUDGET: usize = MAX_EFFECTS;
