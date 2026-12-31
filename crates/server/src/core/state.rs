use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use domain::{
    BlockChange, BlockPos, ChatBody, ChunkPos, CommandEnvelope, CommandEnvelopeParts, CommandText,
    CompanionId, CompanionName, CompanionSpeaker, ContainerRef, Dimension, DisplayName,
    EventRecipient, FiniteVec3, HostileId, LookAngles, MotionState, PassiveId, PlayerId,
    RejectReason, RoutedEvent, TaskFailure, TaskState, Weather, WorldState,
};
use protocol::{
    AdmittedLogin, Direction, PlayIntent, ProtocolCodec, ProtocolError, ServerPacket, State,
};
use storage::{
    COMPANION_TASK_COMPLETED, COMPANION_TASK_FAIL_INVALID_PLAN, COMPANION_TASK_FAIL_INVENTORY_FULL,
    COMPANION_TASK_FAIL_NONE, COMPANION_TASK_FAIL_PATH_UNREACHABLE,
    COMPANION_TASK_FAIL_PLANNER_UNAVAILABLE, COMPANION_TASK_FAIL_WORLD_CHANGED,
    COMPANION_TASK_FAILED, COMPANION_TASK_RUNNING, COMPANION_TASK_STOPPED,
    COMPANION_TASK_TIMED_OUT, Chunk, CompanionBody, Metadata, PlanStep as StoredPlanStep,
    PlayerId as StoredPlayerId, PlayerLocation, PlayerSave, StoredCompanionTask,
};

use super::acquisition::{
    AcquiredChunkEvent, AcquisitionState, ChunkGenerationReservation, ChunkLoadReservation,
    LiveChunkFacts, LiveChunkPhase, RejectedAcquiredChunk,
};
use super::actor_save::ActorSaveLedger;
use super::block_observations::ChunkBlockObservations;
use super::command_outcome::{CommandRejections, RejectionStage};
use super::container_store::ContainerState;
use super::contracts::*;
use super::deferred_commands::DeferredCommands;
use super::drop_store::{self, DropState};
use super::interaction::look_direction;
use super::light::ServerLightField;
use super::login_seed::{SeededPlayer, seed_player};
use super::publication::{EnqueueOutcome, PreparedFrame, PreparedPublicationPort};
use super::publication_project::{PublicationCategory, TickOutcome, trusted_observer_receives};
use super::session_view::SessionView;
use super::source_acquisition::{SourceGoals, SourceInputs, effective_radius};
use super::source_companion_restore::SourceCompanionBook;
use super::source_player_restore::SourcePlayerBook;
use super::world::ReadyChunk;
use crate::rules::falling_blocks::GravitySchedule;
use crate::rules::fire::FireSchedule;
use crate::rules::fluids::FluidSchedule;
use crate::rules::passives::PassiveSnowBook;
use crate::rules::supports::SupportQueue;

mod residents;
pub use residents::ResidentTickState;
mod access;
mod advance;
mod chunks;
mod closing;
mod commands;
mod initialization;
mod persistence;
mod ports;
mod restoration;
pub(crate) use ports::encode_packet;
mod collision_read;
mod fluid_read;
mod light_read;
mod path_read;
pub(crate) use collision_read::AuthorityCollisionReader;
pub(crate) use fluid_read::{AuthorityFluidReader, AuthorityFluidRescanReader};
mod ray_read;
pub use ray_read::AuthorityRayReader;
pub(crate) use ray_read::RayCell;
mod read;
pub(crate) use read::{DropRehearsal, ObservationTrace};
mod budget;
use budget::checked_effect_parts;
mod acquisition;
mod apply;
mod commit;
mod effects;
mod entities;
mod ingress;
mod preload;
mod projection;
mod recovery;
mod setup;
mod survival;
mod validation;
use entities::{apply_falling_block, apply_primed_tnt, apply_projectile};
mod helpers;
use helpers::{
    block_key, charge_ceiling, dimension_index, pending_drop_state, season_offset_from_seed,
};

