//! Opaque single-threaded authority.
//!
//! Sibling modules do not read these fields. They call the ports below.
//! Staging a compound effect rehearses ordered inventory, container, drop and
//! projectile edits on private scratch state, and applies the whole effect
//! only after every component validates. A later rejection restores
//! the overlay. Publication encodes control packets and routed events through
//! the existing protocol conversion before it appends any frame.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use domain::{
    BlockChange, BlockPos, ChatBody, ChunkPos, CommandEnvelope, CommandEnvelopeParts, CommandText,
    CompanionId, CompanionName, CompanionSpeaker, ContainerRef, Dimension, DisplayName,
    EventRecipient, FiniteVec3, HostileId, LookAngles, MotionState, PassiveId, PlayerId,
    RejectReason, RoutedEvent, TaskFailure, TaskState, Weather, WorldState,
};
use engine::native::contracts::raycast::{Ray, RayCursor, RaycastOp};
use engine::native::raycast::NativeRaycast;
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
use super::interaction::{look_direction, normalized_direction};
use super::login_seed::{SeededPlayer, seed_player};
use super::publication::{EnqueueOutcome, PreparedFrame, PreparedPublicationPort};
use super::publication_project::{PublicationCategory, TickOutcome, trusted_observer_receives};
use super::session_view::SessionView;
use super::source_acquisition::{SourceGoals, SourceInputs, effective_radius};
use super::source_companion_restore::SourceCompanionBook;
use super::source_player_restore::SourcePlayerBook;
use super::world::ReadyChunk;
use crate::rules::farmland::FarmlandSchedule;
use crate::rules::fluids::FluidSchedule;
use crate::rules::passives::PassiveSnowBook;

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
mod read;
pub(crate) use read::{DropRehearsal, ObservationTrace};
mod budget;
use budget::checked_effect_parts;
mod acquisition;
mod apply;
mod commit;
mod effects;
mod ingress;
mod preload;
mod projection;
mod recovery;
mod setup;
mod survival;
mod validation;
use apply::apply_projectile;
pub use apply::{resolve_companion_mine, resolve_companion_place, resolve_mine, resolve_place};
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
/// Freshly missing keys one Acquire row may stage for the source generation
/// lane; the bounded lane matches the fresh-missing goal book ceiling.
const SOURCE_GENERATION_KEYS_MAX: usize = 8;
/// Fixed retained-producer ownership slots: one per resident under the global
/// passive cap, mirroring the retained book's tracker bound.
const PASSIVE_SNOW_OWNED_SLOTS: usize = 32;

/// One Active session's published identity, the projection-side speaker
/// facts the chat and remote families read.
pub(crate) struct Speaker {
    pub(crate) session: SessionKey,
    pub(crate) player_id: PlayerId,
    pub(crate) display_name: DisplayName,
}

static SETTLED_PRE_STEP: BTreeMap<ActorKey, MotionState> = BTreeMap::new();

