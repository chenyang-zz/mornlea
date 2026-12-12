use super::*;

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

    pub(super) fn initial_environment(&self, tunables: RuleTunables) -> EnvironmentState {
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
}
