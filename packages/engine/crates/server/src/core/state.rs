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

#[path = "state_actor_saves.rs"]
mod actor_saves;
#[path = "state_companion_persistence.rs"]
mod companion_persistence;
#[path = "companion_planning.rs"]
pub(crate) mod companion_planning;
#[path = "state_mob_persistence.rs"]
mod mob_persistence;
#[path = "state_player_persistence.rs"]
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
#[path = "state_shutdown_flush.rs"]
mod shutdown_flush;
#[path = "state_source_snapshot.rs"]
mod source_snapshot;
#[path = "state_source_tick.rs"]
mod source_tick;
#[path = "state_trusted_observer.rs"]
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

/// Resident tick state carried across production ticks.
///
/// The serial reducer exclusively moves these maps into its tick context and
/// returns them after finalizing accepted dirty keys. Explicit replay and save
/// observations may clone residents off the tick; production never clones the
/// complete resident set.
#[derive(Clone, Default)]
pub struct ResidentTickState {
    pub actors: Vec<ActorRecord>,
    /// Ordinals for at most eight live recipients, never historical actors.
    player_slots: BTreeMap<SessionKey, usize>,
    pub runtimes: BTreeMap<ActorKey, ActorRuntime>,
    pub inventories: BTreeMap<ActorKey, InventoryRecord>,
    pub mining: BTreeMap<ActorKey, MiningProgress>,
    pub projectiles: Vec<ProjectileRecord>,
    pub environment: Option<EnvironmentState>,
    pub sleep_record: Option<SleepState>,
    pub sleeping: BTreeSet<SessionKey>,
    pub blocks: ChunkBlockObservations,
    ready: BTreeMap<ChunkKey, ReadyChunk>,
    drops: BTreeMap<ChunkKey, DropState>,
    containers: BTreeMap<ContainerRef, ContainerRecord>,
    container_chunks: BTreeMap<ChunkKey, ContainerState>,
    /// Accepted writes retained until a successful tick finalizes their keys.
    dirty_chunks: BTreeSet<ChunkKey>,
}

impl ResidentTickState {
    /// Explicit durable snapshots in chunk-key order, including all committed
    /// overlays and physical slots. Materialization belongs off the tick.
    pub fn ready_snapshot(&self) -> Vec<(ChunkKey, u64, u64, Chunk)> {
        self.ready
            .values()
            .map(|chunk| {
                chunk.snapshot(
                    self.blocks
                        .values()
                        .filter(|observed| observed.key == chunk.key),
                    self.drops.get(&chunk.key),
                    self.container_chunks.get(&chunk.key),
                )
            })
            .collect()
    }

    /// Carried drops in chunk-key then physical-slot order.
    pub fn drop_records(&self) -> Vec<DropRecord> {
        self.drops
            .values()
            .flat_map(|state| state.records().iter().cloned())
            .collect()
    }

    /// Carried containers from sparse records and Ready-chunk states merged
    /// by reference. The two sources are disjoint by construction: sparse
    /// staging refuses keys a Ready chunk already owns.
    pub fn container_records(&self) -> BTreeMap<ContainerRef, ContainerRecord> {
        let mut merged: BTreeMap<ContainerRef, ContainerRecord> = self.containers.clone();
        for (key, state) in &self.container_chunks {
            for reference in state.references(*key) {
                if let Some(record) = state.record(*key, reference) {
                    merged.insert(reference, record);
                }
            }
        }
        merged
    }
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
    pub fn try_new(limits: ServerLimits, world_seed: i64) -> Result<Self, ServerError> {
        let mut commands = Vec::new();
        commands
            .try_reserve_exact(limits.queued_commands())
            .map_err(|_| ServerError::Capacity {
                resource: Resource::Commands,
                limit: limits.queued_commands(),
                observed: limits.queued_commands(),
            })?;
        let metadata = Metadata {
            format_version: storage::METADATA_CURRENT_VERSION,
            seed: world_seed,
            spawn_dimension: 0,
            spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
            world_time_ticks: 0,
            day_phase_offset: 0,
            weather_kind: 0,
            weather_ticks_remaining: 0,
            depths_spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
            depths_seed_salt: 0x9e3779b97f4a7c15,
            difficulty: 0,
        };
        storage::world_metadata_encoded_len(&metadata)
            .map_err(|_| ServerError::InvalidInput { field: "metadata" })?;
        Ok(Self {
            limits,
            phase: ServerPhase::Running,
            next_session: 1,
            ids_exhausted: false,
            next_tick: 0,
            tick_failure: None,
            tick_running: false,
            world_seed,
            sessions: BTreeMap::new(),
            current_sessions: BTreeSet::new(),
            occupied: 0,
            commands,
            companion: CompanionState::default(),
            interactions: Vec::new(),
            chunk_results: Vec::new(),
            acquisition: AcquisitionState::default(),
            actor_saves: None,
            actor_saves_next: true,
            player_persistence: None,
            mob_persistence: false,
            companion_persistence: None,
            cancelled_chunks: BTreeSet::new(),
            chunk_cancel_discards: 0,
            chunk_duplicate_discards: 0,
            chunk_consumed_cancels: BTreeSet::new(),
            metadata,
            metadata_sequence: 1,
            dirty: Vec::new(),
            in_flight: Vec::new(),
            shutdown: ShutdownReport {
                final_tick: None,
                completed: Vec::new(),
                next: ShutdownPhase::StopAdmission,
                durable: 0,
                failed: 0,
                outstanding: 0,
                retryable: true,
            },
            final_consumed: false,
            views: BTreeMap::new(),
            fluid_schedule: FluidSchedule::new(),
            farmland_schedule: FarmlandSchedule::new(),
            residents: ResidentTickState::default(),
            source_player_radius: None,
            source_players: SourcePlayerBook::default(),
            source_companions: SourceCompanionBook::default(),
            passive_snow: PassiveSnowBook::default(),
            session_views: BTreeMap::new(),
            trusted_observer_enabled: false,
            trusted_observers: BTreeMap::new(),
            trusted_observer_generation: 0,
        })
    }

    /// Restores a checked fixed record before any tick or provider starts.
    /// Raw codec fields retain their source fidelity until live climate capture.
    pub fn try_new_with_metadata(
        limits: ServerLimits,
        metadata: Metadata,
    ) -> Result<Self, ServerError> {
        storage::world_metadata_encoded_len(&metadata)
            .map_err(|_| ServerError::InvalidInput { field: "metadata" })?;
        let mut authority = Self::try_new(limits, metadata.seed)?;
        authority.metadata = metadata;
        Ok(authority)
    }

    pub(crate) fn try_new_with_rules(
        limits: ServerLimits,
        metadata: Metadata,
        tunables: RuleTunables,
    ) -> Result<Self, ServerError> {
        let mut state = Self::try_new_with_metadata(limits, metadata)?;
        state.residents.environment = Some(state.initial_environment(tunables));
        Ok(state)
    }

    fn initial_environment(&self, tunables: RuleTunables) -> EnvironmentState {
        let metadata = &self.metadata;
        let seed = self.world_seed;
        EnvironmentState {
            seed,
            next_tick: self.next_tick,
            world_time: metadata.world_time_ticks,
            day_phase_offset: metadata.day_phase_offset as u16,
            season_offset: season_offset_from_seed(seed),
            weather: Weather::try_new(metadata.weather_kind).unwrap_or(Weather::Clear),
            weather_remaining: metadata.weather_ticks_remaining,
            difficulty: metadata.difficulty,
            tunables,
        }
    }

    /// Replaces committed leases with the tick's complete net viewer set.
    /// The reducer owns this commit and retired-session pruning.
    pub fn commit_viewers(&mut self, overlay: BTreeMap<SessionKey, ViewLease>) {
        self.views = overlay;
    }

    /// Installs a detached replay or harness snapshot. Production resident
    /// ownership returns through the exclusive tick context instead.
    pub fn commit_residents(&mut self, next: ResidentTickState) {
        self.residents = next;
    }

    /// Captures the final private state before consuming its one-tick reset.
    pub(crate) fn project_player_updates(&mut self, tick: u64) -> Vec<RoutedEvent> {
        let Some(environment) = self.residents.environment.as_ref() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        let mut projected = Vec::new();
        let mut refused = Vec::new();
        // Retired records retain durable and wire ownership. Their number
        // cannot enlarge this live-recipient projection or its census work.
        for (&session, &slot) in &self.residents.player_slots {
            let Some(record) = self
                .sessions
                .get(&session)
                .filter(|record| record.phase == SessionPhase::Active)
            else {
                continue;
            };
            let key = ActorKey::Player(session);
            let Some(actor) = self
                .residents
                .actors
                .get(slot)
                .filter(|actor| actor.key == key)
            else {
                refused.push(session);
                continue;
            };
            match super::player_publication::project(
                tick,
                record.last_input_sequence,
                actor,
                self.residents.inventories.get(&key),
                self.residents.runtimes.get(&key),
                self.residents.mining.get(&key),
                environment,
            ) {
                Ok(state) => {
                    events.push(RoutedEvent::new(
                        EventRecipient::Session(session.get()),
                        domain::Event::PlayerState(state),
                    ));
                    projected.push(key);
                }
                Err(_) => refused.push(session),
            }
        }
        for key in projected {
            if let Some(runtime) = self.residents.runtimes.get_mut(&key) {
                runtime.reset = false;
            }
        }
        for session in refused {
            let _ = self.retire(session, CloseReason::InvalidPlay);
        }
        events
    }

    /// Cloned resident tick state for inspection and replay assertions.
    pub fn residents(&self) -> ResidentTickState {
        self.residents.clone()
    }