#[cfg(test)]
thread_local! {
    // Private work observations count current-key lookups without changing decisions.
    static CURRENT_PUBLICATION_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CURRENT_DUPLICATE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    // One tick's bounded acquisition observation; no production hook is exposed.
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
    /// A successful stored load, separate from the canonical body for Missing.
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

/// Private world, sessions, queues, tick, and publication owner.
pub struct AuthorityState {
    limits: ServerLimits,
    phase: ServerPhase,
    next_session: u64,
    ids_exhausted: bool,
    next_tick: u64,
    /// First hard execution failure permanently fences new reduction and save capture.
    tick_failure: Option<ServerError>,
    /// True exactly while a tick context borrows the residents: set by
    /// `TickContext::for_tick` and cleared by the context's `Drop`, so it also
    /// clears on unwind. Online membership (install, activate, retire) only
    /// changes between ticks and refuses while this is set.
    tick_running: bool,
    world_seed: i64,
    sessions: BTreeMap<SessionKey, SessionRecord>,
    /// Prepared and Active membership is bounded independently of retained history.
    current_sessions: BTreeSet<SessionKey>,
    occupied: usize,
    commands: Vec<CommandEnvelope>,
    companion: CompanionState,
    interactions: Vec<AuthorityInteraction>,
    chunk_results: Vec<ChunkResult>,
    acquisition: AcquisitionState,
    /// Opt-in bounded latest actor values and immutable persistence flights.
    actor_saves: Option<ActorSaveLedger>,
    actor_saves_next: bool,
    /// Source cache leases share the actor ledger current and immutable flight owners.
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
    /// Committed container viewer leases by session. The serial reducer owns
    /// the overlay-commit leg that writes this store; providers only stage
    /// viewer overlays on the tick context.
    views: BTreeMap<SessionKey, ViewLease>,
    /// Carried fluid update and rescan schedule. The serial reducer takes
    /// this value for its world row and returns it after, so future-due
    /// requeues and unstarted sections resume next tick with their original
    /// dues and cursors.
    fluid_schedule: FluidSchedule,
    /// Carried farmland candidate and rescan schedule, owned the same way.
    farmland_schedule: FarmlandSchedule,
    /// Resident tick state the reducer seeds and commits each tick.
    residents: ResidentTickState,
    source_player_radius: Option<u8>,
    source_players: SourcePlayerBook,
    /// Retained source companion restore scans, owned exclusively like the
    /// source player book and never cloned.
    source_companions: SourceCompanionBook,
    /// Retained passive Snow book: fixed tracker slots plus the pending
    /// candidate batch. The reducer moves it across the tick exactly like the
    /// source book, so retained travel survives tick boundaries.
    passive_snow: PassiveSnowBook,
    /// Per-session publication view state for the tick-end projection.
    /// Entries appear lazily during projection and leave at retirement.
    session_views: BTreeMap<SessionKey, SessionView>,
    /// Plain trusted-observer enable flag (config wiring is gap 3).
    trusted_observer_enabled: bool,
    /// Attached trusted observers; capped at `MAX_TRUSTED_OBSERVERS`.
    trusted_observers: BTreeMap<SessionKey, trusted_observer::TrustedObserverRecord>,
    trusted_observer_generation: u64,
}

impl AuthorityState {
    /// One tick at full ceilings. Out-of-crate harnesses use this instead of
    /// constructing [`TickBudget`] (constructors are crate-private).
    pub fn advance_tick_full(&mut self) -> Result<TickPublication, ServerError> {
        self.advance_tick(TickBudget::full())
    }

    /// One tick with a checked command ceiling and zero fluid/farmland work.
    pub fn advance_tick_commands(
        &mut self,
        commands: usize,
    ) -> Result<TickPublication, ServerError> {
        self.advance_tick(TickBudget::try_new(commands, 0, 0, 0, 0)?)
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
    actors: &'a [ActorRecord],
    runtimes: &'a BTreeMap<ActorKey, ActorRuntime>,
    mining: &'a BTreeMap<ActorKey, MiningProgress>,
    pre_step: &'a BTreeMap<ActorKey, MotionState>,
    environment: Option<&'a EnvironmentState>,
    containers: &'a BTreeMap<ContainerRef, ContainerRecord>,
    container_chunks: &'a BTreeMap<ChunkKey, ContainerState>,
    viewers: &'a BTreeMap<SessionKey, ViewLease>,
    drops: &'a BTreeMap<ChunkKey, DropState>,
    projectiles: &'a [ProjectileRecord],
    damage_intents: &'a [DamageIntent],
    metadata: &'a storage::Metadata,
    observation_trace: Option<&'a RefCell<ObservationTrace>>,
}

/// Isolated staging context. Only the step module and the test harness construct it.
pub struct TickContext<'a> {
    authority: &'a mut AuthorityState,
    /// Some records an exclusive resident loan and its original sleep presence.
    resident_loan: Option<bool>,
    sleep_record_touched: bool,
    dirty_chunks: BTreeSet<ChunkKey>,
    inventories: BTreeMap<ActorKey, InventoryRecord>,
    blocks: ChunkBlockObservations,
    /// Successful block mutations only, keyed in source chunk/index order.
    changed: BTreeMap<(ChunkKey, u32), BlockObservation>,
    ready: BTreeMap<ChunkKey, ReadyChunk>,
    containers: BTreeMap<ContainerRef, ContainerRecord>,
    container_chunks: BTreeMap<ChunkKey, ContainerState>,
    /// Staged viewer leases by session. The container provider is the single
    /// writer through the viewer staging arm; the serial reducer commits the
    /// net overlay into the authority store at overlay commit.
    viewers: BTreeMap<SessionKey, ViewLease>,
    drops: BTreeMap<ChunkKey, DropState>,
    world: Option<WorldState>,
    commands: Vec<CommandEnvelope>,
    companions: Vec<CompanionActionEnvelope>,
    interactions: Vec<AuthorityInteraction>,
    actors: Vec<ActorRecord>,
    player_slots: BTreeMap<SessionKey, usize>,
    runtimes: BTreeMap<ActorKey, ActorRuntime>,
    mining: BTreeMap<ActorKey, MiningProgress>,
    environment: Option<EnvironmentState>,
    /// Reducer-carried sleep record: the bed anchors plus the staged display
    /// offset. The sleep provider is the single writer through the `Sleep`
    /// staging arm; the serial reducer threads the record across the entry
    /// and settlement calls and persists the settled copy here.
    sleep_record: SleepState,
    /// Reducer-owned sleeping sessions in ascending order. Settlement shrinks
    /// the set on wakes and the transition; a successful bed entry grows it.
    sleeping: BTreeSet<SessionKey>,
    budget: TickBudget,
    spent_commands: usize,
    spent_fluid: [usize; 2],
    spent_rescan: [usize; 2],
    spent_farmland_checks: usize,
    spent_farmland_reads: usize,
    spent_effects: usize,
    spent_snapshot_chunks: usize,
    spent_snapshot_bytes: usize,
    events: Vec<RoutedEvent>,
    /// The serial reducer initializes the actual prefix once. Raw phase
    /// harnesses intentionally have no production refusal publication owner.
    command_rejections: Option<CommandRejections>,
    projectiles: Vec<ProjectileRecord>,
    damage_intents: Vec<DamageIntent>,
    deferred: DeferredCommands,
    /// Provider resync requests recorded during dispatch, drained by the
    /// tick-outcome capture before the carried commit.
    resync_lane: Vec<(SessionKey, Dimension, domain::ChunkPos)>,
    /// Subscription facts captured after motion, before late death can change the pose.
    source_publication_inputs: Option<SourceInputs>,
    /// Tick-local quiet passive removals: identities the passive movement
    /// rule terminated below the world floor (or with a non-finite pose)
    /// this tick. Death settlement never marks this lane; the outcome capture
    /// drains it so the publication projection can report a quiet fall-out
    /// removal as vanished and a death settlement as died.
    quiet_passive_removals: BTreeSet<PassiveId>,
    /// Tick-local retained-producer ownership: passive identities the retained
    /// Snow book registered this tick, from their first movement tick, one
    /// fixed slot per resident. The legacy single-tick collector excludes
    /// exactly these from its tracker lookup so no stride is double-counted;
    /// the book-less public batch path leaves the lane empty.
    passive_snow_owned: [Option<PassiveId>; PASSIVE_SNOW_OWNED_SLOTS],
    charges: Vec<(ActorKey, ActionKind)>,
    suppressed_mining: BTreeSet<ActorKey>,
    /// Pre-motion actor poses captured at construction. Only source recovery
    /// may rebase an existing pose after its positional lift, before motion.
    /// Jump takeoffs and swimming displacement consume this step-start owner
    /// instead of re-deriving physics. Compounds never touch it; no rollback entry.
    pre_step: BTreeMap<ActorKey, MotionState>,
    /// Tick-local owner-only inventory publication intent: sessions whose
    /// accepted inventory, crafting or container commands marked their owner
    /// state dirty this tick. The inventory, crafting command and container
    /// providers are the three validated writers; the tick-outcome capture
    /// drains the set so the publication projection can emit one final owner
    /// inventory state even when the settled record equals the last published
    /// snapshot (the select round trip, the accepted equal armor swap).
    inventory_publication_dirty: BTreeSet<SessionKey>,
    /// Tick-local owner-only crafting identity publication intent: sessions
    /// whose accepted crafting commands marked their private grid dirty this
    /// tick. The crafting command provider is the single writer, through the
    /// combined recorder that also marks the inventory lane; the tick-outcome
    /// capture drains the set so the publication projection can emit one
    /// final crafting state even when the settled grid equals the last
    /// published snapshot (the pack and grid round trips).
    crafting_publication_dirty: BTreeSet<SessionKey>,
    /// Tick-local completion override for the automatic source caller: the
    /// current whole-want union the Acquire row applies record by record.
    /// Manual ticks keep it empty and their settle behavior unchanged.
    source_completion_wants: Option<BTreeSet<ChunkKey>>,
    /// Tick-local freshly missing keys the Acquire row produced for wanted
    /// loads that returned no body; the source goals drain them as
    /// generation candidates after this tick's conditional load batch.
    source_generation_keys: Vec<ChunkKey>,
}

/// Exhaustion charge receipt one action provider notes for the survival
/// provider or late source-player consumer to settle.
///
/// Mining and till receipts fire exactly on their successful completion forks
/// (refused or interrupted work notes nothing); melee receipts fire exactly on
/// a successful hit in direct fixtures. Source players settle late receipts after
/// Interaction and Mining; public direct fixtures retain next post-physics
/// settlement. The existing direct melee debit remains separate.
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

    /// Out-of-crate harness entry that does not need `TickBudget` constructors.
    pub fn harness_full(authority: &'a mut AuthorityState) -> Self {
        Self::harness(authority, TickBudget::full())
    }

    /// Between-tick staging context seeded from the committed residents,
    /// mirroring the production tick's seeding so fixtures staged between two
    /// ticks preserve every resident lane. The caller commits through
    /// `resident_snapshot` plus `commit_residents`, exactly like the harness
    /// staging path; dropping the context restores the untouched residents.
    pub fn restage(authority: &'a mut AuthorityState, budget: TickBudget) -> Self {
        Self::for_tick(authority, budget)
    }

    /// Out-of-crate harness entry that does not need `TickBudget` constructors.
    pub fn restage_full(authority: &'a mut AuthorityState) -> Self {
        Self::restage(authority, TickBudget::full())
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