mod actor_saves;
#[path = "state/companion/persistence.rs"]
mod companion_persistence;
#[path = "companion_planning.rs"]
pub(crate) mod companion_planning;
mod mob_persistence;
mod player_persistence;
#[path = "state/publication.rs"]
mod publication_state;
#[path = "state/rollback.rs"]
mod rollback;
#[path = "state/shutdown.rs"]
mod shutdown_state;
#[cfg(any(test, feature = "test-support"))]
pub use shutdown_state::ShutdownIo;
#[path = "state/player_values.rs"]
mod player_values;
#[cfg(test)]
use player_values::canonical_player;
#[path = "state/transaction.rs"]
mod transaction;
use rollback::CompoundUndo;
pub use transaction::MutationTxn;
#[path = "state/companion.rs"]
mod companion_state;
use companion_state::CompanionState;
#[path = "state/session.rs"]
mod session;
mod shutdown_flush;
mod source_snapshot;
mod source_tick;
mod trusted_observer;
pub(crate) use source_tick::SourceTickContinuation;

const COMPANION_INBOX: usize = 4;
const SOURCE_GENERATION_KEYS_MAX: usize = 8;
const PASSIVE_SNOW_OWNED_SLOTS: usize = 32;

pub(crate) struct Speaker {
    pub(crate) session: SessionKey,
    pub(crate) player_id: PlayerId,
    pub(crate) display_name: DisplayName,
}

static SETTLED_PRE_STEP: BTreeMap<ActorKey, MotionState> = BTreeMap::new();

#[cfg(test)]
thread_local! {
    static CURRENT_PUBLICATION_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CURRENT_DUPLICATE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ACQUIRE_AVAILABILITY: std::cell::Cell<Option<(ChunkKey,bool,bool)>> = const { std::cell::Cell::new(None) };
}

struct SessionRecord {
    player_id: PlayerId,
    display_name: String,
    view_distance: u8,
    phase: SessionPhase,
    last_applied_sequence: u64,
    last_input_sequence: u64,
    next_arrival: u64,
    body: Option<PlayerSave>,
    loaded_current: bool,
    outbox: VecDeque<PreparedFrame>,
    outbox_closed: bool,
}

/// Accepted residency transfers and the first refusal, retaining prefix progress.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChunkRetirementReport {
    pub retired: usize,
    pub first_error: Option<ServerError>,
}

pub struct AuthorityState {
    limits: ServerLimits,
    phase: ServerPhase,
    next_session: u64,
    ids_exhausted: bool,
    next_tick: u64,
    tick_failure: Option<ServerError>,
    tick_running: bool,
    world_seed: i64,
    sessions: BTreeMap<SessionKey, SessionRecord>,
    current_sessions: BTreeSet<SessionKey>,
    operators: BTreeSet<PlayerId>,
    auto_op_assigned: bool,
    occupied: usize,
    commands: Vec<CommandEnvelope>,
    companion: CompanionState,
    interactions: Vec<AuthorityInteraction>,
    chunk_results: Vec<ChunkResult>,
    acquisition: AcquisitionState,
    actor_saves: Option<ActorSaveLedger>,
    actor_saves_next: bool,
    player_persistence: Option<player_persistence::PlayerPersistence>,
    mob_persistence: bool,
    companion_persistence: Option<companion_persistence::CompanionPersistence>,
    cancelled_chunks: BTreeSet<ChunkRequestId>,
    chunk_cancel_discards: usize,
    chunk_duplicate_discards: usize,
    chunk_consumed_cancels: BTreeSet<ChunkRequestId>,
    metadata: Metadata,
    metadata_sequence: u64,
    dirty: Vec<OwnedSnapshot>,
    in_flight: Vec<OwnedSnapshot>,
    shutdown: ShutdownReport,
    final_consumed: bool,
    views: BTreeMap<SessionKey, ViewLease>,
    fluid_schedule: FluidSchedule,
    gravity_schedule: GravitySchedule,
    fire_schedule: FireSchedule,
    residents: ResidentTickState,
    source_player_radius: Option<u8>,
    source_players: SourcePlayerBook,
    source_companions: SourceCompanionBook,
    passive_snow: PassiveSnowBook,
    session_views: BTreeMap<SessionKey, SessionView>,
    pending_cooldown_clears: Vec<(SessionKey, domain::CooldownGroup)>,
    trusted_observer_enabled: bool,
    trusted_observers: BTreeMap<SessionKey, trusted_observer::TrustedObserverRecord>,
    path_scratch: Option<engine::native::contracts::pathfind::PathScratch>,
    light_scratch: engine::native::contracts::light::LightFieldScratch,
}