    /// Borrows healthy committed owners without copying residents or pending ingress.
    /// The tick names the next executable endpoint; absolute time comes from climate.
    /// A retained hard failure fences new reads before terminal phase validation.
    ///
    /// The loan must end before an exclusive tick can execute:
    /// ```compile_fail,E0502
    /// use server::contracts::{ServerLimits, TickBudget};
    /// use server::state::AuthorityState;
    /// let limits = ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap();
    /// let mut authority = AuthorityState::try_new(limits, 42).unwrap();
    /// let view = authority.settled_read().unwrap();
    /// authority.advance_tick(TickBudget::full()).unwrap();
    /// assert_eq!(view.tick(), 0);
    /// ```
    pub fn settled_read(&self) -> Result<AuthorityReadView<'_>, ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if self.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        Ok(AuthorityReadView {
            acquisition: self.acquisition.enabled().then_some(&self.acquisition),
            tick: self.next_tick,
            world: None,
            commands: &[],
            companions: &[],
            interactions: &[],
            inventories: &self.residents.inventories,
            blocks: &self.residents.blocks,
            ready: &self.residents.ready,
            actors: &self.residents.actors,
            runtimes: &self.residents.runtimes,
            mining: &self.residents.mining,
            pre_step: &SETTLED_PRE_STEP,
            environment: self.residents.environment.as_ref(),
            containers: &self.residents.containers,
            container_chunks: &self.residents.container_chunks,
            viewers: &self.views,
            drops: &self.residents.drops,
            projectiles: &self.residents.projectiles,
            damage_intents: &[],
            metadata: &self.metadata,
            observation_trace: None,
        })
    }

    /// Login seeds for Active sessions with a save body and no player actor,
    /// in ascending session order. Saves are validated at install, so a
    /// mapping refusal only means in-memory corruption; skipping leaves the
    /// session for a later tick instead of failing the tick on login staging.
    pub(crate) fn login_seeds(&self) -> Vec<SeededPlayer> {
        if self.source_player_radius.is_some() {
            return Vec::new();
        }
        let mut seeds = Vec::new();
        for (session, record) in &self.sessions {
            if record.phase != SessionPhase::Active {
                continue;
            }
            let Some(save) = record.body.as_ref() else {
                continue;
            };
            if self
                .residents
                .actors
                .iter()
                .any(|actor| actor.key == ActorKey::Player(*session))
            {
                continue;
            }
            if let Ok(seeded) = seed_player(*session, save) {
                seeds.push(seeded);
            }
        }
        seeds
    }

    /// Carried fluid schedule for inspection and seeding. The reducer takes
    /// exclusive ownership for its world row with a replace below.
    pub fn fluid_schedule(&self) -> &FluidSchedule {
        &self.fluid_schedule
    }

    /// Exclusive carried fluid schedule. The reducer replaces it out before
    /// constructing the tick context and writes the worked value back after
    /// the context drops, so no borrowed schedule ever outlives the tick.
    pub fn fluid_schedule_mut(&mut self) -> &mut FluidSchedule {
        &mut self.fluid_schedule
    }

    /// Carried farmland schedule for inspection and seeding.
    pub fn farmland_schedule(&self) -> &FarmlandSchedule {
        &self.farmland_schedule
    }

    /// Exclusive carried farmland schedule, owned like the fluid one.
    pub fn farmland_schedule_mut(&mut self) -> &mut FarmlandSchedule {
        &mut self.farmland_schedule
    }

    pub fn phase(&self) -> ServerPhase {
        self.phase
    }

    pub fn next_tick(&self) -> u64 {
        self.next_tick
    }

    pub fn world_seed(&self) -> i64 {
        self.world_seed
    }

    pub fn limits(&self) -> ServerLimits {
        self.limits
    }

    /// Returns the authoritative per-session publication radius.
    ///
    /// The admitted declared distance plus one, clamped to the server view
    /// bound. Absent sessions yield no wanted set.
    pub(crate) fn session_view_radius(&self, session: SessionKey) -> Option<u8> {
        let record = self.sessions.get(&session)?;
        let derived = usize::from(record.view_distance).saturating_add(1);
        let clamped = derived.min(self.limits.view_radius());
        u8::try_from(clamped).ok()
    }

    pub fn admit(
        &mut self,
        login: AdmittedLogin,
        transport: TransportKind,
    ) -> Result<SessionKey, ServerError> {
        self.allocate(login, transport)
    }

    pub fn submit(
        &mut self,
        session: SessionKey,
        intent: PlayIntent,
    ) -> Result<SubmissionReceipt, ServerError> {
        self.accept(session, intent)
    }

    pub(crate) fn tick_failure(&self) -> Option<ServerError> {
        self.tick_failure
    }

    /// Partial mutations retain ownership, but this authority cannot resume or save them.
    pub(crate) fn fail_tick(&mut self, error: ServerError) -> ServerError {
        let retained = *self.tick_failure.get_or_insert(error);
        if self.phase == ServerPhase::Running {
            self.phase = ServerPhase::Closing;
        }
        retained
    }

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

    pub fn advance_tick(&mut self, work: TickBudget) -> Result<TickPublication, ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        work.validate()?;
        // Providers execute with the pre-bump tick: the reducer reads the
        // current counter as the executing tick, and the bump lands only
        // after it returns, so staged event ticks name the tick the
        // publication carries.
        let publication = super::step::reduce_tick(self, work)?;
        self.next_tick = self.next_tick.saturating_add(1);
        Ok(publication)
    }

    /// Validation precedence for the automatic source caller: the ordinary
    /// sticky-failure, Running and budget checks, then live acquisition,
    /// all before any provider is driven.
    pub(crate) fn check_source_tick(&self, work: TickBudget) -> Result<(), ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        work.validate()?;
        self.require_live_chunks(true)
    }

    /// The automatic source tick: the same ordinary validation, the source
    /// reducer threading the private goal book, and the successful counter
    /// bump only after the reducer returns. Errors leave the counter
    /// unchanged and ordinary `advance_tick` semantics untouched.
    pub(crate) fn advance_source_tick(
        &mut self,
        work: TickBudget,
        goals: &mut SourceGoals,
    ) -> Result<TickPublication, ServerError> {
        self.begin_source_tick(work, goals)?.complete()
    }

    pub fn close_session(
        &mut self,
        session: SessionKey,
        reason: CloseReason,
    ) -> Result<(), ServerError> {
        self.retire(session, reason)
    }

    /// Enables explicit source registration before any player owner exists.
    pub fn enable_source_player_restoration(&mut self, radius: u8) -> Result<(), ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if let Some(enabled) = self.source_player_radius {
            return if enabled == radius {
                Ok(())
            } else {
                Err(ServerError::InvalidInput {
                    field: "source_player_radius",
                })
            };
        }
        if !self.sessions.is_empty()
            || !self.residents.actors.is_empty()
            || !self.residents.inventories.is_empty()
            || !self.residents.runtimes.is_empty()
            || !self.residents.mining.is_empty()
        {
            return Err(ServerError::InvalidInput {
                field: "source_player_restoration",
            });
        }
        Dimension::new(u8::try_from(self.metadata.spawn_dimension).map_err(|_| {
            ServerError::Internal {
                invariant: "source player spawn metadata",
            }
        })?)
        .map_err(|_| ServerError::Internal {
            invariant: "source player spawn metadata",
        })?;
        super::actor_placement::spawn_columns(
            domain::ChunkPos::new(self.metadata.spawn_anchor.x, self.metadata.spawn_anchor.z),
            radius,
        )?;
        self.source_player_radius = Some(radius);
        Ok(())
    }

    pub(crate) fn source_players_mut(&mut self) -> &mut SourcePlayerBook {
        &mut self.source_players
    }

    pub(crate) fn source_companions_mut(&mut self) -> &mut SourceCompanionBook {
        &mut self.source_companions
    }

    pub(crate) fn passive_snow_mut(&mut self) -> &mut PassiveSnowBook {
        &mut self.passive_snow
    }

    /// Source-only effective session radius: a declared zero selects the
    /// full server view bound; any other declaration keeps the publication
    /// clamp. Non-Active sessions keep no automatic goals.
    fn source_session_radius(&self, session: SessionKey) -> Option<u8> {
        let record = self.sessions.get(&session)?;
        if record.phase != SessionPhase::Active {
            return None;
        }
        let bound = u8::try_from(self.limits.view_radius()).ok()?;
        Some(effective_radius(record.view_distance, bound))
    }

    /// Collects the bounded automatic source owner facts over the settled
    /// read view and the real retained source books.
    pub(crate) fn source_inputs_settled(&self) -> Result<SourceInputs, ServerError> {
        let view = self.settled_read()?;
        SourceInputs::collect(
            &view,
            &self.source_players,
            &self.source_companions,
            |session| self.source_session_radius(session),
            self.trusted_observer_view_facts(),
        )
    }

    pub(crate) fn prune_source_players(&mut self) {
        self.source_players.entries.retain(|key, _| {
            self.sessions
                .get(key)
                .is_some_and(|record| record.phase == SessionPhase::Active)
        });
    }

    /// Registers one bounded source companion restore identity at the startup
    /// seam. Every check precedes the first insertion, so a refusal leaves the
    /// resident lanes, the book and the wanted sets unchanged.
    pub fn register_source_companion(
        &mut self,
        id: CompanionId,
        anchor: ChunkPos,
        body: Option<CompanionBody>,
    ) -> Result<(), ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if self.next_tick != 0 || self.companion_persistence.is_some() {
            return Err(ServerError::InvalidInput {
                field: "source_companion_registration",
            });
        }
        let key = ActorKey::Companion(id);
        if self.source_companions.entries.contains_key(&id)
            || self.residents.actors.iter().any(|actor| actor.key == key)
            || self.residents.inventories.contains_key(&key)
            || self.residents.runtimes.contains_key(&key)
        {
            return Err(ServerError::InvalidInput {
                field: "source_companion_duplicate",
            });
        }
        if self
            .residents
            .actors
            .iter()
            .filter(|actor| matches!(actor.key, ActorKey::Companion(_)))
            .count()
            >= 4
        {
            return Err(ServerError::InvalidInput {
                field: "source_companion_capacity",
            });
        }
        // All checked construction precedes the resident handoff.
        let prepared = super::source_companion_restore::prepare(id, anchor, body)?;
        self.residents.actors.push(prepared.actor);
        self.residents.inventories.insert(key, prepared.inventory);
        self.residents.runtimes.insert(key, prepared.runtime);
        self.source_companions.entries.insert(id, prepared.restore);
        Ok(())
    }

    /// Sorted union of every retained pending companion scan's wanted keys.
    pub fn source_companion_pending_keys(&self) -> Vec<ChunkKey> {
        let mut keys = BTreeSet::new();
        for entry in self.source_companions.entries.values() {
            keys.extend(entry.pending_keys());
        }
        keys.into_iter().collect()
    }

    /// Clears the publication reset marker for registered Active companions
    /// through the module owner, with disjoint book and resident borrows and
    /// no observer requirement.
    pub(crate) fn finish_source_companion_resets(&mut self) {
        super::source_companion_restore::finish_publication(
            &self.source_companions,
            &mut self.residents,
        );
    }

    /// Active sessions' published identities in ascending session order.
    pub(crate) fn active_speakers(&self) -> Vec<Speaker> {
        self.sessions
            .iter()
            .filter(|(session, record)| {
                record.phase == SessionPhase::Active && !self.is_trusted_observer(**session)
            })
            .filter_map(|(session, record)| {
                Some(Speaker {
                    session: *session,
                    player_id: record.player_id,
                    display_name: DisplayName::try_from_canonical(record.display_name.clone())
                        .ok()?,
                })
            })
            .collect()
    }

    /// Whether the named session is still an active chat sender.
    pub fn freeze_eligible(&mut self, tick: u64) -> Vec<CommandEnvelope> {
        let mut kept = Vec::new();
        let mut frozen = Vec::new();
        for command in self.commands.drain(..) {
            if command.tick() <= tick {
                frozen.push(command);
            } else {
                kept.push(command);
            }
        }
        self.commands = kept;
        frozen
    }

    /// Current length of the shared command queue. Reducers record it before
    /// `freeze_eligible` so `requeue_frozen` can bound the put-back.
    pub(crate) fn queued_command_len(&self) -> usize {
        self.commands.len()
    }

    /// Puts envelopes taken by `freeze_eligible` back on the shared queue.
    ///
    /// These envelopes already passed intake and reoccupy the slots they held
    /// before the take, so this is not a new admission and never consults the
    /// queue limit: with no intake between take and put-back, the queue cannot
    /// end longer than `queued_before_freeze`. A longer queue means a reducer
    /// returned envelopes it never took; that is reported as an internal error
    /// rather than left as an over-full queue that later refuses intake with
    /// no recorded cause. The envelopes stay queued either way, so nothing
    /// accepted is dropped.
    pub(crate) fn requeue_frozen(
        &mut self,
        frozen: Vec<CommandEnvelope>,
        queued_before_freeze: usize,
    ) -> Result<(), ServerError> {
        self.commands.extend(frozen);
        debug_assert!(
            self.commands.len() <= queued_before_freeze,
            "command requeue exceeded the frozen queue length: {} > {}",
            self.commands.len(),
            queued_before_freeze,
        );
        if self.commands.len() > queued_before_freeze {
            return Err(ServerError::Internal {
                invariant: "command requeue exceeded the frozen queue length",
            });
        }
        Ok(())
    }

    /// Puts envelopes onto the shared command queue under the intake limit.
    /// Enqueues before returning `Capacity`, so a refused batch is not dropped.
    /// Production tick paths use `requeue_frozen` instead; this stays for
    /// in-crate and trait callers that restore a previously frozen batch.
    pub(crate) fn carry(&mut self, batch: Vec<CommandEnvelope>) -> Result<(), ServerError> {
        let observed = self.commands.len().saturating_add(batch.len());
        if observed > self.limits.queued_commands() {
            self.commands.extend(batch);
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: self.limits.queued_commands(),
                observed,
            });
        }
        self.commands.extend(batch);
        Ok(())
    }

    /// Starts managed acquisition only on an empty world; actor state may exist.
    pub fn enable_live_chunks(&mut self) -> Result<(), ServerError> {
        if self.acquisition.enabled() {
            return Ok(());
        }
        if self.phase != ServerPhase::Running
            || !self.residents.blocks.is_empty()
            || !self.residents.ready.is_empty()
            || !self.residents.drops.is_empty()
            || !self.residents.containers.is_empty()
            || !self.residents.container_chunks.is_empty()
            || !self.residents.dirty_chunks.is_empty()
            || !self.chunk_results.is_empty()
            || !self.dirty.is_empty()
            || !self.in_flight.is_empty()
        {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        self.acquisition.enable();
        Ok(())
    }
    fn require_live_chunks(&self, running: bool) -> Result<(), ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if !self.acquisition.enabled()
            || self.phase == ServerPhase::Closed
            || (running && self.phase != ServerPhase::Running)
        {
            Err(ServerError::InvalidState { phase: self.phase })
        } else {
            Ok(())
        }
    }
    /// Transfers clean unwanted bodies; admission is separate from CPU disposal.
    pub fn retire_unwanted_chunks(
        &mut self,
        port: &mut dyn super::chunk_retirement::ChunkRetirementPort,
        max_chunks: usize,
    ) -> Result<ChunkRetirementReport, ServerError> {
        use super::chunk_retirement::{MAX_CHUNK_RETIREMENTS, RetiredChunk};
        self.require_live_chunks(false)?;
        if !self.residents.dirty_chunks.is_empty() {
            return Err(ServerError::Internal {
                invariant: "uncommitted chunk retirement",
            });
        }
        if !self.residents.containers.is_empty() {
            return Err(ServerError::Internal {
                invariant: "managed sparse containers",
            });
        }
        let mut report = ChunkRetirementReport::default();
        for _ in 0..max_chunks.min(MAX_CHUNK_RETIREMENTS) {
            if port.occupied() >= MAX_CHUNK_RETIREMENTS {
                break;
            }
            let Some((key, generation)) = self.acquisition.next_retirement() else {
                break;
            };
            if !self
                .residents
                .ready
                .get(&key)
                .is_some_and(|r| r.key == key && r.generation == generation)
                || !self.residents.drops.contains_key(&key)
                || !self.residents.container_chunks.contains_key(&key)
            {
                report.first_error = Some(ServerError::Internal {
                    invariant: "managed chunk ownership",
                });
                break;
            }
            // Keep scalar eligibility intact until admission accepts all owners.
            let owner = RetiredChunk::new(
                self.residents
                    .ready
                    .remove(&key)
                    .expect("validated Ready owner"),
                self.residents
                    .drops
                    .remove(&key)
                    .expect("validated drop owner"),
                self.residents
                    .container_chunks
                    .remove(&key)
                    .expect("validated container owner"),
                self.residents.blocks.take_chunk(key),
            );
            match port.submit(owner) {
                Ok(()) => {
                    self.acquisition.retired(key, generation);
                    report.retired += 1;
                }
                Err(rejected) => {
                    // The port returns the same complete body, including tree nodes.
                    let (ready, drops, containers, observations) = rejected.owner.into_parts();
                    self.residents.ready.insert(key, ready);
                    self.residents.drops.insert(key, drops);
                    self.residents.container_chunks.insert(key, containers);
                    if let Some(owner) = observations {
                        self.residents.blocks.restore_chunk(key, owner);
                    }
                    report.first_error = Some(rejected.error);
                    break;
                }
            }
        }
        Ok(report)
    }

    pub fn replace_chunk_wants(&mut self, wants: BTreeSet<ChunkKey>) -> Result<(), ServerError> {
        self.require_live_chunks(true)?;
        if self.trusted_observers.is_empty() {
            self.acquisition.replace_wants(wants)
        } else {
            self.acquisition.replace_observer_wants(wants)
        }
    }
    pub fn live_chunk_facts(&self, key: ChunkKey) -> Option<LiveChunkFacts> {
        self.acquisition.facts(key)
    }
    pub fn live_chunk_error(&self, key: ChunkKey) -> Option<&ServerError> {
        self.acquisition.error(key)
    }
    pub fn reserve_chunk_load(
        &mut self,
        key: ChunkKey,
    ) -> Result<ChunkLoadReservation, ServerError> {
        self.require_live_chunks(true)?;
        self.acquisition.reserve_load(key)
    }
    pub fn bind_chunk_load(
        &mut self,
        r: ChunkLoadReservation,
        request: ChunkRequestId,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(false)?;
        self.acquisition.bind_load(r, request)
    }
    pub fn abort_chunk_load(
        &mut self,
        r: ChunkLoadReservation,
        error: ServerError,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(false)?;
        self.acquisition.abort_load(r, error)
    }
    pub fn reserve_chunk_generation(
        &mut self,
        key: ChunkKey,
    ) -> Result<ChunkGenerationReservation, ServerError> {
        self.require_live_chunks(true)?;
        self.acquisition.reserve_generation(key)
    }
    pub fn bind_chunk_generation(
        &mut self,
        r: ChunkGenerationReservation,
        request: ChunkRequestId,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(false)?;
        self.acquisition.bind_generation(r, request)
    }
    pub fn abort_chunk_generation(
        &mut self,
        r: ChunkGenerationReservation,
        error: ServerError,
    ) -> Result<(), ServerError> {
        self.require_live_chunks(false)?;
        self.acquisition.abort_generation(r, error)
    }
    // Return the whole refused event; its prepared owner must never be cloned.
    #[allow(clippy::result_large_err)]
    pub fn offer_acquired(
        &mut self,
        event: AcquiredChunkEvent,
    ) -> Result<(), RejectedAcquiredChunk> {
        if let Err(error) = self.require_live_chunks(false) {
            return Err(RejectedAcquiredChunk { error, event });
        }
        self.acquisition.offer(event)
    }

    // Refusal returns the original owned chunk result, including in managed
    // mode; the mailbox never stores or copies a rejected record.
    #[allow(clippy::result_large_err)]
    pub fn admit_chunk(&mut self, result: ChunkResult) -> Result<(), ChunkResult> {
        if self.acquisition.enabled() {
            return Err(result);
        }
        if self.cancelled_chunks.remove(&result.request) {
            // The tombstone rejects exactly one late completion. The consumed
            // request stays recorded so one further repeat classifies as a
            // duplicate instead of entering the queue.
            self.chunk_cancel_discards += 1;
            self.chunk_consumed_cancels.insert(result.request);
            return Ok(());
        }
        if self
            .chunk_results
            .iter()
            .any(|queued| queued.request == result.request)
            || self.chunk_consumed_cancels.contains(&result.request)
        {
            // A repeated completion for an already-queued or already-discarded
            // request is silently discarded; ownership is released here.
            self.chunk_duplicate_discards += 1;
            return Ok(());
        }
        if self.chunk_results.len() >= self.limits.ready_chunk_results() {
            return Err(result);
        }
        self.chunk_results.push(result);
        Ok(())
    }

    pub fn drain_chunks(&mut self, max: usize) -> Vec<ChunkResult> {
        let count = max.min(self.chunk_results.len());
        self.chunk_results.drain(..count).collect()
    }

    pub fn cancel_chunk(&mut self, request: ChunkRequestId) {
        if self.acquisition.enabled() {
            return;
        }
        self.chunk_results
            .retain(|result| result.request != request);
        self.cancelled_chunks.insert(request);
    }

    /// Counted chunk-result discards: completions rejected by a cancellation
    /// tombstone first, repeats second. Neither is ever installed.
    pub fn chunk_discard_counts(&self) -> (usize, usize) {
        (self.chunk_cancel_discards, self.chunk_duplicate_discards)
    }

    pub fn enqueue_interaction(&mut self, value: AuthorityInteraction) -> Result<(), ServerError> {
        let observed = self.commands.len().saturating_add(self.interactions.len());
        if observed >= self.limits.queued_commands() {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: self.limits.queued_commands(),
                observed: observed + 1,
            });
        }
        self.interactions.push(value);
        Ok(())
    }

    pub fn begin_close(&mut self) -> bool {
        if self.phase != ServerPhase::Running {
            return false;
        }
        self.phase = ServerPhase::Closing;
        true
    }

    pub fn run_final(&mut self, reducer: &mut dyn FinalReducer) -> Result<u64, ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if self.phase == ServerPhase::Closed || self.final_consumed {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        let tick = reducer.reduce_final(self)?;
        self.final_consumed = true;
        self.next_tick = self.next_tick.saturating_add(1);
        Ok(tick)
    }

    pub fn freeze(&mut self) -> FrozenAuthority {
        FrozenAuthority {
            final_tick: self.shutdown.final_tick.unwrap_or(self.next_tick),
            save_keys: self.pending_save_keys(),
        }
    }

    pub fn shutdown_progress(&self) -> ShutdownReport {
        self.shutdown.clone()
    }

    pub fn record_progress(&mut self, report: ShutdownReport) {
        self.shutdown = report;
    }

    pub fn mark_closed(&mut self) {
        self.phase = ServerPhase::Closed;
        self.shutdown.next = ShutdownPhase::Closed;
        self.shutdown.retryable = false;
    }

    /// Captures the current Ready target without materialization or scheduling.
    /// Call after live commit; physical counter-only slot values remain current
    /// even when they share a durable revision with an earlier capture.
    pub fn capture_chunk_snapshot(
        &self,
        key: ChunkKey,
        urgency: SaveUrgency,
    ) -> Option<OwnedSnapshot> {
        if self.tick_failure.is_some() {
            return None;
        }
        if self.acquisition.enabled()
            && !self.acquisition.facts(key).is_some_and(|f| {
                matches!(f.phase, LiveChunkPhase::Ready | LiveChunkPhase::Unloading)
            })
        {
            return None;
        }
        let chunk = self.residents.ready.get(&key)?;
        // Live captures use the source scheduling metric; mailbox admission
        // independently reserves its compression maximum. Legacy fixtures keep it.
        let estimate = if self.acquisition.enabled() {
            chunk.payload_estimate()?
        } else {
            crate::store::mailbox::CHUNK_MAX_RESERVATION
        };
        let view = chunk.capture(
            self.residents.drops.get(&key),
            self.residents.container_chunks.get(&key),
        );
        OwnedSnapshot::try_new(
            SaveKey::Chunk(key),
            view.revision(),
            estimate,
            urgency,
            SaveValue::ChunkView(view),
        )
        .ok()
    }

    pub fn select(&mut self, mode: SaveMode, budget: SaveBudget) -> Vec<OwnedSnapshot> {
        if self.tick_failure.is_some() || self.phase == ServerPhase::Closed {
            return Vec::new();
        }
        if self.acquisition.enabled() {
            return self.select_live(mode, budget);
        }
        let mut chosen = Vec::new();
        let mut rest = Vec::new();
        let mut bytes = 0usize;
        for snapshot in self.dirty.drain(..) {
            let first = chosen.is_empty();
            let fits_count = chosen.len() < budget.chunks;
            let fits_bytes =
                bytes.saturating_add(snapshot.estimated_bytes) <= budget.estimated_bytes;
            if first || (fits_count && fits_bytes) {
                bytes = bytes.saturating_add(snapshot.estimated_bytes);
                self.in_flight.push(snapshot.clone());
                chosen.push(snapshot);
            } else {
                rest.push(snapshot);
            }
        }
        self.dirty = rest;
        chosen
    }

    // Selection consults only the ordered dirty index and captures admitted keys.
    fn select_live_chunks(&mut self, mode: SaveMode, budget: SaveBudget) -> Vec<OwnedSnapshot> {
        let mut chosen = Vec::new();
        let mut bytes = 0usize;
        while self.acquisition.stats().in_flight < 8 && chosen.len() < 8 {
            let Some((key, estimate, urgency)) = self.acquisition.next_save(mode) else {
                break;
            };
            if !chosen.is_empty()
                && (chosen.len() >= budget.chunks
                    || bytes.saturating_add(estimate) > budget.estimated_bytes)
            {
                break;
            }
            let Some(snapshot) = self.capture_chunk_snapshot(key, urgency) else {
                self.acquisition.save_error(
                    key,
                    ServerError::Internal {
                        invariant: "chunk payload estimate",
                    },
                );
                break;
            };
            if let Err(error) = self.acquisition.selected(snapshot.clone()) {
                self.acquisition.save_error(key, error);
                break;
            }
            bytes = bytes.saturating_add(estimate);
            chosen.push(snapshot);
        }
        chosen
    }

    pub fn return_dirty(&mut self, snapshot: OwnedSnapshot) {
        if self.acquisition.enabled() {
            if self.actor_saves.is_some()
                && !matches!(snapshot.key, SaveKey::Chunk(_) | SaveKey::Metadata)
            {
                self.return_actor_dirty(&snapshot);
                return;
            }
            self.acquisition.release(&snapshot);
            return;
        }
        if let Some(position) = self.in_flight.iter().position(|held| held == &snapshot) {
            self.in_flight.remove(position);
        }
        self.dirty.push(snapshot);
    }

    pub fn apply_completion(&mut self, completion: SaveCompletion) -> AckReport {
        if self.acquisition.enabled() {
            return self.apply_live_completion(completion);
        }
        // The scheduler owns ticket correlation; this owner verifies the
        // echoed immutable preimages before touching any selected token.
        let identities_match = completion.submitted.len() == completion.snapshots.len()
            && completion.submitted.iter().zip(&completion.snapshots).all(
                |((key, revision), snapshot)| {
                    key == &snapshot.key && *revision == snapshot.revision
                },
            )
            && completion
                .committed
                .iter()
                .all(|identity| completion.submitted.contains(identity))
            && completion.snapshots.iter().all(|snapshot| {
                // Independent captures can share a revision; only one exact
                // held preimage must match. Unknown identities retain their lanes.
                let mut candidates = self
                    .in_flight
                    .iter()
                    .filter(|held| held.key == snapshot.key && held.revision == snapshot.revision);
                match candidates.next() {
                    None => true,
                    Some(held) => held == snapshot || candidates.any(|held| held == snapshot),
                }
            });
        let mut errors: Vec<_> = completion.error.into_iter().collect();
        if !identities_match {
            errors.push(ServerError::Internal {
                invariant: "save completion identity",
            });
            return AckReport {
                acked: 0,
                released: 0,
                retry: Vec::new(),
                errors,
            };
        }
        let mut acked = 0;
        let mut released = 0;
        let mut retry = Vec::new();
        for snapshot in completion.snapshots {
            let position = self.in_flight.iter().position(|held| held == &snapshot);
            // Metadata has an explicit direct-scheduler lane: unlike actor
            // and chunk saves, metadata_snapshot is submitted without select.
            if position.is_none() && !matches!(snapshot.key, SaveKey::Metadata) {
                continue;
            }
            let listed = completion
                .committed
                .contains(&(snapshot.key.clone(), snapshot.revision));
            if listed {
                acked += 1;
                if let Some(position) = position {
                    self.in_flight.remove(position);
                }
            } else {
                released += 1;
                // Backoff owns a payload copy while this token remains
                // charged; return_dirty or its retry ack releases the token.
                retry.push(snapshot);
            }
        }
        if !retry.is_empty() && errors.is_empty() {
            errors.push(ServerError::Internal {
                invariant: "incomplete save completion",
            });
        }
        AckReport {
            acked,
            released,
            retry,
            errors,
        }
    }

    fn apply_live_completion(&mut self, completion: SaveCompletion) -> AckReport {
        if self.actor_saves.is_some() {
            return self.apply_actor_completion(completion);
        }
        let mut errors: Vec<_> = completion.error.into_iter().collect();
        let observed = completion
            .snapshots
            .len()
            .max(completion.submitted.len())
            .max(completion.committed.len());
        if observed > 8 {
            errors.push(ServerError::Capacity {
                resource: Resource::SaveChunks,
                limit: 8,
                observed,
            });
            return AckReport {
                acked: 0,
                released: 0,
                retry: Vec::new(),
                errors,
            };
        }
        let mut keys = BTreeSet::new();
        let mut committed_keys = BTreeSet::new();
        let identity = completion.committed.iter().all(|(key, _)| match key {
            SaveKey::Chunk(key) => committed_keys.insert(*key),
            _ => true,
        }) && completion.submitted.len() == completion.snapshots.len()
            && completion
                .submitted
                .iter()
                .zip(&completion.snapshots)
                .all(|((key, revision), s)| key == &s.key && *revision == s.revision)
            && completion
                .committed
                .iter()
                .all(|id| completion.submitted.contains(id))
            && completion.snapshots.iter().all(|s| match s.key {
                SaveKey::Chunk(key) => {
                    keys.insert(key)
                        && (!self.acquisition.has_target(key, s.revision)
                            || self.acquisition.matches(s))
                }
                _ => true,
            });
        let validation = if !identity {
            Err(ServerError::Internal {
                invariant: "save completion identity",
            })
        } else {
            completion
                .snapshots
                .iter()
                .try_for_each(|s| self.acquisition.validate_saved(s))
        };
        if let Err(error) = validation {
            errors.push(error);
            return AckReport {
                acked: 0,
                released: 0,
                retry: Vec::new(),
                errors,
            };
        }
        let mut acked = 0;
        let mut released = 0;
        let mut retry = Vec::new();
        for snapshot in completion.snapshots {
            let held = self.acquisition.matches(&snapshot);
            if !held && !matches!(snapshot.key, SaveKey::Metadata) {
                continue;
            }
            if completion
                .committed
                .contains(&(snapshot.key.clone(), snapshot.revision))
            {
                if held {
                    // Whole-batch validation above makes this key-local update infallible.
                    self.acquisition
                        .saved(&snapshot)
                        .expect("validated live save preimage");
                }
                acked += 1;
            } else {
                released += 1;
                // The scheduler retries this exact capture while the flight stays charged.
                retry.push(snapshot);
            }
        }
        if !retry.is_empty() && errors.is_empty() {
            errors.push(ServerError::Internal {
                invariant: "incomplete save completion",
            });
        }
        AckReport {
            acked,
            released,
            retry,
            errors,
        }
    }

    pub fn save_stats(&self) -> SaveStats {
        if self.acquisition.enabled() {
            let mut stats = self.acquisition.stats();
            if let Some(ledger) = &self.actor_saves {
                let actors = ledger.stats();
                stats.dirty = stats.dirty.saturating_add(actors.dirty);
                stats.in_flight = stats.in_flight.saturating_add(actors.in_flight);
                stats.estimated_unsaved_bytes = stats
                    .estimated_unsaved_bytes
                    .saturating_add(actors.estimated_unsaved_bytes);
            }
            return stats;
        }
        let estimated_unsaved_bytes = self
            .dirty
            .iter()
            .chain(self.in_flight.iter())
            .fold(0usize, |sum, snapshot| {
                sum.saturating_add(snapshot.estimated_bytes)
            });
        SaveStats {
            dirty: self.dirty.len(),
            in_flight: self.in_flight.len(),
            estimated_unsaved_bytes,
        }
    }

    /// Captures only committed climate fields; anchors, salt and difficulty
    /// remain the startup configuration. Distinct targets advance one checked
    /// process-local sequence, and refusal leaves the last captured target intact.
    pub fn try_metadata_snapshot(&mut self) -> Result<OwnedSnapshot, ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        let mut target = self.metadata.clone();
        if let Some(environment) = &self.residents.environment {
            target.world_time_ticks = environment.world_time;
            target.day_phase_offset = u64::from(environment.day_phase_offset);
            target.weather_kind = environment.weather.wire_id();
            target.weather_ticks_remaining = environment.weather_remaining;
        }
        let estimated_bytes = storage::world_metadata_encoded_len(&target)
            .map_err(|_| ServerError::InvalidInput { field: "metadata" })?;
        if target != self.metadata {
            let sequence = self
                .metadata_sequence
                .checked_add(1)
                .ok_or(ServerError::Internal {
                    invariant: "metadata sequence space",
                })?;
            self.metadata = target;
            self.metadata_sequence = sequence;
        }
        Ok(OwnedSnapshot {
            key: SaveKey::Metadata,
            revision: self.metadata_sequence,
            estimated_bytes,
            urgency: SaveUrgency::Autosave,
            value: SaveValue::Metadata(self.metadata.clone()),
        })
    }

    /// Returns the last captured target. Live persistence producers use
    /// `try_metadata_snapshot` so current climate and capture failures reach storage.
    pub fn metadata_snapshot(&self) -> OwnedSnapshot {
        let estimated_bytes = storage::world_metadata_encoded_len(&self.metadata).unwrap_or(0);
        OwnedSnapshot {
            key: SaveKey::Metadata,
            revision: self.metadata_sequence,
            estimated_bytes,
            urgency: SaveUrgency::Autosave,
            value: SaveValue::Metadata(self.metadata.clone()),
        }
    }

    pub fn remember_dirty(&mut self, snapshot: OwnedSnapshot) -> Result<(), ServerError> {
        if self.acquisition.enabled() {
            return Err(ServerError::InvalidInput {
                field: "manual_live_snapshot",
            });
        }
        self.dirty.push(snapshot);
        Ok(())
    }
}

