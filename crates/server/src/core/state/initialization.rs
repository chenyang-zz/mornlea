use super::*;

impl AuthorityState {
    pub fn try_new(limits: ServerLimits, world_seed: i64) -> Result<Self, ServerError> {
        let metadata = Self::new_world_metadata(
            domain::WorldGenSettings::with_defaults(world_seed),
            0x9e3779b97f4a7c15,
        )?;
        Self::try_new_with_metadata(limits, metadata)
    }

    pub(crate) fn new_world_metadata(
        generation: domain::WorldGenSettings,
        depths_seed_salt: u64,
    ) -> Result<Metadata, ServerError> {
        let [x, z] = match generation.preset {
            domain::WorldPreset::Default => {
                let params = world::worldgen_params(
                    generation.seed,
                    generation.preset,
                    Dimension::OVERWORLD,
                    true,
                )
                .map_err(|_| ServerError::Internal {
                    invariant: "worldgen parameters",
                })?;
                engine::native::worldgen::overworld_spawn_anchor(&params).ok_or(
                    ServerError::Internal {
                        invariant: "dry overworld spawn anchor",
                    },
                )?
            }
            domain::WorldPreset::Flat => [0, 0],
        };
        Ok(Metadata {
            generation,
            spawn_dimension: i32::from(Dimension::OVERWORLD.get()),
            spawn_anchor: storage::MetadataChunkPos { x, z },
            world_time_ticks: 0,
            day_phase_offset: 0,
            weather_kind: 0,
            weather_ticks_remaining: 0,
            depths_spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
            depths_seed_salt,
            difficulty: 0,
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
        let world_seed = metadata.generation.seed;
        let mut commands = Vec::new();
        commands
            .try_reserve_exact(limits.queued_commands())
            .map_err(|_| ServerError::Capacity {
                resource: Resource::Commands,
                limit: limits.queued_commands(),
                observed: limits.queued_commands(),
            })?;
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
            operators: BTreeSet::new(),
            auto_op_assigned: false,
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
            gravity_schedule: GravitySchedule::new(),
            fire_schedule: FireSchedule::new(),
            residents: ResidentTickState::default(),
            source_player_radius: None,
            source_players: SourcePlayerBook::default(),
            source_companions: SourceCompanionBook::default(),
            passive_snow: PassiveSnowBook::default(),
            session_views: BTreeMap::new(),
            pending_cooldown_clears: Vec::new(),
            trusted_observer_enabled: false,
            trusted_observers: BTreeMap::new(),
            path_scratch: None,
            light_scratch: engine::native::contracts::light::LightFieldScratch::new(),
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::actor_placement::{
        BodySpace, PlacementWorld, SpawnColumn, SpawnTier, body_space, scan_spawn_column,
        support_contact,
    };
    use domain::{BlockPos, ChunkPos};
    use engine::native::{contracts::world::WorldgenOp, worldgen::NativeWorldgen};

    struct GeneratedChunk<'a> {
        chunk: ChunkPos,
        blocks: &'a [u16],
        air: u16,
    }

    impl PlacementWorld for GeneratedChunk<'_> {
        fn ready_revision(&self, key: crate::core::contracts::ChunkKey) -> Option<u64> {
            (key.dimension == Dimension::OVERWORLD && key.pos == self.chunk).then_some(1)
        }

        fn block_at(&self, dimension: Dimension, pos: BlockPos) -> Option<u16> {
            if dimension != Dimension::OVERWORLD
                || pos.x() >> 4 != self.chunk.x()
                || pos.z() >> 4 != self.chunk.z()
            {
                return None;
            }
            if !(domain::MIN_Y..domain::MAX_Y).contains(&pos.y()) {
                return Some(self.air);
            }
            Some(self.blocks[domain::chunk_block_index(pos) as usize])
        }
    }

    #[test]
    fn new_overworld_spawn_anchor_has_dry_ground() {
        let limits = ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap();
        let mut blocks = vec![0; domain::BLOCKS_PER_SECTION * domain::SECTIONS_PER_CHUNK];
        for (seed, expected) in [
            (12345, (6, -2)),
            (42, (-2, 0)),
            (-617, (16, 2)),
            (71239, (19, 28)),
        ] {
            let authority = AuthorityState::try_new(limits, seed).unwrap();
            let anchor = authority.metadata.spawn_anchor;
            assert_eq!((anchor.x, anchor.z), expected, "{seed}");
            let params = world::worldgen_params(
                seed,
                domain::WorldPreset::Default,
                Dimension::OVERWORLD,
                true,
            )
            .unwrap();
            NativeWorldgen
                .generate_chunk(&params, [anchor.x, anchor.z], &mut blocks)
                .unwrap();
            let generated = GeneratedChunk {
                chunk: ChunkPos::new(anchor.x, anchor.z),
                blocks: &blocks,
                air: params.materials().air,
            };
            let column = SpawnColumn {
                x: anchor.x * 16,
                z: anchor.z * 16,
            };
            let spawn = scan_spawn_column(&generated, Dimension::OVERWORLD, column, 1.62)
                .unwrap()
                .site
                .expect("anchor column has a spawn site");
            assert_eq!(spawn.tier, SpawnTier::Dry, "{seed}: {anchor:?}");
            assert_eq!(
                body_space(&generated, Dimension::OVERWORLD, spawn.position).unwrap(),
                BodySpace {
                    free: true,
                    ready: true,
                },
                "{seed}: {anchor:?}"
            );
            let support =
                support_contact(&generated, Dimension::OVERWORLD, spawn.position).unwrap();
            assert!(support.complete && support.any, "{seed}: {anchor:?}");
        }
    }

    #[test]
    fn flat_world_metadata_stores_settings_and_origin_anchor() {
        let settings = domain::WorldGenSettings {
            seed: 99_162_322,
            preset: domain::WorldPreset::Flat,
            generate_structures: false,
            bonus_chest: true,
        };
        let metadata = AuthorityState::new_world_metadata(settings, 0).unwrap();
        assert_eq!(metadata.generation, settings);
        assert_eq!(metadata.spawn_anchor.x, 0);
        assert_eq!(metadata.spawn_anchor.z, 0);
    }
}