impl AuthorityState {
    pub fn advance_tick_full(&mut self) -> Result<TickPublication, ServerError> {
        self.advance_tick(TickBudget::full())
    }

    /// One tick with a checked command ceiling and zero fluid/farmland work.
    pub fn advance_tick_commands(
        &mut self,
        commands: usize,
    ) -> Result<TickPublication, ServerError> {
        self.advance_tick(TickBudget::try_new(commands, 0, 0)?)
    }
}

/// Borrowed read surface. `None` means the value is unavailable, not air.
#[derive(Clone, Copy)]
pub struct AuthorityReadView<'a> {
    acquisition: Option<&'a AcquisitionState>,
    tick: u64,
    world: Option<WorldState>,
    commands: &'a [CommandEnvelope],
    companions: &'a [CompanionActionEnvelope],
    interactions: &'a [AuthorityInteraction],
    inventories: &'a BTreeMap<ActorKey, InventoryRecord>,
    blocks: &'a ChunkBlockObservations,
    ready: &'a BTreeMap<ChunkKey, ReadyChunk>,
    light: &'a ServerLightField,
    actors: &'a [ActorRecord],
    runtimes: &'a BTreeMap<ActorKey, ActorRuntime>,
    mining: &'a BTreeMap<ActorKey, MiningProgress>,
    mining_modes: &'a BTreeMap<SessionKey, domain::mining::MiningMode>,
    pre_step: &'a BTreeMap<ActorKey, MotionState>,
    environment: Option<&'a EnvironmentState>,
    containers: &'a BTreeMap<ContainerRef, ContainerRecord>,
    container_chunks: &'a BTreeMap<ChunkKey, ContainerState>,
    viewers: &'a BTreeMap<SessionKey, ViewLease>,
    drops: &'a BTreeMap<ChunkKey, DropState>,
    projectiles: &'a [ProjectileRecord],
    falling_blocks: &'a [FallingBlockRecord],
    primed_tnts: &'a [PrimedTntRecord],
    damage_intents: &'a [DamageIntent],
    metadata: &'a storage::Metadata,
    observation_trace: Option<&'a RefCell<ObservationTrace>>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct TickUsage {
    commands: usize,
    fluid: [usize; 2],
    rescan: [usize; 2],
    effects: usize,
    snapshot_chunks: usize,
    snapshot_bytes: usize,
}

/// Isolated staging context. Only the step module and the test harness construct it.
pub struct TickContext<'a> {
    authority: &'a mut AuthorityState,
    resident_loan: Option<bool>,
    sleep_record_touched: bool,
    dirty_chunks: BTreeSet<ChunkKey>,
    inventories: BTreeMap<ActorKey, InventoryRecord>,
    blocks: ChunkBlockObservations,
    changed: BTreeMap<(ChunkKey, u32), BlockObservation>,
    support_queue: SupportQueue,
    composter_ready: BTreeMap<(Dimension, BlockPos), u64>,
    ready: BTreeMap<ChunkKey, ReadyChunk>,
    light: ServerLightField,
    pending_light_edits: Vec<(Dimension, [i32; 3])>,
    containers: BTreeMap<ContainerRef, ContainerRecord>,
    container_chunks: BTreeMap<ChunkKey, ContainerState>,
    viewers: BTreeMap<SessionKey, ViewLease>,
    drops: BTreeMap<ChunkKey, DropState>,
    world: Option<WorldState>,
    companions: Vec<CompanionActionEnvelope>,
    interactions: Vec<AuthorityInteraction>,
    actors: Vec<ActorRecord>,
    player_slots: BTreeMap<SessionKey, usize>,
    runtimes: BTreeMap<ActorKey, ActorRuntime>,
    mining: BTreeMap<ActorKey, MiningProgress>,
    environment: Option<EnvironmentState>,
    sleep_record: SleepState,
    sleeping: BTreeSet<SessionKey>,
    mining_modes: BTreeMap<SessionKey, domain::mining::MiningMode>,
    budget: TickBudget,
    spent: TickUsage,
    outcome: TickOutcome,
    events: Vec<RoutedEvent>,
    command_rejections: Option<CommandRejections>,
    projectiles: Vec<ProjectileRecord>,
    falling_blocks: Vec<FallingBlockRecord>,
    primed_tnts: Vec<PrimedTntRecord>,
    damage_intents: Vec<DamageIntent>,
    deferred: DeferredCommands,
    passive_snow_owned: [Option<PassiveId>; PASSIVE_SNOW_OWNED_SLOTS],
    charges: Vec<(ActorKey, ActionKind)>,
    landings: BTreeMap<ActorKey, f32>,
    damaged_players: BTreeSet<SessionKey>,
    suppressed_mining: BTreeSet<ActorKey>,
    pre_step: BTreeMap<ActorKey, MotionState>,
    source_completion_wants: Option<BTreeSet<ChunkKey>>,
    source_generation_keys: Vec<ChunkKey>,
}