/// A closed FIFO and a newly overflowing FIFO have different retirement owners.
/// Encodes one packet with the protocol codec. A short buffer is resized to
/// the length the codec reports. Any other codec refusal is the existing
/// packet input error; this function does not choose a wire layout.
pub(crate) fn encode_packet(
    codec: &mut ProtocolCodec,
    packet: &ServerPacket,
) -> Result<Vec<u8>, ServerError> {
    let mut buffer = vec![0u8; 64];
    loop {
        match codec.encode_server_into(packet, &mut buffer) {
            Ok(written) => {
                buffer.truncate(written);
                // Identity travels with the immutable publication bytes so
                // every transport consumes the same canonical wire record.
                return protocol::write_frame(packet.key().id, &buffer)
                    .map_err(|_| ServerError::InvalidInput { field: "packet" });
            }
            Err(ProtocolError::OutputTooSmall { needed, .. }) if needed > buffer.len() => {
                buffer.resize(needed, 0);
            }
            Err(_) => return Err(ServerError::InvalidInput { field: "packet" }),
        }
    }
}

impl SessionPort for AuthorityState {
    fn allocate(
        &mut self,
        login: AdmittedLogin,
        kind: TransportKind,
    ) -> Result<SessionKey, ServerError> {
        AuthorityState::allocate(self, login, kind)
    }
    fn prepare(
        &mut self,
        login: AdmittedLogin,
        kind: TransportKind,
    ) -> Result<SessionKey, ServerError> {
        AuthorityState::prepare(self, login, kind)
    }
    fn install(
        &mut self,
        session: SessionKey,
        loaded: Option<PlayerSave>,
    ) -> Result<(), ServerError> {
        AuthorityState::install(self, session, loaded)
    }
    fn activate(&mut self, session: SessionKey) -> Result<(), ServerError> {
        AuthorityState::activate(self, session)
    }
    fn session(&self, key: SessionKey) -> Option<SessionFacts> {
        AuthorityState::session(self, key)
    }
    fn retire(&mut self, key: SessionKey, reason: CloseReason) -> Result<(), ServerError> {
        AuthorityState::retire(self, key, reason)
    }
    fn accept(
        &mut self,
        session: SessionKey,
        intent: PlayIntent,
    ) -> Result<SubmissionReceipt, ServerError> {
        AuthorityState::accept(self, session, intent)
    }
    fn apply_sequence(&mut self, session: SessionKey, sequence: u64) -> bool {
        AuthorityState::apply_sequence(self, session, sequence)
    }
}

impl MailboxPort for AuthorityState {
    fn freeze_eligible(&mut self, tick: u64) -> Vec<CommandEnvelope> {
        AuthorityState::freeze_eligible(self, tick)
    }
    fn carry(&mut self, batch: Vec<CommandEnvelope>) -> Result<(), ServerError> {
        AuthorityState::carry(self, batch)
    }
    fn admit_chunk(&mut self, result: ChunkResult) -> Result<(), ChunkResult> {
        AuthorityState::admit_chunk(self, result)
    }
    fn drain_chunks(&mut self, max: usize) -> Vec<ChunkResult> {
        AuthorityState::drain_chunks(self, max)
    }
    fn cancel_chunk(&mut self, request: ChunkRequestId) {
        AuthorityState::cancel_chunk(self, request)
    }
    fn drain_companions(&mut self, max: usize) -> Vec<CompanionActionEnvelope> {
        AuthorityState::drain_companions(self, max)
    }
    fn enqueue_interaction(&mut self, value: AuthorityInteraction) -> Result<(), ServerError> {
        AuthorityState::enqueue_interaction(self, value)
    }
}

impl PreparedPublicationPort for AuthorityState {
    fn enqueue_prepared(
        &mut self,
        session: SessionKey,
        frame: PreparedFrame,
    ) -> Result<EnqueueOutcome, ServerError> {
        AuthorityState::enqueue_prepared(self, session, frame)
    }
    fn take_prepared_outbox(
        &mut self,
        session: SessionKey,
        max_frames: usize,
        max_bytes: usize,
    ) -> Result<Vec<PreparedFrame>, ServerError> {
        AuthorityState::take_prepared_outbox(self, session, max_frames, max_bytes)
    }
}

impl PublicationPort for AuthorityState {
    fn publish(&mut self, publication: TickPublication) -> Result<(), ServerError> {
        AuthorityState::publish(self, publication)
    }
    fn take_outbox(
        &mut self,
        session: SessionKey,
        max_frames: usize,
        max_bytes: usize,
    ) -> Result<Vec<Vec<u8>>, ServerError> {
        AuthorityState::take_outbox(self, session, max_frames, max_bytes)
    }
    fn close_outbox(&mut self, session: SessionKey, reason: CloseReason) {
        AuthorityState::close_outbox(self, session, reason)
    }
}

impl LifecyclePort for AuthorityState {
    fn begin_close(&mut self) -> bool {
        AuthorityState::begin_close(self)
    }
    fn run_final(&mut self, reducer: &mut dyn FinalReducer) -> Result<u64, ServerError> {
        AuthorityState::run_final(self, reducer)
    }
    fn freeze(&mut self) -> FrozenAuthority {
        AuthorityState::freeze(self)
    }
    fn shutdown_progress(&self) -> ShutdownReport {
        AuthorityState::shutdown_progress(self)
    }
    fn record_progress(&mut self, report: ShutdownReport) {
        AuthorityState::record_progress(self, report)
    }
    fn mark_closed(&mut self) {
        AuthorityState::mark_closed(self)
    }
}

impl SaveAuthority for AuthorityState {
    fn select(&mut self, mode: SaveMode, budget: SaveBudget) -> Vec<OwnedSnapshot> {
        AuthorityState::select(self, mode, budget)
    }
    fn return_dirty(&mut self, snapshot: OwnedSnapshot) {
        AuthorityState::return_dirty(self, snapshot)
    }
    fn apply_completion(&mut self, completion: SaveCompletion) -> AckReport {
        AuthorityState::apply_completion(self, completion)
    }
    fn save_stats(&self) -> SaveStats {
        AuthorityState::save_stats(self)
    }
    fn metadata_snapshot(&self) -> OwnedSnapshot {
        AuthorityState::metadata_snapshot(self)
    }
    fn try_metadata_snapshot(&mut self) -> Result<OwnedSnapshot, ServerError> {
        AuthorityState::try_metadata_snapshot(self)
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

/// One resolver owns this bounded trace; ordinary authority reads do not record.
#[derive(Default)]
pub(crate) struct ObservationTrace {
    cells: BTreeMap<(Dimension, domain::BlockPos), Option<BlockObservation>>,
    overflow: bool,
}

impl ObservationTrace {
    fn record(
        &mut self,
        dimension: Dimension,
        pos: domain::BlockPos,
        value: Option<BlockObservation>,
    ) -> bool {
        if self.overflow {
            return false;
        }
        if !self.cells.contains_key(&(dimension, pos)) && self.cells.len() >= 512 {
            self.overflow = true;
            return false;
        }
        self.cells.entry((dimension, pos)).or_insert(value);
        true
    }

    pub(crate) fn check_capacity(&self) -> Result<(), RuleReject> {
        if self.overflow {
            Err(RuleReject::ResourceFull(Resource::RuleEffects))
        } else {
            Ok(())
        }
    }
}

/// Private cumulative output preview: failed attempts never consume capacity
/// or mutate the immutable authority base. One player death admits at most
/// forty slot batches; final compound staging remains the publication owner.
pub(crate) struct DropRehearsal<'a> {
    acquisition: Option<&'a AcquisitionState>,
    drops: &'a BTreeMap<ChunkKey, DropState>,
    ready: &'a BTreeMap<ChunkKey, ReadyChunk>,
    pending: BTreeMap<ChunkKey, DropState>,
}

impl DropRehearsal<'_> {
    pub(crate) fn try_insert(&mut self, batch: &DropBatch) -> Result<(), RuleReject> {
        drop_store::validate_batch(batch)?;
        let (key, _) = drop_store::batch_location(batch)?;
        if self.acquisition.is_some_and(|book| !book.available(key)) {
            return Err(RuleReject::StaleObservation);
        }
        let mut next = self
            .pending
            .get(&key)
            .or_else(|| self.drops.get(&key))
            .ok_or(RuleReject::StaleObservation)?
            .clone();
        next.insert(key, batch)?;
        if next.dirty
            && self
                .ready
                .get(&key)
                .is_some_and(|chunk| chunk.revision == u64::MAX)
        {
            return Err(RuleReject::StaleObservation);
        }
        // Install only a complete successful preview, including revision admission.
        self.pending.insert(key, next);
        Ok(())
    }
}

