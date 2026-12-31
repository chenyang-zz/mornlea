use super::*;

/// Resident tick state carried across production ticks.
///
/// The serial reducer exclusively moves these maps into its tick context and
/// returns them after finalizing accepted dirty keys. Explicit replay and save
/// observations may clone residents off the tick; production never clones the
/// complete resident set.
#[derive(Clone, Default)]
pub struct ResidentTickState {
    pub actors: Vec<ActorRecord>,
    pub(super) player_slots: BTreeMap<SessionKey, usize>,
    pub runtimes: BTreeMap<ActorKey, ActorRuntime>,
    pub inventories: BTreeMap<ActorKey, InventoryRecord>,
    pub mining: BTreeMap<ActorKey, MiningProgress>,
    pub projectiles: Vec<ProjectileRecord>,
    pub falling_blocks: Vec<FallingBlockRecord>,
    pub primed_tnts: Vec<PrimedTntRecord>,
    pub environment: Option<EnvironmentState>,
    pub sleep_record: Option<SleepState>,
    pub sleeping: BTreeSet<SessionKey>,
    pub mining_modes: BTreeMap<SessionKey, domain::mining::MiningMode>,
    pub blocks: ChunkBlockObservations,
    pub(super) ready: BTreeMap<ChunkKey, ReadyChunk>,
    pub(super) light: ServerLightField,
    pub(super) drops: BTreeMap<ChunkKey, DropState>,
    pub(super) containers: BTreeMap<ContainerRef, ContainerRecord>,
    pub(super) container_chunks: BTreeMap<ChunkKey, ContainerState>,
    pub(super) dirty_chunks: BTreeSet<ChunkKey>,
    pub(super) support_queue: SupportQueue,
    pub(super) composter_ready: BTreeMap<(Dimension, BlockPos), u64>,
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

impl AuthorityState {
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

    pub(crate) fn project_player_updates(&mut self, tick: u64) -> Vec<RoutedEvent> {
        let Some(environment) = self.residents.environment.as_ref() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        let mut projected = Vec::new();
        let mut refused = Vec::new();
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
            let biome = self.resident_biome(actor.dimension, actor.motion.position().get());
            match super::super::player_publication::project(
                tick,
                record.last_input_sequence,
                actor,
                self.residents.inventories.get(&key),
                self.residents.runtimes.get(&key),
                self.residents.mining.get(&key),
                environment,
                biome,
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

    fn resident_biome(&self, dimension: Dimension, position: [f32; 3]) -> Option<domain::BiomeId> {
        let pos = BlockPos::new(
            crate::core::actor_motion::checked_floor(position[0]).ok()?,
            crate::core::actor_motion::checked_floor(position[1]).ok()?,
            crate::core::actor_motion::checked_floor(position[2]).ok()?,
        );
        if !(-64..320).contains(&pos.y()) {
            return None;
        }
        let key = block_key(dimension, pos);
        if self.acquisition.enabled() && !self.acquisition.available(key) {
            return None;
        }
        self.residents.ready.get(&key)?.biome(pos)
    }

    pub fn set_mining_mode(&mut self, session: SessionKey, mode: domain::mining::MiningMode) {
        if mode.is_creative() {
            self.residents.mining_modes.insert(session, mode);
        } else {
            self.residents.mining_modes.remove(&session);
        }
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
            light: &self.residents.light,
            actors: &self.residents.actors,
            runtimes: &self.residents.runtimes,
            mining: &self.residents.mining,
            mining_modes: &self.residents.mining_modes,
            pre_step: &SETTLED_PRE_STEP,
            environment: self.residents.environment.as_ref(),
            containers: &self.residents.containers,
            container_chunks: &self.residents.container_chunks,
            viewers: &self.views,
            drops: &self.residents.drops,
            projectiles: &self.residents.projectiles,
            falling_blocks: &self.residents.falling_blocks,
            primed_tnts: &self.residents.primed_tnts,
            damage_intents: &[],
            metadata: &self.metadata,
            observation_trace: None,
        })
    }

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

    /// Carried gravity block schedule for inspection and seeding.
    pub fn gravity_schedule(&self) -> &GravitySchedule {
        &self.gravity_schedule
    }

    /// Exclusive carried gravity block schedule swapped out by the reducer.
    pub fn gravity_schedule_mut(&mut self) -> &mut GravitySchedule {
        &mut self.gravity_schedule
    }

    pub fn fire_schedule(&self) -> &FireSchedule {
        &self.fire_schedule
    }

    pub fn fire_schedule_mut(&mut self) -> &mut FireSchedule {
        &mut self.fire_schedule
    }
}