/// Exhaustion charge receipt noted by an action provider for survival or late source-player settlement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActionKind {
    Mining,
    Till,
    Melee,
}

impl<'a> TickContext<'a> {
    pub fn harness(authority: &'a mut AuthorityState, budget: TickBudget) -> Self {
        Self::from_parts(authority, budget)
    }

    pub fn harness_full(authority: &'a mut AuthorityState) -> Self {
        Self::harness(authority, TickBudget::full())
    }

    pub fn restage(authority: &'a mut AuthorityState, budget: TickBudget) -> Self {
        Self::for_tick(authority, budget)
    }

    pub fn restage_full(authority: &'a mut AuthorityState) -> Self {
        Self::restage(authority, TickBudget::full())
    }

    pub(crate) fn push_interaction(&mut self, value: AuthorityInteraction) {
        self.interactions.push(value);
    }
}

#[cfg(test)]
#[path = "state/tests/command_requeue_tests.rs"]
mod command_requeue_tests;
#[cfg(test)]
#[path = "state/tests/companion_chat_boundary_tests.rs"]
mod companion_chat_boundary_tests;
#[cfg(test)]
#[path = "state/companion/interaction_tests.rs"]
mod companion_interaction_tests;
#[cfg(test)]
#[path = "state/tests/compound_inventory_tests.rs"]
mod compound_inventory_tests;
#[cfg(test)]
#[path = "state/tests/drop_rehearsal_tests.rs"]
mod drop_rehearsal_tests;
#[cfg(test)]
#[path = "state/tests/failed_tick_tests.rs"]
mod failed_tick_tests;
#[cfg(test)]
#[path = "state/tests/held_mining_owner_contract_tests.rs"]
mod held_mining_owner_contract_tests;
#[cfg(test)]
#[path = "state/tests/live_acquisition_tests.rs"]
mod live_acquisition_tests;
#[cfg(test)]
#[path = "state/tests/live_collision_read_tests.rs"]
mod live_collision_read_tests;
#[cfg(test)]
#[path = "state/tests/metadata_capture_tests.rs"]
mod metadata_capture_tests;
#[cfg(test)]
#[path = "state/tests/observation_trace_tests.rs"]
mod observation_trace_tests;
#[cfg(test)]
#[path = "state/tests/owned_resident_tests.rs"]
mod owned_resident_tests;
#[cfg(test)]
#[path = "state/tests/owner_record_admission_tests.rs"]
mod owner_record_admission_tests;
#[cfg(test)]
#[path = "state/tests/player_publication_tests.rs"]
mod player_publication_tests;
#[cfg(test)]
#[path = "state/tests/prepared_current_index_tests.rs"]
mod prepared_current_index_tests;
#[cfg(test)]
#[path = "state/tests/ready_commit_tests.rs"]
mod ready_commit_tests;
#[cfg(test)]
#[path = "state/tests/settled_read_tests.rs"]
mod settled_read_tests;
#[cfg(test)]
#[path = "state/tests/source_player_restore_tests.rs"]
mod source_player_restore_tests;
#[cfg(test)]
#[path = "state/tests/support_changed_rollback_tests.rs"]
mod support_changed_rollback_tests;