impl<'a> AuthorityReadView<'a> {
    fn available(&self, key: ChunkKey) -> bool {
        self.acquisition.is_none_or(|book| book.available(key))
    }
    /// A shorter borrowed view keeps the collector local to one resolution.
    pub(crate) fn with_observation_trace<'b>(
        &'b self,
        trace: &'b RefCell<ObservationTrace>,
    ) -> AuthorityReadView<'b> {
        let mut view = *self;
        view.observation_trace = Some(trace);
        view
    }

    pub(crate) fn mutation_basis(
        &self,
        actor: ActorKey,
        trace: &ObservationTrace,
    ) -> Result<MutationReadBasis, RuleReject> {
        trace.check_capacity()?;
        let record = self.actor(actor).ok_or(RuleReject::StaleObservation)?;
        if record.lifecycle != ActorLifecycle::Active {
            return Err(RuleReject::StaleObservation);
        }
        let environment = self.environment().ok_or(RuleReject::StaleObservation)?;
        Ok(MutationReadBasis {
            actor,
            dimension: record.dimension,
            motion: record.motion,
            look: record.look,
            seed: environment.seed,
            tunables: environment.tunables,
            cells: trace
                .cells
                .iter()
                .map(|((dimension, pos), observed)| (*dimension, *pos, *observed))
                .collect(),
        })
    }
    /// Sparse fixture cells alone do not establish a Ready chunk.
    pub fn ready_chunk(&self, key: ChunkKey) -> bool {
        self.available(key) && self.ready.contains_key(&key)
    }
    pub(crate) fn ready_blocks(&self, key: ChunkKey) -> Option<&ReadyChunk> {
        if !self.available(key) {
            return None;
        }
        self.ready.get(&key)
    }

    /// Exact Ready identity including accepted work in this tick. Sparse
    /// observations cannot supply a revision for an unavailable chunk.
    pub fn ready_chunk_revision(&self, key: ChunkKey) -> Option<u64> {
        if !self.available(key) {
            return None;
        }
        let chunk = self.ready.get(&key)?;
        Some(
            chunk.pending_revision(
                self.drops.get(&key).is_some_and(|state| state.dirty)
                    || self
                        .container_chunks
                        .get(&key)
                        .is_some_and(|state| state.dirty),
            ),
        )
    }
    /// Ready-chunk keys in deterministic key order for ring-ordered scans
    /// such as death drops. The set is bounded by chunk-result caps, so
    /// collecting it never scans the world.
    pub fn ready_chunk_keys(&self) -> Vec<ChunkKey> {
        self.ready
            .keys()
            .copied()
            .filter(|key| self.available(*key))
            .collect()
    }
    /// World spawn anchor for death reset teleport when the actor carries no
    /// bed respawn. `None` only on corrupt metadata, which providers refuse.
    pub fn spawn_anchor(&self) -> Option<(Dimension, domain::ChunkPos)> {
        let dimension = Dimension::new(u8::try_from(self.metadata.spawn_dimension).ok()?).ok()?;
        Some((
            dimension,
            domain::ChunkPos::new(self.metadata.spawn_anchor.x, self.metadata.spawn_anchor.z),
        ))
    }
    /// The source height map counts every non-air cell, including transparent blocks.
    pub fn highest_non_air(&self, dimension: Dimension, x: i32, z: i32) -> Option<i32> {
        let key = block_key(dimension, domain::BlockPos::new(x, 0, z));
        if !self.available(key) {
            return None;
        }
        self.ready.get(&key).map(|chunk| chunk.height(x, z))
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn world_time(&self) -> u64 {
        self.world
            .map(|world| world.world_time_ticks())
            .or_else(|| self.environment.map(|environment| environment.world_time))
            .unwrap_or(self.metadata.world_time_ticks)
    }
    pub fn world(&self) -> Option<WorldState> {
        self.world
    }
    pub fn commands(&self) -> &'a [CommandEnvelope] {
        self.commands
    }
    pub fn companion_actions(&self) -> &'a [CompanionActionEnvelope] {
        self.companions
    }
    pub fn interactions(&self) -> &'a [AuthorityInteraction] {
        self.interactions
    }
    pub fn inventory(&self, key: ActorKey) -> Option<&'a InventoryRecord> {
        self.inventories.get(&key)
    }
    pub fn block(&self, dimension: Dimension, pos: domain::BlockPos) -> Option<u16> {
        self.observation(dimension, pos)
            .map(|observed| observed.block)
    }
    /// Managed collision reads normalize out-of-height air without a mutation address.
    /// In-height reads retain current observations and their trace refusal policy.
    pub(crate) fn live_collision_block(
        &self,
        dimension: Dimension,
        pos: domain::BlockPos,
    ) -> Option<u16> {
        if self.acquisition.is_some() && !(-64..320).contains(&pos.y()) {
            return Some(0);
        }
        self.observation(dimension, pos)
            .map(|observed| observed.block)
    }
    /// Exact chunk/cell indexing observes this tick's writes before the compact
    /// immutable base. Missing data remains unavailable rather than inferred air.
    pub fn observation(
        &self,
        dimension: Dimension,
        pos: domain::BlockPos,
    ) -> Option<BlockObservation> {
        let observed = self.untracked_observation(dimension, pos);
        if let Some(trace) = self.observation_trace
            && !trace.borrow_mut().record(dimension, pos, observed)
        {
            return None;
        }
        observed
    }

    fn untracked_observation(
        &self,
        dimension: Dimension,
        pos: domain::BlockPos,
    ) -> Option<BlockObservation> {
        if !(-64..320).contains(&pos.y()) {
            return None;
        }
        let key = block_key(dimension, pos);
        if !self.available(key) {
            return None;
        }
        if let Some(observed) = self.blocks.get(&(key, pos)) {
            return Some(*observed);
        }
        let chunk = self.ready.get(&key)?;
        Some(BlockObservation {
            key,
            generation: chunk.generation,
            revision: chunk.revision,
            pos,
            block: chunk.block(pos)?,
        })
    }
    /// Fixture-backed container lookup by exact reference. Real container
    /// records, generation validation and viewer leases belong to the
    /// container provider; this surface only lets a resolver capture the
    /// staged slots of a mined container.
    pub fn container(&self, reference: ContainerRef) -> Option<ContainerRecord> {
        self.world_container(Dimension::OVERWORLD, reference)
    }
    /// Internal simulation keeps the chunk dimension even when wire views cannot.
    pub fn world_container(
        &self,
        dimension: Dimension,
        reference: ContainerRef,
    ) -> Option<ContainerRecord> {
        let key = ChunkKey {
            dimension,
            pos: reference.chunk(),
        };
        if !self.available(key) {
            return None;
        }
        if let Some(chunk) = self.container_chunks.get(&key) {
            return chunk.record(key, reference);
        }
        if dimension == Dimension::OVERWORLD {
            self.containers.get(&reference).cloned()
        } else {
            None
        }
    }

    /// Ready records resolve the actual stored position, slot and generation.
    pub fn container_at(
        &self,
        dimension: Dimension,
        pos: domain::BlockPos,
        kind: domain::ContainerKind,
    ) -> Option<ContainerRecord> {
        let key = block_key(dimension, pos);
        if !self.available(key) {
            return None;
        }
        if let Some(chunk) = self.container_chunks.get(&key) {
            return chunk.at(key, pos, kind);
        }
        // Sparse fixtures retain their explicit historical first-slot convention.
        let reference = ContainerRef::try_new(key.pos, kind, 0, 1).ok()?;
        self.world_container(dimension, reference)
    }

    /// Fixed array enumeration is bounded independently of total loaded chunks.
    pub fn container_refs(&self, key: ChunkKey) -> Vec<ContainerRef> {
        if !self.available(key) {
            return Vec::new();
        }
        self.container_chunks
            .get(&key)
            .map(|chunk| chunk.references(key))
            .unwrap_or_default()
    }

    /// The context's complete net set is the sole viewer authority this tick.
    pub fn viewer(&self, session: SessionKey) -> Option<ViewLease> {
        self.viewers.get(&session).copied()
    }
    /// Immutable active slots in physical slot order. Fixed inactive generations
    /// stay private to the owner and survive empty active observations.
    pub fn drops(&self, key: ChunkKey) -> &[DropRecord] {
        if !self.available(key) {
            return &[];
        }
        self.drops.get(&key).map(DropState::records).unwrap_or(&[])
    }
    /// Serialization copies the physical integer cell, never its lossy numerical center.
    /// Fixed-slot iteration preserves the numerical read and allocates no per-key buffer.
    pub(crate) fn drop_publication_values(
        &self,
        key: ChunkKey,
    ) -> impl Iterator<Item = domain::ItemDrop> + '_ {
        self.drops
            .get(&key)
            .filter(|_| self.available(key))
            .into_iter()
            .flat_map(|owner| owner.slots.iter().enumerate())
            .filter_map(move |(index, slot)| {
                if !slot.active {
                    return None;
                }
                let id = domain::DropId::try_new(
                    i32::from(key.dimension.get()),
                    key.pos,
                    index as u8,
                    slot.generation,
                )
                .ok()?;
                let stack = domain::ItemStack::try_new(
                    slot.stack.item,
                    slot.stack.count,
                    slot.stack.durability,
                )
                .unwrap_or(domain::ItemStack::EMPTY);
                domain::ItemDrop::try_new(domain::ItemDropParts {
                    id,
                    block_index: slot.block_index,
                    stack,
                })
                .ok()
            })
    }
    /// Cumulative preview borrows the base and retains only successful chunk copies.
    pub(crate) fn drop_rehearsal(&self) -> DropRehearsal<'a> {
        DropRehearsal {
            acquisition: self.acquisition,
            drops: self.drops,
            ready: self.ready,
            pending: BTreeMap::new(),
        }
    }
    /// Rehearse the entire output on one fixed slot copy; commit must recheck it.
    pub fn check_drop_batch(&self, batch: &DropBatch) -> Result<(), RuleReject> {
        self.drop_rehearsal().try_insert(batch)
    }
    /// Immutable staged projectile records; providers cannot bypass compare-and-replace.
    pub fn projectiles(&self) -> &'a [ProjectileRecord] {
        self.projectiles
    }
    /// Ordered hit intents retained until the damage settlement phase.
    pub fn damage_intents(&self) -> &'a [DamageIntent] {
        self.damage_intents
    }
    pub fn actors(&self) -> &'a [ActorRecord] {
        self.actors
    }
    /// The single online-player roster every per-tick consumer counts: Active
    /// player actors in the live resident set, in physical slot order.
    /// Retirement removes the player's resident actor in the same call, so a
    /// retired session never appears here and the roster never exceeds the
    /// live session count.
    pub fn online_players(&self) -> impl Iterator<Item = &'a ActorRecord> + 'a {
        self.actors.iter().filter(|actor| {
            matches!(actor.key, ActorKey::Player(_)) && actor.lifecycle == ActorLifecycle::Active
        })
    }
    pub fn actor(&self, key: ActorKey) -> Option<&'a ActorRecord> {
        self.actors.iter().find(|actor| actor.key == key)
    }
    /// Provider-staged per-actor runtime record, if any. The motion provider
    /// is the single writer of the held-controls lane; every other lane
    /// belongs to its own provider and the serial reducer merges per field.
    pub fn runtime(&self, key: ActorKey) -> Option<&'a ActorRuntime> {
        self.runtimes.get(&key)
    }
    /// Provider-staged mining progress of one actor, if any. The mining
    /// provider is the single writer through the `Mining` effect; progress is
    /// transient tick state and never a save record.
    pub fn mining(&self, key: ActorKey) -> Option<&'a MiningProgress> {
        self.mining.get(&key)
    }
    /// Pre-motion pose snapshotted at construction, if this actor was loaded
    /// then. Motion providers overwrite the live record in place, so only
    /// this snapshot names the step-start pose a post-step pass may compare
    /// against.
    pub fn pre_step_motion(&self, key: ActorKey) -> Option<MotionState> {
        self.pre_step.get(&key).copied()
    }
    pub fn environment(&self) -> Option<&'a EnvironmentState> {
        self.environment
    }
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

/// Bound independent private producer vectors before rehearsal or journal capture.
fn check_effect_work(effect: &RuleEffect) -> Result<(), RuleReject> {
    let rejection = RuleReject::ResourceFull(Resource::RuleEffects);
    let parts = match effect {
        RuleEffect::Compound(parts) if parts.len() <= EFFECT_BUDGET => parts.as_slice(),
        RuleEffect::Compound(_) => return Err(rejection),
        _ => std::slice::from_ref(effect),
    };
    let mut totals = [0usize; 3];
    for part in parts {
        if matches!(part, RuleEffect::Compound(_)) {
            return Err(rejection);
        }
        if let RuleEffect::Blocks(txn) = part {
            let lengths = [
                txn.writes.len(),
                txn.containers.len(),
                txn.read_basis.as_ref().map_or(0, |basis| basis.cells.len()),
            ];
            for (total, length) in totals.iter_mut().zip(lengths) {
                *total = total
                    .checked_add(length)
                    .filter(|sum| *sum <= EFFECT_BUDGET)
                    .ok_or(rejection)?;
            }
        }
    }
    Ok(())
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
    /// Collects the automatic source owner facts over this context's read
    /// view plus the reducer's moved local books and the authority's real
    /// source session radii.
    pub(crate) fn source_inputs(
        &self,
        players: &SourcePlayerBook,
        companions: &SourceCompanionBook,
    ) -> Result<SourceInputs, ServerError> {
        let view = self.read();
        SourceInputs::collect(
            &view,
            players,
            companions,
            |session| self.authority.source_session_radius(session),
            self.authority.trusted_observer_view_facts(),
        )
    }

    /// Whether staged acquisition completions wait for the Acquire row.
    pub(crate) fn source_staged_present(&self) -> bool {
        self.authority.acquisition.has_staged()
    }

    /// Current live record facts for one chunk key, if any.
    pub(crate) fn source_chunk_facts(&self, key: ChunkKey) -> Option<LiveChunkFacts> {
        self.authority.acquisition.facts(key)
    }

    /// Replaces the authority's whole want set atomically through the
    /// existing replacement contract.
    pub(crate) fn replace_source_chunk_wants(
        &mut self,
        wants: BTreeSet<ChunkKey>,
    ) -> Result<(), ServerError> {
        self.authority.replace_chunk_wants(wants)
    }

    /// Sets this tick's completion override union; only the source goals
    /// call it, and only when staged completions exist.
    pub(crate) fn set_source_completion_wants(&mut self, wants: BTreeSet<ChunkKey>) {
        self.source_completion_wants = Some(wants);
    }

    /// Takes this tick's freshly missing generation keys.
    pub(crate) fn take_source_generation_keys(&mut self) -> Vec<ChunkKey> {
        std::mem::take(&mut self.source_generation_keys)
    }

    /// Consumes at most sixteen prepared owners at the existing Acquire row.
    pub(crate) fn apply_live_acquisition(&mut self) -> PhaseReport {
        let events = self.authority.acquisition.drain();
        #[cfg(test)]
        let observed_key = events.first().map(|e| match e {
            AcquiredChunkEvent::Load { key, .. } | AcquiredChunkEvent::Generated { key, .. } => {
                *key
            }
        });
        #[cfg(test)]
        let before = observed_key.is_some_and(|key| self.read().ready_chunk(key));
        let mut report = PhaseReport {
            examined: events.len(),
            applied: 0,
            rejected: 0,
            carried: 0,
        };
        // The source override is taken once: it adjusts only the completion
        // records' wanted bits, never the whole want set.
        let completion_wants = self.source_completion_wants.take();
        for event in events {
            if !self.authority.acquisition.settle(&event) {
                report.rejected += 1;
                continue;
            }
            let (key, result) = match event {
                AcquiredChunkEvent::Load { key, result, .. } => (key, result),
                AcquiredChunkEvent::Generated { key, result, .. } => (key, result.map(Some)),
            };
            if let Some(union) = &completion_wants {
                self.authority
                    .acquisition
                    .completion_wanted(key, union.contains(&key));
            }
            match result {
                Ok(None) => {
                    self.authority.acquisition.missing(key);
                    report.applied += 1;
                    // A wanted missing load under the source override is the
                    // generation lane's fresh candidate; manual missing keeps
                    // its existing behavior with no queued generation.
                    if completion_wants
                        .as_ref()
                        .is_some_and(|union| union.contains(&key))
                        && self.source_generation_keys.len() < SOURCE_GENERATION_KEYS_MAX
                    {
                        self.source_generation_keys.push(key);
                    }
                }
                Ok(Some(prepared)) => {
                    let (ready, drops, containers, persisted, rewrite, recovered) =
                        prepared.into_live_parts();
                    self.authority.acquisition.installed(
                        key,
                        ready.revision,
                        persisted,
                        rewrite,
                        recovered,
                        ready.payload_estimate(),
                    );
                    self.ready.insert(key, ready);
                    self.drops.insert(key, drops);
                    self.container_chunks.insert(key, containers);
                    report.applied += 1;
                }
                Err(error) => {
                    self.authority.acquisition.failed(key, error);
                    report.rejected += 1;
                }
            }
        }
        #[cfg(test)]
        if let Some(key) = observed_key {
            ACQUIRE_AVAILABILITY
                .with(|value| value.set(Some((key, before, self.read().ready_chunk(key)))));
        }
        report
    }

    /// Installs already validated compact data; preparation belongs off the tick.
    pub fn preload_ready_chunk(&mut self, chunk: ReadyChunk) {
        // Fixture replacement drops only this chunk's sparse owner off tick.
        self.blocks.take_chunk(chunk.key);
        self.changed.retain(|(key, _), _| *key != chunk.key);
        self.dirty_chunks.remove(&chunk.key);
        self.drops.insert(
            chunk.key,
            DropState::new(
                chunk.key,
                chunk
                    .drop_slots()
                    .try_into()
                    .expect("Ready chunks own exactly 32 drop slots"),
            ),
        );
        self.container_chunks
            .insert(chunk.key, chunk.container_state());
        self.ready.insert(chunk.key, chunk);
    }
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

    /// Production tick context. The serial reducer owns the only call; the
    /// frozen tick inputs (mailbox batch, companion feed, environment
    /// snapshot) arrive through the narrow ports below, never through this
    /// constructor.
    pub(crate) fn for_tick(authority: &'a mut AuthorityState, budget: TickBudget) -> Self {
        let mut context = Self::from_parts(authority, budget);
        // The exclusive authority borrow prevents observers from reading an
        // incomplete resident set while providers own and mutate these maps.
        let residents = std::mem::take(&mut context.authority.residents);
        context.authority.tick_running = true;
        // Promote pending trusted-observer centers at the tick boundary (Go Step).
        context.authority.apply_trusted_observer_centers();
        #[cfg(test)]
        crate::core::source_player_restore::SETTLED_FOOTPRINTS
            .with(|seen| seen.borrow_mut().clear());
        context.resident_loan = Some(residents.sleep_record.is_some());
        context.actors = residents.actors;
        context.player_slots = residents.player_slots;
        context.runtimes = residents.runtimes;
        context.inventories = residents.inventories;
        context.mining = residents.mining;
        context.projectiles = residents.projectiles;
        context.environment = residents.environment;
        context.sleeping = residents.sleeping;
        context.blocks = residents.blocks;
        context.ready = residents.ready;
        context.drops = residents.drops;
        context.containers = residents.containers;
        context.container_chunks = residents.container_chunks;
        context.dirty_chunks = residents.dirty_chunks;
        if let Some(record) = residents.sleep_record {
            context.sleep_record = record;
        }
        for actor in &context.actors {
            context.pre_step.insert(actor.key, actor.motion);
        }
        context
    }

    /// Freezes the tick-start climate snapshot every provider consumes.
    /// Metadata seeds the first snapshot; later ticks retain committed climate
    /// progression and sleep display offsets. Only the executing tick
    /// refreshes at this boundary, before any provider runs; committed
    /// checked tunables survive the freeze and the metadata fallback alone
    /// seeds source defaults. The providers share that frozen record without
    /// durability reads.
    pub(crate) fn freeze_environment(&mut self, tick: u64) {
        let mut frozen = self.environment.clone().unwrap_or_else(|| {
            self.authority
                .initial_environment(RuleTunables::source_defaults())
        });
        frozen.next_tick = tick;
        self.environment = Some(frozen);
    }

    pub fn from_fixture(
        authority: &'a mut AuthorityState,
        initial: &FixtureState,
        budget: TickBudget,
    ) -> Self {
        let mut context = Self::from_parts(authority, budget);
        context.world = Some(initial.world);
        for (key, generation, revision, chunk) in &initial.chunks {
            context.preload_ready_chunk(
                ReadyChunk::try_new(*key, *generation, *revision, chunk.clone())
                    .expect("fixture chunks must satisfy the storage contract"),
            );
        }
        for record in &initial.containers {
            context.preload_container(record.clone());
        }
        for record in &initial.drops {
            context.preload_drop(record.clone());
        }
        context.actors = initial.actors.clone();
        context.projectiles = initial.projectiles.clone();
        context.runtimes.extend(
            initial
                .runtime
                .iter()
                .cloned()
                .map(|record| (record.key, record)),
        );
        // The fixture's initial actors are the pre-motion poses, so the
        // snapshot taken here is pre-step by the same construction rule.
        for actor in &context.actors {
            context.pre_step.insert(actor.key, actor.motion);
        }
        context
            .inventories
            .extend(initial.inventories.iter().cloned());
        context
    }

    fn from_parts(authority: &'a mut AuthorityState, budget: TickBudget) -> Self {
        let viewers = authority.views.clone();
        Self {
            authority,
            resident_loan: None,
            sleep_record_touched: false,
            dirty_chunks: BTreeSet::new(),
            inventories: BTreeMap::new(),
            blocks: ChunkBlockObservations::new(),
            changed: BTreeMap::new(),
            ready: BTreeMap::new(),
            containers: BTreeMap::new(),
            container_chunks: BTreeMap::new(),
            viewers,
            drops: BTreeMap::new(),
            world: None,
            commands: Vec::new(),
            companions: Vec::new(),
            interactions: Vec::new(),
            actors: Vec::new(),
            player_slots: BTreeMap::new(),
            runtimes: BTreeMap::new(),
            mining: BTreeMap::new(),
            environment: None,
            sleep_record: SleepState::try_new(Vec::new(), 0, None)
                .expect("an empty sleep record satisfies the bed ceiling"),
            sleeping: BTreeSet::new(),
            budget,
            spent_commands: 0,
            spent_fluid: [0, 0],
            spent_rescan: [0, 0],
            spent_farmland_checks: 0,
            spent_farmland_reads: 0,
            spent_effects: 0,
            spent_snapshot_chunks: 0,
            spent_snapshot_bytes: 0,
            events: Vec::new(),
            command_rejections: None,
            projectiles: Vec::new(),
            damage_intents: Vec::new(),
            deferred: DeferredCommands::default(),
            resync_lane: Vec::new(),
            source_publication_inputs: None,
            quiet_passive_removals: BTreeSet::new(),
            passive_snow_owned: [None; PASSIVE_SNOW_OWNED_SLOTS],
            charges: Vec::new(),
            suppressed_mining: BTreeSet::new(),
            pre_step: BTreeMap::new(),
            inventory_publication_dirty: BTreeSet::new(),
            crafting_publication_dirty: BTreeSet::new(),
            source_completion_wants: None,
            source_generation_keys: Vec::new(),
        }
    }

    pub fn preload_inventory(&mut self, actor: ActorKey, record: InventoryRecord) {
        self.inventories.insert(actor, record);
    }

    /// Seeds a sparse-only fixture. Complete Ready fixtures use their compact
    /// chunk input so cell setup cannot bypass the derived height cache.
    pub fn preload_block(&mut self, observed: BlockObservation) {
        assert!(
            !self.ready.contains_key(&observed.key),
            "sparse fixture cells cannot override Ready chunks"
        );
        self.drops
            .entry(observed.key)
            .or_insert_with(|| DropState::new(observed.key, [Default::default(); 32]));
        self.blocks.insert((observed.key, observed.pos), observed);
    }

    /// Snapshots only committed changed cells; support passes each take their
    /// own snapshot so their writes cannot recursively extend that pass.
    pub fn changed_blocks(&self) -> Vec<BlockObservation> {
        self.changed.values().copied().collect()
    }

    /// Records one provider resync request from the command intake.
    pub(crate) fn record_resync(&mut self, entry: (SessionKey, Dimension, domain::ChunkPos)) {
        self.resync_lane.push(entry);
    }

    /// Records one quiet passive removal after the movement rule's fall-out
    /// termination stages successfully. Only that branch calls this; death
    /// settlement leaves the lane untouched so its removals keep the died
    /// reason. The marker is tick-local: the outcome capture drains it and
    /// the context owns no cross-tick retention.
    pub(crate) fn record_passive_quiet_removal(&mut self, id: PassiveId) {
        self.quiet_passive_removals.insert(id);
    }

    /// Records one resident passive as owned by the retained Snow book for
    /// this tick's legacy collection exclusion. A deduplicated id is a no-op;
    /// a full lane refuses instead of dropping the resident silently.
    pub(crate) fn record_passive_snow_owned(&mut self, id: PassiveId) -> Result<(), ServerError> {
        if self
            .passive_snow_owned
            .iter()
            .any(|slot| slot.is_some_and(|held| held == id))
        {
            return Ok(());
        }
        let Some(free) = self
            .passive_snow_owned
            .iter_mut()
            .find(|slot| slot.is_none())
        else {
            return Err(ServerError::Internal {
                invariant: "passive snow ownership capacity",
            });
        };
        *free = Some(id);
        Ok(())
    }

    /// Whether the retained passive Snow producer owns this identity this
    /// tick; the legacy collector skips exactly these residents.
    pub(crate) fn passive_snow_owned(&self, id: PassiveId) -> bool {
        self.passive_snow_owned
            .iter()
            .any(|slot| slot.is_some_and(|held| held == id))
    }

    /// Captures the publication projection's tick inputs before the carried
    /// commit: block batches grouped per Ready chunk whose revision advances
    /// this tick, plus the dispatch resync lane. The base revision is the
    /// pre-commit committed revision and the new one includes this tick's
    /// accepted work, exactly the transition the commit finalizes. A chunk
    /// whose physical slots advanced without block changes emits one empty
    /// barrier, preserving the next block delta's contiguous revision base.
    /// Counter-only drop aging stays outside the dirty key index.
    pub(crate) fn capture_publication_outcome(&mut self) -> TickOutcome {
        let mut batches: BTreeMap<ChunkKey, Vec<BlockChange>> = BTreeMap::new();
        for observed in self.changed_blocks() {
            // Unregistered fixture cells cannot cross the checked boundary;
            // skipping the cell keeps the tick alive while the batch stays a
            // prefix of the committed work.
            if let Ok(change) = BlockChange::try_new(observed.pos, observed.block) {
                batches.entry(observed.key).or_default().push(change);
            }
        }
        // The same accepted dirty index covers blocks, drops and containers.
        for key in &self.dirty_chunks {
            batches.entry(*key).or_default();
        }
        let mut block_batches = Vec::with_capacity(batches.len());
        for (key, changes) in batches {
            let Some(chunk) = self.ready.get(&key) else {
                continue;
            };
            let slots_dirty = self.drops.get(&key).is_some_and(|state| state.dirty)
                || self
                    .container_chunks
                    .get(&key)
                    .is_some_and(|state| state.dirty);
            let base = chunk.revision;
            let new = chunk.pending_revision(slots_dirty);
            if new == base {
                continue;
            }
            block_batches.push((key, base, new, changes));
        }
        TickOutcome {
            source_inputs: self.source_publication_inputs.take(),
            block_batches,
            resyncs: std::mem::take(&mut self.resync_lane),
            quiet_passive_removals: std::mem::take(&mut self.quiet_passive_removals),
            inventory_dirty: std::mem::take(&mut self.inventory_publication_dirty),
            crafting_dirty: std::mem::take(&mut self.crafting_publication_dirty),
        }
    }

    /// The serial reducer supplies one mid-tick capture, never settled replacement facts.
    pub(crate) fn retain_publication_inputs(&mut self, inputs: SourceInputs) {
        self.source_publication_inputs = Some(inputs);
    }

    /// Records accepted inventory intent only after successful owner settlement.
    /// Equal final records still publish after accepted swaps or exchanges; a
    /// refusal or arbitrary session cannot manufacture owner publication.
    pub(crate) fn record_inventory_publication_dirty(&mut self, session: SessionKey) {
        self.inventory_publication_dirty.insert(session);
    }

    /// Records one session's accepted crafting-command publication intent.
    /// An accepted crafting move or take settles into the owner inventory
    /// record and the private grid, so this marks both lanes at once; only
    /// the crafting command provider calls it, after its whole-record patch
    /// staged.
    pub(crate) fn record_crafting_command_publication_dirty(&mut self, session: SessionKey) {
        self.record_inventory_publication_dirty(session);
        self.record_crafting_publication_dirty(session);
    }

    /// Marks a successfully opened grid without dirtying the inventory wire lane.
    pub(crate) fn record_crafting_publication_dirty(&mut self, session: SessionKey) {
        self.crafting_publication_dirty.insert(session);
    }

    /// Stages one container record for fixture-driven resolver preflight,
    /// replacing any earlier record with the same reference. Production
    /// container commits stage container deltas through the container
    /// staging arm instead; this entry point stays test setup only.
    pub fn preload_container(&mut self, record: ContainerRecord) {
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: record.reference.chunk(),
        };
        if let Some(chunk) = self.container_chunks.get(&key) {
            assert_eq!(
                chunk.record(key, record.reference).as_ref(),
                Some(&record),
                "fixture record cannot override Ready container slots"
            );
        } else {
            self.containers.insert(record.reference, record);
        }
    }

    /// Stages one occupied drop slot for fixture-driven capacity preflight,
    /// filed under the chunk its drop identity names. A drop identity naming
    /// a dimension outside the supported pair has no chunk key and is
    /// ignored rather than silently re-homed.
    pub fn preload_drop(&mut self, record: DropRecord) {
        if let Some(dimension) = u8::try_from(record.id.dimension())
            .ok()
            .and_then(|raw| Dimension::new(raw).ok())
        {
            let key = ChunkKey {
                dimension,
                pos: record.id.chunk(),
            };
            self.drops
                .entry(key)
                .or_insert_with(|| DropState::new(key, [Default::default(); 32]))
                .seed(key, record)
                .expect("fixture drop must have a unique valid slot");
        }
    }

    /// Stages one mining progress record for fixture-driven progression,
    /// replacing any earlier record for the same actor. Progress is transient
    /// tick state owned by the mining provider; it never reaches a save.
    pub fn preload_mining(&mut self, progress: MiningProgress) {
        self.mining.insert(progress.actor, progress);
    }

    /// Stages one companion action envelope for fixture-driven intent reads,
    /// appended in arrival order. Intake validation and admission stay with
    /// the companion ingress owner; the tick reducer owns queue ordering.
    pub fn preload_companion_action(&mut self, action: CompanionActionEnvelope) {
        self.companions.push(action);
    }

    /// Production companion feed. The serial reducer pushes exactly the
    /// drained intake queue in drain order, so admission and bounds stay with
    /// the ingress owner and this mirrors the fixture preload with no second
    /// bound of its own.
    pub fn push_companion_action(&mut self, action: CompanionActionEnvelope) {
        self.companions.push(action);
    }

    /// Drops only the given companion's queued action envelopes after its
    /// activation; every other identity's order and content stay untouched.
    pub(crate) fn discard_source_companion_actions(&mut self, id: CompanionId) {
        self.companions
            .retain(|envelope| envelope.companion_id != id);
    }

    pub fn read(&self) -> AuthorityReadView<'_> {
        AuthorityReadView {
            acquisition: self
                .authority
                .acquisition
                .enabled()
                .then_some(&self.authority.acquisition),
            tick: self.authority.next_tick,
            world: self.world,
            commands: &self.commands,
            companions: &self.companions,
            interactions: &self.interactions,
            inventories: &self.inventories,
            blocks: &self.blocks,
            ready: &self.ready,
            actors: &self.actors,
            runtimes: &self.runtimes,
            mining: &self.mining,
            pre_step: &self.pre_step,
            environment: self.environment.as_ref(),
            containers: &self.containers,
            container_chunks: &self.container_chunks,
            viewers: &self.viewers,
            drops: &self.drops,
            projectiles: &self.projectiles,
            damage_intents: &self.damage_intents,
            metadata: &self.authority.metadata,
            observation_trace: None,
        }
    }

    /// Returns the complete net set for the reducer's full replacement commit.
    pub fn viewer_leases(&self) -> BTreeMap<SessionKey, ViewLease> {
        self.viewers.clone()
    }

    /// Clones and finalizes a detached replay or harness observation.
    /// Production uses `commit_carried` to return ownership without a census.
    pub fn resident_snapshot(&self) -> ResidentTickState {
        let mut ready = self.ready.clone();
        let mut drops = self.drops.clone();
        let mut container_chunks = self.container_chunks.clone();
        // Commit revision metadata once without expanding compact storage.
        // Reset markers on the carried copies so a no-op next tick stays clean.
        for (key, chunk) in &mut ready {
            chunk.finish_tick(
                drops.get(key).is_some_and(|state| state.dirty)
                    || container_chunks.get(key).is_some_and(|state| state.dirty),
            );
            if let Some(state) = drops.get_mut(key) {
                state.dirty = false;
            }
            if let Some(state) = container_chunks.get_mut(key) {
                state.finish_tick(chunk.revision);
            }
        }
        ResidentTickState {
            actors: self.actors.clone(),
            player_slots: self.player_slots.clone(),
            runtimes: self.runtimes.clone(),
            inventories: self.inventories.clone(),
            mining: self.mining.clone(),
            projectiles: self.projectiles.clone(),
            environment: self.environment.clone(),
            sleep_record: Some(self.sleep_record.clone()),
            sleeping: self.sleeping.clone(),
            blocks: self.blocks.clone(),
            ready,
            drops,
            containers: self.containers.clone(),
            container_chunks,
            dirty_chunks: BTreeSet::new(),
        }
    }

    /// Finalizes only accepted dirty keys before returning the exclusive loan.
    /// Explicit commit preserves the reducer's successful Some sleep record.
    pub(crate) fn commit_carried(&mut self) {
        if self.resident_loan.is_none() {
            return;
        }
        for key in &self.dirty_chunks {
            let Some(chunk) = self.ready.get_mut(key) else {
                continue;
            };
            chunk.finish_tick(
                self.drops.get(key).is_some_and(|state| state.dirty)
                    || self
                        .container_chunks
                        .get(key)
                        .is_some_and(|state| state.dirty),
            );
            if let Some(state) = self.drops.get_mut(key) {
                state.dirty = false;
            }
            if let Some(state) = self.container_chunks.get_mut(key) {
                state.finish_tick(chunk.revision);
            }
        }
        for key in &self.dirty_chunks {
            if let Some(chunk) = self.ready.get(key) {
                self.authority.acquisition.committed(
                    *key,
                    chunk.generation,
                    chunk.revision,
                    chunk.payload_estimate(),
                );
            }
        }
        self.dirty_chunks.clear();
        self.return_carried(true);
    }

    /// Ownership recovery performs no finalization or provider work. Accepted
    /// writes and dirty identity survive abandonment for a later successful tick.
    fn return_carried(&mut self, committed: bool) {
        let Some(original_sleep) = self.resident_loan.take() else {
            return;
        };
        let sleep_record = if committed || original_sleep || self.sleep_record_touched {
            Some(std::mem::replace(
                &mut self.sleep_record,
                SleepState {
                    beds: Vec::new(),
                    day_phase_offset: 0,
                    pending_offset: None,
                },
            ))
        } else {
            None
        };
        self.authority.residents = ResidentTickState {
            actors: std::mem::take(&mut self.actors),
            player_slots: std::mem::take(&mut self.player_slots),
            runtimes: std::mem::take(&mut self.runtimes),
            inventories: std::mem::take(&mut self.inventories),
            mining: std::mem::take(&mut self.mining),
            projectiles: std::mem::take(&mut self.projectiles),
            environment: std::mem::take(&mut self.environment),
            sleeping: std::mem::take(&mut self.sleeping),
            blocks: std::mem::take(&mut self.blocks),
            ready: std::mem::take(&mut self.ready),
            drops: std::mem::take(&mut self.drops),
            containers: std::mem::take(&mut self.containers),
            container_chunks: std::mem::take(&mut self.container_chunks),
            dirty_chunks: std::mem::take(&mut self.dirty_chunks),
            sleep_record,
        };
    }

    /// Settles only late action scalars through the indexed source player owners.
    /// All qualification and arithmetic precede writes; foreign receipts retain order.
    pub(crate) fn settle_source_player_action_costs(
        &mut self,
        session: SessionKey,
    ) -> Result<PhaseReport, ServerError> {
        let mut report = PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0,
        };
        if let Some(error) = self.authority.tick_failure {
            return Err(error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Ok(report);
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_action_costs",
        };
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        if actor.lifecycle != ActorLifecycle::Active {
            return Ok(report);
        }
        // Reject a corrupt lane before scanning, including foreign-only work.
        if self.charges.len() > 4096 {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: 4096,
                observed: self.charges.len(),
            });
        }
        if !self.charges.iter().any(|(owner, _)| *owner == key) {
            return Ok(report);
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key || !matches!(runtime.aux, ActorAux::Player { .. }) {
            return Err(invalid);
        }
        if runtime.reset {
            return Ok(report);
        }
        let threshold = self
            .environment
            .as_ref()
            .ok_or(ServerError::Internal {
                invariant: "tick environment snapshot",
            })?
            .tunables
            .exhaustion_threshold_milli();
        // Match survival's compatibility narrowing before the shared wide loop.
        let mut hunger = actor.survival.hunger();
        let mut saturation = runtime.saturation_milli.min(u32::from(u16::MAX)) as u16;
        let mut exhaustion = runtime.exhaustion_milli.min(u32::from(u16::MAX)) as u16;
        for (_, kind) in self.charges.iter().filter(|(owner, _)| *owner == key) {
            (hunger, saturation, exhaustion) = crate::rules::player_survival::exhausted_state(
                hunger,
                saturation,
                exhaustion,
                crate::rules::player_survival::charge_milli(*kind),
                threshold,
            );
            report.examined += 1;
        }
        let survival = domain::SurvivalState::try_new(domain::SurvivalStateParts {
            health: actor.survival.health(),
            hunger,
            oxygen: actor.survival.oxygen(),
            saturation_zero: saturation == 0,
            armor_points: actor.survival.armor_points(),
        })
        .map_err(|_| ServerError::Internal {
            invariant: "source player action cost survival",
        })?;
        // No fallible work remains: the checked indexed pair stays exclusively borrowed.
        let actor = &mut self.actors[slot];
        let ActorBody::Player(body) = &mut actor.body else {
            unreachable!("checked player body")
        };
        body.hunger = hunger;
        body.saturation_milli = saturation;
        body.exhaustion_milli = exhaustion;
        actor.survival = survival;
        let runtime = self.runtimes.get_mut(&key).expect("checked player runtime");
        runtime.saturation_milli = u32::from(saturation);
        runtime.exhaustion_milli = u32::from(exhaustion);
        self.charges.retain(|(owner, _)| *owner != key);
        report.applied = report.examined;
        Ok(report)
    }

    /// Recovers one indexed Active source player before native motion.
    /// Geometry retains bounded read-trace bookkeeping; restart belongs to the book owner.
    pub(crate) fn recover_source_player(
        &mut self,
        session: SessionKey,
        restore: &super::pending_restore::PendingRestore,
    ) -> Result<Option<Dimension>, ServerError> {
        if let Some(error) = &self.authority.tick_failure {
            return Err(*error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_reset",
        };
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Err(invalid);
        }
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        // Earlier legacy death may have settled this originally Active roster entry.
        if actor.lifecycle != ActorLifecycle::Active {
            return Ok(None);
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key || !matches!(runtime.aux, ActorAux::Player { .. }) {
            return Err(invalid);
        }
        restore.player_reset_anchor()?;
        let dimension = actor.dimension;
        let original = actor.motion;
        let position = original.position().get();
        if position[1] < -80.0 {
            self.begin_source_player_reset(session, restore)?;
            return Ok(Some(dimension));
        }
        let space = super::actor_placement::body_space(&self.read(), dimension, position)?;
        if !space.ready {
            self.begin_source_player_reset(session, restore)?;
            return Ok(Some(dimension));
        }
        if space.free {
            return Ok(None);
        }
        for step in 1..=16 {
            // Every lift starts at the original pose, preserving source float arithmetic.
            let mut candidate = position;
            candidate[1] = position[1] + (step as f32) / 16.0;
            let space = super::actor_placement::body_space(&self.read(), dimension, candidate)?;
            if !space.ready {
                self.begin_source_player_reset(session, restore)?;
                return Ok(Some(dimension));
            }
            if space.free {
                let position =
                    domain::FiniteVec3::try_new(candidate).map_err(|_| ServerError::Internal {
                        invariant: "source player recovery",
                    })?;
                let pre_step = self.pre_step.get_mut(&key).ok_or(ServerError::Internal {
                    invariant: "source player recovery",
                })?;
                let lifted = MotionState::new(domain::MotionStateParts {
                    position,
                    velocity: original.velocity(),
                    on_ground: original.on_ground(),
                });
                // Rebase the existing owner so swimming never charges recovery displacement.
                self.actors[slot].motion = lifted;
                *pre_step = lifted;
                return Ok(None);
            }
        }
        self.begin_source_player_reset(session, restore)?;
        Ok(Some(dimension))
    }

    /// Borrows the original landing-edge certificate before later death can replace the pose.
    /// Qualification and geometry read no world owners and mutate no context state.
    pub(crate) fn capture_source_player_trample(
        &self,
        session: SessionKey,
    ) -> Result<Option<(Dimension, [domain::BlockPos; 4], usize)>, ServerError> {
        if let Some(error) = self.authority.tick_failure {
            return Err(error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Ok(None);
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_trample",
        };
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        if actor.lifecycle != ActorLifecycle::Active || !actor.motion.on_ground() {
            return Ok(None);
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key || !matches!(runtime.aux, ActorAux::Player { .. }) {
            return Err(invalid);
        }
        if runtime.reset {
            return Ok(None);
        }
        let Some(pre_step) = self.pre_step.get(&key) else {
            return Ok(None);
        };
        if pre_step.on_ground() {
            return Ok(None);
        }
        let dimension = actor.dimension;
        let position = actor.motion.position().get();
        let (cells, len) = super::actor_placement::trample_cells(position)?;
        Ok((len != 0).then_some((dimension, cells, len)))
    }

    /// Copies grounded source motion before Safe and death without reading world owners.
    // Keep the private copied-motion tuple at this single producer boundary.
    #[allow(clippy::type_complexity)]
    pub(crate) fn capture_source_player_snow(
        &self,
        session: SessionKey,
    ) -> Result<Option<(Dimension, [f32; 3], [f32; 3])>, ServerError> {
        if let Some(error) = self.authority.tick_failure {
            return Err(error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Ok(None);
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_snow",
        };
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        if actor.lifecycle != ActorLifecycle::Active || !actor.motion.on_ground() {
            return Ok(None);
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key || !matches!(runtime.aux, ActorAux::Player { .. }) {
            return Err(invalid);
        }
        if runtime.reset {
            return Ok(None);
        }
        let Some(pre_step) = self.pre_step.get(&key) else {
            return Ok(None);
        };
        let dimension = actor.dimension;
        let position = actor.motion.position().get();
        Ok(Some((dimension, pre_step.position().get(), position)))
    }

    /// Updates only the indexed player's heap-free Safe value after ordinary native motion.
    /// Refusal preserves every owner, and an earlier player's accepted write survives abandonment.
    pub(crate) fn checkpoint_source_player_safe(
        &mut self,
        session: SessionKey,
    ) -> Result<(), ServerError> {
        if let Some(error) = self.authority.tick_failure {
            return Err(error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Ok(());
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_safe",
        };
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        if actor.lifecycle != ActorLifecycle::Active || !actor.motion.on_ground() {
            return Ok(());
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key || !matches!(runtime.aux, ActorAux::Player { .. }) {
            return Err(invalid);
        }
        if runtime.reset {
            return Ok(());
        }
        let dimension = actor.dimension;
        let position = actor.motion.position().get();
        if !super::actor_placement::safe_location(&self.read(), dimension, position)? {
            return Ok(());
        }
        let ActorBody::Player(body) = &mut self.actors[slot].body else {
            return Err(invalid);
        };
        body.safe = Some(storage::PlayerLocation {
            dimension: i32::from(dimension.get()),
            position,
        });
        Ok(())
    }

    /// Identifies source sessions whose death routing belongs to the serial consumer.
    pub(crate) fn source_player_death_deferred(&self, session: SessionKey) -> bool {
        self.authority.source_player_radius.is_some() && self.source_player_session_active(session)
    }

    /// Prepares one indexed death and returns fixed data for the caller's retained scan.
    /// The Ready guard bounds rehearsal; staging precedes fixed mapping and own cleanup.
    pub(crate) fn settle_source_player_death(
        &mut self,
        session: SessionKey,
        restore: &super::pending_restore::PendingRestore,
    ) -> Result<Option<super::source_player_death::SourceDeathReset>, ServerError> {
        if let Some(error) = self.authority.tick_failure {
            return Err(error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_reset",
        };
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Err(invalid);
        }
        let slot = *self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get(slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        if actor.lifecycle != ActorLifecycle::Active || actor.survival.health() > 0 {
            return Ok(None);
        }
        if !matches!(actor.body, ActorBody::Player(_)) {
            return Err(invalid);
        }
        let runtime = self.runtimes.get(&key).ok_or(invalid)?;
        if runtime.key != key {
            return Err(invalid);
        }
        let ActorAux::Player { respawn, .. } = runtime.aux else {
            return Err(invalid);
        };
        restore.player_reset_anchor()?;
        let refusal = ServerError::Internal {
            invariant: "source player death",
        };
        let before = *self.inventories.get(&key).ok_or(refusal)?;
        let pickup_delay = self
            .environment
            .as_ref()
            .ok_or(refusal)?
            .tunables
            .player_drop_pickup_delay_ticks();
        let dimension = actor.dimension;
        let position = actor.motion.position().get();
        if self.ready.len() > super::acquisition::MAX_MANAGED {
            return Err(ServerError::Capacity {
                resource: Resource::ResidentChunks,
                limit: super::acquisition::MAX_MANAGED,
                observed: self.ready.len(),
            });
        }
        let view = self.read();
        let prepared = super::source_player_death::prepare_inventory(
            &view,
            key,
            dimension,
            position,
            pickup_delay,
            before,
        )?;
        let bed = super::source_player_death::prepare_bed(&view, dimension, respawn)?;
        let survival = domain::SurvivalState::try_new(domain::SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: crate::rules::inventory::armor_points(&prepared.after.armor),
        })
        .map_err(|_| refusal)?;
        let staging = ServerError::Internal {
            invariant: "source player death staging",
        };
        let patch = InventoryPatch::try_new(key, before, prepared.after).map_err(|_| staging)?;
        let mut effects = Vec::with_capacity(1 + prepared.drops.len());
        effects.push(RuleEffect::Inventory(patch));
        effects.extend(prepared.drops);
        self.stage(RuleEffect::Compound(effects))
            .map_err(|_| staging)?;

        self.actors[slot].survival = survival;
        let runtime = self.runtimes.get_mut(&key).ok_or(refusal)?;
        runtime.saturation_milli = 5000;
        runtime.exhaustion_milli = 0;
        runtime.since_damage_ticks = 0;
        runtime.starvation_ticks = 0;
        if let ActorAux::Player { respawn, .. } = &mut runtime.aux {
            *respawn = bed.respawn;
        }
        // Keep the other actors' receipt order and the existing bounded allocation.
        self.charges.retain(|(charged, _)| *charged != key);
        if let Err(error) = self.begin_source_player_reset(session, restore) {
            return Err(self.authority.fail_tick(error));
        }
        Ok(Some(super::source_player_death::SourceDeathReset {
            dimension,
            candidate: bed.candidate,
        }))
    }

    /// Resets a live source player in place; the caller selects its completed scan.
    /// Refusals precede mutation, and earned receipts stay with their settlement owner.
    /// Keyed lookups and removals are logarithmic; resident maps may retain history.
    pub(crate) fn begin_source_player_reset(
        &mut self,
        session: SessionKey,
        restore: &super::pending_restore::PendingRestore,
    ) -> Result<(), ServerError> {
        if let Some(error) = &self.authority.tick_failure {
            return Err(*error);
        }
        if self.authority.phase == ServerPhase::Closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        let invalid = ServerError::InvalidInput {
            field: "source_player_reset",
        };
        if self.authority.source_player_radius.is_none()
            || !self.source_player_session_active(session)
        {
            return Err(invalid);
        }
        let slot = self.player_slots.get(&session).ok_or(invalid)?;
        let actor = self.actors.get_mut(*slot).ok_or(invalid)?;
        let key = ActorKey::Player(session);
        if actor.key != key {
            return Err(invalid);
        }
        let runtime = self.runtimes.get_mut(&key).ok_or(invalid)?;
        super::source_player_reset::begin_reset(actor, runtime, restore)?;

        // Cleanup cannot refuse after mapping, and leaves durable sleep/view owners intact.
        self.mining.remove(&key);
        self.sleeping.remove(&session);
        self.suppressed_mining.remove(&key);
        Ok(())
    }

    pub(crate) fn source_player_session_active(&self, session: SessionKey) -> bool {
        self.authority
            .sessions
            .get(&session)
            .is_some_and(|record| record.phase == SessionPhase::Active)
    }

    /// Establish the sole refusal owner before dispatch starts. Reinitializing
    /// would discard accepted identities, so it is an internal failure.
    pub(crate) fn begin_command_rejections(
        &mut self,
        command_limit: usize,
    ) -> Result<(), ServerError> {
        if self.command_rejections.is_some() {
            return Err(ServerError::Internal {
                invariant: "command rejection owner",
            });
        }
        self.command_rejections = Some(CommandRejections::try_new(
            command_limit,
            self.authority.limits.max_players(),
        )?);
        Ok(())
    }

    /// Initialized dispatch owns the admitted control basis until all providers
    /// finish. Raw fixtures and public restaging do not establish that prefix.
    pub(crate) fn owns_command_prefix(&self) -> bool {
        self.command_rejections.is_some()
    }

    /// Source goals reconcile after motion: each Active session owns the square
    /// around its current feet, and the eye differs only in height. That square
    /// always includes the origin column; previous publication interest is not
    /// a subscription basis. Legacy raw fixtures have no source subscription.
    pub(crate) fn source_placement_view_ready(
        &self,
        session: SessionKey,
    ) -> Result<Option<bool>, ServerError> {
        if self.authority.source_player_radius.is_none() {
            return Ok(None);
        }
        let invalid = ServerError::Internal {
            invariant: "placement source view",
        };
        self.authority
            .source_session_radius(session)
            .ok_or(invalid)?;
        let view = self.read();
        let actor = ActorKey::Player(session);
        if view
            .actor(actor)
            .is_none_or(|record| record.lifecycle != ActorLifecycle::Active)
        {
            return Err(invalid);
        }
        let runtime = view.runtime(actor).ok_or(invalid)?;
        Ok(Some(runtime.has_view))
    }

    /// Actual tick providers require the initialized bounded owner. The raw
    /// harness branch preserves direct phase compatibility without pretending
    /// that those calls execute the production publication pipeline.
    pub(crate) fn record_command_rejection(
        &mut self,
        envelope: &CommandEnvelope,
        reason: RejectReason,
        stage: RejectionStage,
    ) -> Result<(), ServerError> {
        match self.command_rejections.as_mut() {
            Some(log) => log.record_command(envelope, reason, stage),
            None if self.resident_loan.is_none() => Ok(()),
            None => Err(ServerError::Internal {
                invariant: "command rejection owner",
            }),
        }
    }

    /// A held completion uses retained source input identity, independent of command quota.
    pub(crate) fn record_held_mining_rejection(
        &mut self,
        session: SessionKey,
        reason: RejectReason,
    ) -> Result<(), ServerError> {
        let error = ServerError::Internal {
            invariant: "held mining rejection owner",
        };
        let sequence = self
            .authority
            .sessions
            .get(&session)
            .filter(|record| record.phase == SessionPhase::Active)
            .ok_or(error)?
            .last_input_sequence;
        self.command_rejections
            .as_mut()
            .ok_or(error)?
            .record_held_input(session, sequence, reason)
    }

    /// Consume the tick-local identity log once before successes and records.
    pub(crate) fn take_command_rejections(&mut self) -> Result<Vec<RoutedEvent>, ServerError> {
        match self.command_rejections.take() {
            Some(log) => Ok(log.into_events()),
            None if self.resident_loan.is_none() => Ok(Vec::new()),
            None => Err(ServerError::Internal {
                invariant: "command rejection owner",
            }),
        }
    }

    /// Pending input clears only source held intents and mining/bow progress.
    /// Old movement, look, sprinting, eating progress and acknowledgment remain
    /// owned by their existing paths until later activation or reset.
    pub(crate) fn reject_source_pending_input(
        &mut self,
        envelope: &CommandEnvelope,
    ) -> Result<(), ServerError> {
        if !matches!(envelope.command(), domain::Command::PlayerInput(_)) {
            return Ok(());
        }
        let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
            invariant: "source player registration",
        })?;
        let actor = ActorKey::Player(session);
        let mut runtime = self
            .read()
            .runtime(actor)
            .cloned()
            .ok_or(ServerError::Internal {
                invariant: "source player registration",
            })?;
        runtime.controls = runtime.controls.map(|control| {
            domain::PlayerControl::new(domain::PlayerControlParts {
                movement: control.movement(),
                look: control.look(),
                actions: domain::HeldActions {
                    primary: false,
                    eating: false,
                    sprinting: control.actions().sprinting,
                    sneaking: false,
                },
            })
        });
        runtime.bow = None;
        self.stage(RuleEffect::Compound(vec![
            RuleEffect::Runtime(runtime),
            RuleEffect::Mining {
                actor,
                progress: None,
            },
        ]))
        .map_err(|_| ServerError::Internal {
            invariant: "pending player input staging",
        })
    }

    /// Pending source actors admit only the source's unconditional exceptions.
    pub(crate) fn source_player_command_ready(
        &self,
        envelope: &CommandEnvelope,
    ) -> Result<bool, ServerError> {
        if self.authority.source_player_radius.is_none() {
            return Ok(true);
        }
        if matches!(
            envelope.command(),
            domain::Command::CloseContainer
                | domain::Command::Resync(_)
                | domain::Command::MoveContainer(_)
        ) {
            return Ok(true);
        }
        let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
            invariant: "source player registration",
        })?;
        let actor = self
            .read()
            .actor(ActorKey::Player(session))
            .ok_or(ServerError::Internal {
                invariant: "source player registration",
            })?;
        Ok(actor.lifecycle == ActorLifecycle::Active)
    }

    /// Input acknowledgment precedes semantic validation and survives idle ticks.
    pub(crate) fn record_player_input(&mut self, envelope: &CommandEnvelope) {
        if !matches!(envelope.command(), domain::Command::PlayerInput(_)) {
            return;
        }
        let Some(session) = SessionKey::from_raw(envelope.session()) else {
            return;
        };
        if !self
            .player_slots
            .get(&session)
            .and_then(|slot| self.actors.get(*slot))
            .is_some_and(|actor| {
                actor.key == ActorKey::Player(session) && actor.lifecycle == ActorLifecycle::Active
            })
        {
            return;
        }
        if let Some(record) = self.authority.sessions.get_mut(&session)
            && record.phase == SessionPhase::Active
        {
            record.last_input_sequence = envelope.sequence();
        }
    }

    /// Stages one login seed into the overlay. Latest-wins on a repeated key
    /// preserves the no-duplicate-actor invariant even against a carried
    /// record; the scan itself only emits sessions without one.
    pub fn stage_login(&mut self, seeded: SeededPlayer) {
        let SeededPlayer { actor, inventory } = seeded;
        let slot = match self
            .actors
            .iter()
            .position(|staged| staged.key == actor.key)
        {
            Some(index) => {
                self.actors[index] = actor.clone();
                index
            }
            None => {
                let index = self.actors.len();
                self.actors.push(actor.clone());
                index
            }
        };
        self.index_player_actor(actor.key, slot);
        self.pre_step.insert(actor.key, actor.motion);
        self.inventories.insert(actor.key, inventory);
    }

    /// Existing actor writes retain ordinals; only owned active sessions enter.
    fn index_player_actor(&mut self, key: ActorKey, slot: usize) {
        if let ActorKey::Player(session) = key
            && self
                .authority
                .sessions
                .get(&session)
                .is_some_and(|record| record.phase == SessionPhase::Active)
        {
            self.player_slots.insert(session, slot);
        }
    }

    /// Reducer-carried sleep record under settlement.
    pub fn sleep_record(&self) -> &SleepState {
        &self.sleep_record
    }

    /// Persists the threaded sleep record: the entered copy after each bed
    /// entry, the settled copy after the settlement batch.
    pub fn set_sleep_record(&mut self, record: SleepState) {
        self.sleep_record_touched = true;
        self.sleep_record = record;
    }

    /// Reducer-owned sleeping sessions in ascending order.
    pub fn sleeping(&self) -> Vec<SessionKey> {
        self.sleeping.iter().copied().collect()
    }

    /// Persists the sleeping set: grown on bed entry, shrunk by settlement
    /// wakes and the morning transition. Collection restores the ascending
    /// order the settlement scans rely on.
    pub fn set_sleeping(&mut self, sessions: Vec<SessionKey>) {
        self.sleeping = sessions.into_iter().collect();
    }

    pub(crate) fn can_rescan_section(&self) -> bool {
        self.spent_rescan.iter().sum::<usize>() < self.budget.fluid_rescan_target_per_dimension()
    }

    pub fn charge(&mut self, kind: WorkKind, units: usize) -> Result<(), ServerError> {
        match kind {
            WorkKind::Commands => charge_ceiling(
                &mut self.spent_commands,
                units,
                self.budget.commands(),
                Resource::Commands,
            ),
            WorkKind::FluidUpdates(dimension) => {
                let index = dimension_index(dimension)?;
                charge_ceiling(
                    &mut self.spent_fluid[index],
                    units,
                    self.budget.fluid_updates_per_dimension(),
                    Resource::Commands,
                )
            }
            WorkKind::RescanCells(dimension) => {
                let index = dimension_index(dimension)?;
                let target = self.budget.fluid_rescan_target_per_dimension();
                // The mixed-dimension FIFO shares one quota; counters only attribute work.
                let spent = self
                    .spent_rescan
                    .iter()
                    .try_fold(0usize, |total, spent| total.checked_add(*spent))
                    .ok_or(ServerError::InvalidInput { field: "rescan" })?;
                if target == 0 || spent >= target || units > RESCAN_SECTION {
                    return Err(ServerError::Capacity {
                        resource: Resource::Commands,
                        limit: target.saturating_add(RESCAN_MAX_OVERSHOOT),
                        observed: spent.saturating_add(units),
                    });
                }
                let next = spent
                    .checked_add(units)
                    .ok_or(ServerError::InvalidInput { field: "rescan" })?;
                if next > target + RESCAN_MAX_OVERSHOOT {
                    return Err(ServerError::Capacity {
                        resource: Resource::Commands,
                        limit: target + RESCAN_MAX_OVERSHOOT,
                        observed: next,
                    });
                }
                let dimension_next = self.spent_rescan[index]
                    .checked_add(units)
                    .ok_or(ServerError::InvalidInput { field: "rescan" })?;
                self.spent_rescan[index] = dimension_next;
                Ok(())
            }
            WorkKind::FarmlandChecks => charge_ceiling(
                &mut self.spent_farmland_checks,
                units,
                self.budget.farmland_checks(),
                Resource::Commands,
            ),
            WorkKind::FarmlandReads => charge_ceiling(
                &mut self.spent_farmland_reads,
                units,
                self.budget.farmland_block_reads(),
                Resource::Commands,
            ),
            WorkKind::Effects => charge_ceiling(
                &mut self.spent_effects,
                units,
                EFFECT_BUDGET,
                Resource::RuleEffects,
            ),
            WorkKind::SnapshotChunks => charge_ceiling(
                &mut self.spent_snapshot_chunks,
                units,
                self.authority.limits.snapshot_chunks(),
                Resource::Snapshots,
            ),
            WorkKind::SnapshotBytes => charge_ceiling(
                &mut self.spent_snapshot_bytes,
                units,
                self.authority.limits.snapshot_bytes(),
                Resource::SaveBytes,
            ),
        }
    }

    /// Tick-charged fluid updates for one dimension. The reducer attributes
    /// the per-dimension counters from these readers after the last row.
    pub fn spent_fluid(&self, dimension: Dimension) -> usize {
        dimension_index(dimension)
            .map(|index| self.spent_fluid[index])
            .unwrap_or(0)
    }

    /// Tick-charged rescan cells for one dimension, with the shared overshoot
    /// already applied by the charging path.
    pub fn spent_rescan(&self, dimension: Dimension) -> usize {
        dimension_index(dimension)
            .map(|index| self.spent_rescan[index])
            .unwrap_or(0)
    }

    /// Tick-charged farmland candidates.
    pub fn spent_farmland_checks(&self) -> usize {
        self.spent_farmland_checks
    }

    /// Tick-charged farmland block reads.
    pub fn spent_farmland_reads(&self) -> usize {
        self.spent_farmland_reads
    }

    pub fn stage(&mut self, effect: RuleEffect) -> Result<(), RuleReject> {
        check_effect_work(&effect)?;
        let mut pending_projectiles = None;
        let mut pending_damage = 0;
        let mut pending_drops = BTreeMap::new();
        let mut pending_containers = BTreeMap::new();
        let mut pending_inventories = BTreeMap::new();
        self.validate_effect(
            &effect,
            false,
            &mut pending_projectiles,
            &mut pending_damage,
            &mut pending_drops,
            &mut pending_containers,
            &mut pending_inventories,
        )?;
        self.apply_effect(effect)?;
        // Publish only the affected fixed slot copies after every other arm succeeds.
        self.dirty_chunks.extend(
            pending_drops
                .iter()
                .filter_map(|(key, state)| state.dirty.then_some(*key)),
        );
        self.dirty_chunks.extend(
            pending_containers
                .iter()
                .filter_map(|(key, state)| state.dirty.then_some(*key)),
        );
        self.drops.extend(pending_drops);
        self.container_chunks.extend(pending_containers);
        Ok(())
    }

    pub fn projectile_len(&self) -> usize {
        self.projectiles.len()
    }

    pub fn emit(&mut self, event: domain::RoutedEvent) -> Result<(), ServerError> {
        self.events.push(event);
        Ok(())
    }

    pub fn events(&self) -> &[domain::RoutedEvent] {
        &self.events
    }

    /// Copies the staged overlay into a fixture state for the replay helper.
    /// The hash input is these logical fields, not the process layout.
    pub fn snapshot_state(&self, fallback_world: WorldState) -> FixtureState {
        let chunks: Vec<_> = self
            .ready
            .values()
            .map(|chunk| {
                chunk.snapshot(
                    self.blocks
                        .values()
                        .filter(|observed| observed.key == chunk.key),
                    self.drops.get(&chunk.key),
                    self.container_chunks.get(&chunk.key),
                )
            })
            .collect();
        let revisions: BTreeMap<_, _> = chunks
            .iter()
            .map(|(key, _, revision, _)| (*key, *revision))
            .collect();
        FixtureState {
            runtime: self.runtimes.values().cloned().collect(),
            actors: self.actors.clone(),
            chunks,
            inventories: self
                .inventories
                .iter()
                .map(|(key, inventory)| (*key, *inventory))
                .collect(),
            containers: self
                .container_chunks
                .iter()
                .filter(|(key, _)| key.dimension == Dimension::OVERWORLD)
                .flat_map(|(key, owner)| {
                    owner
                        .references(*key)
                        .into_iter()
                        .filter_map(|reference| owner.record(*key, reference))
                        .map(|mut record| {
                            // Replay aliases name the materialized chunk, not the old tick basis.
                            record.revision = revisions[key];
                            record
                        })
                })
                .chain(
                    self.containers
                        .values()
                        .filter(|record| {
                            !self.ready.contains_key(&ChunkKey {
                                dimension: Dimension::OVERWORLD,
                                pos: record.reference.chunk(),
                            })
                        })
                        .cloned(),
                )
                .collect(),
            work: WorkState::default(),
            sleep: SleepState {
                beds: Vec::new(),
                day_phase_offset: 0,
                pending_offset: None,
            },
            projectiles: self.projectiles.clone(),
            drops: self
                .drops
                .values()
                .flat_map(|state| state.records().iter().cloned())
                .collect(),
            world: self.world.unwrap_or(fallback_world),
        }
    }

    pub fn transaction(&mut self) -> MutationTxn<'_, 'a> {
        MutationTxn { context: self }
    }

    pub fn defer(&mut self, command: CommandEnvelope, phase: RulePhase) -> Result<(), ServerError> {
        self.deferred.defer(command, phase)
    }

    pub fn deferred(&self, phase: RulePhase) -> Vec<CommandEnvelope> {
        self.deferred.for_phase(phase)
    }

    /// Preflight receipt capacity before a transaction under the same exclusive context.
    pub fn check_charge_capacity(&self) -> Result<(), ServerError> {
        if self.charges.len() >= EFFECT_BUDGET {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: EFFECT_BUDGET,
                observed: self.charges.len() + 1,
            });
        }
        Ok(())
    }

    /// Preflight the bounded, tick-local successful-bucket receipt.
    pub fn check_mining_suppression(&self, actor: ActorKey) -> Result<(), ServerError> {
        if !matches!(actor, ActorKey::Player(_)) {
            return Err(ServerError::InvalidInput { field: "actor" });
        }
        // At most one suppression entry per online player.
        let limit = usize::from(MAX_PLAYERS);
        if !self.suppressed_mining.contains(&actor) && self.suppressed_mining.len() >= limit {
            return Err(ServerError::Capacity {
                resource: Resource::Players,
                limit,
                observed: limit + 1,
            });
        }
        Ok(())
    }

    /// Record successful bucket use after the checked transaction commits.
    pub fn suppress_mining(&mut self, actor: ActorKey) -> Result<(), ServerError> {
        self.check_mining_suppression(actor)?;
        self.suppressed_mining.insert(actor);
        Ok(())
    }

    /// Suppression is transient and never part of a saved actor record.
    pub fn mining_suppressed(&self, actor: ActorKey) -> bool {
        self.suppressed_mining.contains(&actor)
    }

    /// Notes one exhaustion charge receipt for an actor, to be settled by the
    /// survival pass or the late source-player scalar consumer. Writers own the firing rule (see
    /// the `ActionKind` contract); the log itself only bounds memory.
    pub fn note_charge(&mut self, actor: ActorKey, kind: ActionKind) -> Result<(), ServerError> {
        self.check_charge_capacity()?;
        self.charges.push((actor, kind));
        Ok(())
    }

    /// Drains every noted charge receipt. The consumer settles its own actor's
    /// receipts and re-notes the rest, so one drain never starves a later
    /// per-actor pass in the same tick.
    pub fn take_charges(&mut self) -> Vec<(ActorKey, ActionKind)> {
        std::mem::take(&mut self.charges)
    }

    // Each effect lane retains its own private rehearsal until the complete
    // compound validates; keep their ownership explicit at this boundary.
    #[allow(clippy::too_many_arguments)]
    fn validate_effect(
        &self,
        effect: &RuleEffect,
        nested: bool,
        pending_projectiles: &mut Option<Vec<ProjectileRecord>>,
        pending_damage: &mut usize,
        pending_drops: &mut BTreeMap<ChunkKey, DropState>,
        pending_containers: &mut BTreeMap<ChunkKey, ContainerState>,
        pending_inventories: &mut BTreeMap<ActorKey, InventoryRecord>,
    ) -> Result<(), RuleReject> {
        match effect {
            RuleEffect::Compound(parts) => {
                if nested || parts.len() > EFFECT_BUDGET {
                    return Err(RuleReject::ResourceFull(Resource::RuleEffects));
                }
                for part in parts {
                    self.validate_effect(
                        part,
                        true,
                        pending_projectiles,
                        pending_damage,
                        pending_drops,
                        pending_containers,
                        pending_inventories,
                    )?;
                }
                Ok(())
            }
            RuleEffect::Actor(record) => {
                // The record's only own shape rule is the key/body pairing
                // `ActorRecord::try_new` enforces; restating it here keeps a
                // compound actor component from staging a mismatched body.
                let paired = matches!(
                    (&record.key, &record.body),
                    (ActorKey::Player(_), ActorBody::Player(_))
                        | (ActorKey::Companion(_), ActorBody::Companion(_))
                        | (ActorKey::Hostile(_), ActorBody::Hostile(_))
                        | (ActorKey::Passive(_), ActorBody::Passive(_))
                );
                if paired {
                    Ok(())
                } else {
                    Err(RuleReject::Wire(RejectReason::InvalidInput))
                }
            }
            RuleEffect::Inventory(patch) => {
                self.validate_inventory_patch(patch, pending_inventories)
            }
            RuleEffect::Container { before, after } => self.validate_container_patch(
                Dimension::OVERWORLD,
                before,
                after,
                pending_containers,
            ),
            RuleEffect::WorldContainer {
                dimension,
                before,
                after,
            } => self.validate_container_patch(*dimension, before, after, pending_containers),
            RuleEffect::Viewer { session, view } => match view {
                Some(lease) if lease.session() == *session => Ok(()),
                None => Ok(()),
                _ => Err(RuleReject::Wire(RejectReason::InvalidInput)),
            },
            RuleEffect::Blocks(txn) => {
                self.validate_mutation_basis(txn)?;
                if txn.writes.len() > EFFECT_BUDGET {
                    return Err(RuleReject::ResourceFull(Resource::RuleEffects));
                }
                self.validate_writes(&txn.writes)?;
                if let Some(patch) = &txn.inventory {
                    self.validate_inventory_patch(patch, pending_inventories)?;
                }
                for capture in &txn.containers {
                    if !self.read().available(capture.key) {
                        return Err(RuleReject::StaleObservation);
                    }
                    let current = if let Some(owner) = pending_containers.get(&capture.key) {
                        owner.record(capture.key, capture.record.reference)
                    } else {
                        self.read()
                            .world_container(capture.key.dimension, capture.record.reference)
                    };
                    if current.as_ref() != Some(&capture.record) {
                        return Err(RuleReject::StaleObservation);
                    }
                }
                for write in &txn.writes {
                    let key = write.observed.key;
                    if let Some(current) = self.container_chunks.get(&key) {
                        let next = pending_containers
                            .entry(key)
                            .or_insert_with(|| current.clone());
                        next.transition(key, write, &txn.containers)?;
                        self.check_container_revision(key, next)?;
                    }
                }
                if let Some(batch) = &txn.drops {
                    drop_store::validate_batch(batch)?;
                    let (key, _) = drop_store::batch_location(batch)?;
                    if !self.read().available(key) {
                        return Err(RuleReject::StaleObservation);
                    }
                    let next = pending_drop_state(pending_drops, self.drops.get(&key), key)?;
                    next.insert(key, batch)?;
                    self.check_drop_revision(key, next)?;
                }
                Ok(())
            }
            RuleEffect::Drops(batch) => {
                drop_store::validate_batch(batch)?;
                let (key, _) = drop_store::batch_location(batch)?;
                if !self.read().available(key) {
                    return Err(RuleReject::StaleObservation);
                }
                let next = pending_drop_state(pending_drops, self.drops.get(&key), key)?;
                next.insert(key, batch)?;
                self.check_drop_revision(key, next)
            }
            RuleEffect::DropPatch { before, after } => {
                let key = drop_store::drop_key(before)?;
                if !self.read().available(key) {
                    return Err(RuleReject::StaleObservation);
                }
                let next = pending_drop_state(pending_drops, self.drops.get(&key), key)?;
                next.patch(key, before, after.as_ref())?;
                self.check_drop_revision(key, next)
            }
            RuleEffect::Damage(_) => {
                if self.damage_intents.len().saturating_add(*pending_damage) >= EFFECT_BUDGET {
                    return Err(RuleReject::ResourceFull(Resource::RuleEffects));
                }
                *pending_damage += 1;
                Ok(())
            }
            RuleEffect::Projectile { before, after } => {
                // Only projectile effects allocate this bounded preview. Ordered
                // validation permits eviction before insertion without publishing it.
                let records = pending_projectiles.get_or_insert_with(|| self.projectiles.clone());
                apply_projectile(records, before.as_ref(), after.as_ref())
            }
            _ => Ok(()),
        }
    }

    /// Inventory preimages compare with the latest accepted arm in this
    /// rehearsal. Refusal drops the scratch map before any overlay publication.
    fn validate_inventory_patch(
        &self,
        patch: &InventoryPatch,
        pending: &mut BTreeMap<ActorKey, InventoryRecord>,
    ) -> Result<(), RuleReject> {
        let current = pending
            .get(&patch.actor)
            .or_else(|| self.inventories.get(&patch.actor));
        if current != Some(&patch.before) {
            return Err(RuleReject::StaleObservation);
        }
        pending.insert(patch.actor, patch.after);
        Ok(())
    }

    /// All resolver preimages are checked before compound publication begins.
    fn validate_mutation_basis(&self, txn: &BlockTxn) -> Result<(), RuleReject> {
        if txn.tick != self.authority.next_tick {
            return Err(RuleReject::StaleObservation);
        }
        match (&txn.producer, &txn.read_basis) {
            (MutationProducer::System(_), None) => Ok(()),
            (MutationProducer::Actor(actor), Some(basis)) if *actor == basis.actor => {
                let view = self.read();
                let record = view.actor(*actor).ok_or(RuleReject::StaleObservation)?;
                let environment = view.environment().ok_or(RuleReject::StaleObservation)?;
                if record.lifecycle != ActorLifecycle::Active
                    || record.dimension != basis.dimension
                    || record.motion != basis.motion
                    || record.look != basis.look
                    || environment.seed != basis.seed
                    || environment.tunables != basis.tunables
                    || basis.cells.iter().any(|(dimension, pos, observed)| {
                        view.observation(*dimension, *pos) != *observed
                    })
                {
                    return Err(RuleReject::StaleObservation);
                }
                Ok(())
            }
            _ => Err(RuleReject::StaleObservation),
        }
    }

    fn check_container_revision(
        &self,
        key: ChunkKey,
        next: &ContainerState,
    ) -> Result<(), RuleReject> {
        if next.dirty
            && self
                .ready
                .get(&key)
                .is_some_and(|chunk| chunk.revision == u64::MAX)
        {
            Err(RuleReject::StaleObservation)
        } else {
            Ok(())
        }
    }

    fn validate_container_patch(
        &self,
        dimension: Dimension,
        before: &ContainerRecord,
        after: &ContainerRecord,
        pending: &mut BTreeMap<ChunkKey, ContainerState>,
    ) -> Result<(), RuleReject> {
        let key = ChunkKey {
            dimension,
            pos: before.reference.chunk(),
        };
        if !self.read().available(key) {
            return Err(RuleReject::StaleObservation);
        }
        if let Some(current) = self.container_chunks.get(&key) {
            let next = pending.entry(key).or_insert_with(|| current.clone());
            next.patch(key, before, after)?;
            self.check_container_revision(key, next)
        } else if dimension == Dimension::OVERWORLD
            && self.containers.get(&before.reference) == Some(before)
            && before.reference == after.reference
            && before.revision == after.revision
        {
            super::container_store::validate_slots(after)
        } else {
            Err(RuleReject::StaleObservation)
        }
    }

    fn check_drop_revision(&self, key: ChunkKey, next: &DropState) -> Result<(), RuleReject> {
        if next.dirty
            && self
                .ready
                .get(&key)
                .is_some_and(|chunk| chunk.revision == u64::MAX)
        {
            Err(RuleReject::StaleObservation)
        } else {
            Ok(())
        }
    }

    fn validate_writes(&self, writes: &[BlockWrite]) -> Result<(), RuleReject> {
        if writes.len() > EFFECT_BUDGET {
            return Err(RuleReject::ResourceFull(Resource::RuleEffects));
        }
        for write in writes {
            if write.observed.key != block_key(write.observed.key.dimension, write.observed.pos)
                || (write.replacement != write.observed.block
                    && (write.observed.revision == u64::MAX
                        || self
                            .ready
                            .get(&write.observed.key)
                            .is_some_and(|chunk| chunk.revision == u64::MAX)))
            {
                return Err(RuleReject::StaleObservation);
            }
            match self
                .read()
                .observation(write.observed.key.dimension, write.observed.pos)
            {
                Some(current)
                    if current.generation == write.observed.generation
                        && current.revision == write.observed.revision
                        && current.block == write.observed.block => {}
                _ => return Err(RuleReject::StaleObservation),
            }
        }
        Ok(())
    }

    fn apply_effect(&mut self, effect: RuleEffect) -> Result<(), RuleReject> {
        check_effect_work(&effect)?;
        match effect {
            RuleEffect::Compound(parts) => {
                let undo = CompoundUndo::capture(self, &parts);
                for part in parts {
                    if let Err(error) = self.apply_effect(part) {
                        undo.restore(self);
                        return Err(error);
                    }
                }
                Ok(())
            }
            RuleEffect::Actor(record) => {
                self.admit_mob_actor(&record)?;
                // Latest-wins overlay replace, mirroring the inventory arm: a
                // staged actor snapshot supersedes the earlier record with
                // the same key instead of accumulating duplicates.
                let key = record.key;
                let slot = match self.actors.iter().position(|actor| actor.key == key) {
                    Some(index) => {
                        self.actors[index] = record;
                        index
                    }
                    None => {
                        let index = self.actors.len();
                        self.actors.push(record);
                        index
                    }
                };
                self.index_player_actor(key, slot);
                Ok(())
            }
            RuleEffect::Runtime(record) => {
                // Latest-wins overlay replace keyed by actor, mirroring the
                // actor arm: one staged runtime record per actor.
                self.runtimes.insert(record.key, record);
                Ok(())
            }
            RuleEffect::Mining { actor, progress } => {
                // Latest-wins overlay replace keyed by actor, mirroring the
                // runtime arm: `Some` records progress, `None` clears it.
                // The mining provider is the single writer of this lane.
                match progress {
                    Some(record) => {
                        self.mining.insert(actor, record);
                    }
                    None => {
                        self.mining.remove(&actor);
                    }
                }
                Ok(())
            }
            RuleEffect::Inventory(patch) => {
                self.inventories.insert(patch.actor, patch.after);
                Ok(())
            }
            RuleEffect::Container { after, .. } => {
                let key = ChunkKey {
                    dimension: Dimension::OVERWORLD,
                    pos: after.reference.chunk(),
                };
                if !self.container_chunks.contains_key(&key) {
                    self.containers.insert(after.reference, after);
                }
                Ok(())
            }
            RuleEffect::WorldContainer {
                dimension, after, ..
            } => {
                let key = ChunkKey {
                    dimension,
                    pos: after.reference.chunk(),
                };
                if dimension == Dimension::OVERWORLD && !self.container_chunks.contains_key(&key) {
                    self.containers.insert(after.reference, after);
                }
                Ok(())
            }
            RuleEffect::Viewer { session, view } => {
                match view {
                    Some(lease) => {
                        self.viewers.insert(session, lease);
                    }
                    None => {
                        self.viewers.remove(&session);
                    }
                }
                Ok(())
            }
            RuleEffect::World(world) => {
                self.world = Some(world);
                Ok(())
            }
            RuleEffect::Blocks(txn) => {
                for capture in &txn.containers {
                    if capture.key.dimension == Dimension::OVERWORLD
                        && !self.container_chunks.contains_key(&capture.key)
                    {
                        self.containers.remove(&capture.record.reference);
                    }
                }
                self.apply_writes(&txn.writes);
                if let Some(patch) = txn.inventory {
                    self.inventories.insert(patch.actor, patch.after);
                }
                Ok(())
            }
            RuleEffect::Damage(intent) => {
                if self.damage_intents.len() >= EFFECT_BUDGET {
                    return Err(RuleReject::ResourceFull(Resource::RuleEffects));
                }
                self.damage_intents.push(intent);
                Ok(())
            }
            RuleEffect::Projectile { before, after } => {
                apply_projectile(&mut self.projectiles, before.as_ref(), after.as_ref())
            }
            RuleEffect::Environment(environment) => {
                self.environment = Some(environment);
                Ok(())
            }
            RuleEffect::Sleep(record) => {
                // Latest-wins overlay replace, mirroring the environment
                // arm: the settlement stages the threaded record and the
                // reducer persists the settled copy after the batch.
                self.sleep_record_touched = true;
                self.sleep_record = record;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn apply_writes(&mut self, writes: &[BlockWrite]) {
        for write in writes {
            if write.replacement == write.observed.block {
                continue;
            }
            let mut observed = write.observed;
            observed.block = write.replacement;
            observed.revision = observed.revision.saturating_add(1);
            self.blocks.insert((observed.key, observed.pos), observed);
            self.dirty_chunks.insert(observed.key);
            self.changed.insert(
                (observed.key, domain::chunk_block_index(observed.pos)),
                observed,
            );
            let Some(chunk) = self.ready.get(&observed.key) else {
                continue;
            };
            let pos = observed.pos;
            let current = chunk.height(pos.x(), pos.z());
            let next = if observed.block != 0 && pos.y() > current {
                pos.y()
            } else if observed.block == 0 && pos.y() == current {
                (-64..pos.y())
                    .rev()
                    .find(|y| {
                        self.read()
                            .block(
                                observed.key.dimension,
                                domain::BlockPos::new(pos.x(), *y, pos.z()),
                            )
                            .is_some_and(|block| block != 0)
                    })
                    .unwrap_or(-65)
            } else {
                current
            };
            let chunk = self
                .ready
                .get_mut(&observed.key)
                .expect("Ready ownership cannot change during a write");
            chunk.set_block(pos, observed.block);
            chunk.mark_blocks_dirty();
            chunk.set_height(pos.x(), pos.z(), next);
        }
    }
}

impl Drop for TickContext<'_> {
    fn drop(&mut self) {
        self.return_carried(false);
        // The resident borrow ends here, on commit, abandonment or unwind.
        self.authority.tick_running = false;
    }
}

fn pending_drop_state<'a>(
    pending: &'a mut BTreeMap<ChunkKey, DropState>,
    current: Option<&DropState>,
    key: ChunkKey,
) -> Result<&'a mut DropState, RuleReject> {
    match pending.entry(key) {
        std::collections::btree_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
        std::collections::btree_map::Entry::Vacant(entry) => {
            Ok(entry.insert(current.ok_or(RuleReject::StaleObservation)?.clone()))
        }
    }
}

fn block_key(dimension: Dimension, position: domain::BlockPos) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: domain::ChunkPos::new(position.x() >> 4, position.z() >> 4),
    }
}

/// Salt isolating the season-offset hash stream from the weather dice and
/// entity streams (`seasonOffsetSalt`, shared/core/season.go).
const SEASON_OFFSET_SALT: u64 = 0x005e_a50e_51ab_0001;
/// Ticks per year the season offset ranges over (`YearTicks`).
const SEASON_YEAR_TICKS: u64 = 288_000;

/// Mirrors `SeasonOffsetFromSeed` (shared/core/season.go): one SplitMix64
/// pass over the salted seed modulo the year length. A negative seed takes
/// the same two's-complement bit pattern the source conversion produces, so
/// restarts derive the identical offset.
fn season_offset_from_seed(seed: i64) -> u32 {
    (season_splitmix((seed as u64) ^ SEASON_OFFSET_SALT) % SEASON_YEAR_TICKS) as u32
}

/// The shared SplitMix64 terminator (Steele/Lea/Flood), copied from the
/// source dice the season derivation cites.
fn season_splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn dimension_index(dimension: Dimension) -> Result<usize, ServerError> {
    match dimension.get() {
        0 => Ok(0),
        1 => Ok(1),
        _ => Err(ServerError::InvalidInput { field: "dimension" }),
    }
}

fn charge_ceiling(
    spent: &mut usize,
    units: usize,
    limit: usize,
    resource: Resource,
) -> Result<(), ServerError> {
    let next = spent
        .checked_add(units)
        .ok_or(ServerError::InvalidInput { field: "charge" })?;
    if next > limit {
        return Err(ServerError::Capacity {
            resource,
            limit,
            observed: next,
        });
    }
    *spent = next;
    Ok(())
}

pub fn resolve_place(
    _actor: ActorKey,
    _intent: &domain::PlacementIntent,
    _view: &AuthorityReadView<'_>,
) -> Result<ResolvedPlacement, RuleReject> {
    Err(RuleReject::StaleObservation)
}

pub fn resolve_mine(
    _actor: ActorKey,
    _control: &domain::PlayerControl,
    _view: &AuthorityReadView<'_>,
) -> Result<Option<ResolvedMining>, RuleReject> {
    Err(RuleReject::StaleObservation)
}

pub fn resolve_companion_place(
    _actor: domain::CompanionId,
    _target: domain::BlockPos,
    _block: u16,
    _view: &AuthorityReadView<'_>,
) -> Result<ResolvedPlacement, RuleReject> {
    Err(RuleReject::StaleObservation)
}

pub fn resolve_companion_mine(
    _actor: domain::CompanionId,
    _target: domain::BlockPos,
    _view: &AuthorityReadView<'_>,
) -> Result<ResolvedMining, RuleReject> {
    Err(RuleReject::StaleObservation)
}

/// Applies one checked identity-preserving edit to either a preview or the overlay.
/// Exact preimages reject late hits and repeated removals before any state changes.
fn apply_projectile(
    records: &mut Vec<ProjectileRecord>,
    before: Option<&ProjectileRecord>,
    after: Option<&ProjectileRecord>,
) -> Result<(), RuleReject> {
    match (before, after) {
        (None, None) => Err(RuleReject::Wire(RejectReason::InvalidInput)),
        (None, Some(next)) => {
            if records.iter().any(|record| record.id == next.id) {
                return Err(RuleReject::StaleObservation);
            }
            if records.len() >= MAX_PROJECTILE_RECORDS {
                return Err(RuleReject::ResourceFull(Resource::RuleEffects));
            }
            records.push(next.clone());
            Ok(())
        }
        (Some(previous), next) => {
            if next.is_some_and(|record| record.id != previous.id) {
                return Err(RuleReject::Wire(RejectReason::InvalidInput));
            }
            let index = records
                .iter()
                .position(|record| record == previous)
                .ok_or(RuleReject::StaleObservation)?;
            match next {
                Some(record) => records[index] = record.clone(),
                None => {
                    records.remove(index);
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "state/tests/command_requeue_tests.rs"]
mod command_requeue_tests;
#[cfg(test)]
#[path = "state/tests/companion_chat_boundary_tests.rs"]
mod companion_chat_boundary_tests;
#[cfg(test)]
#[path = "state_companion_interaction_tests.rs"]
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
