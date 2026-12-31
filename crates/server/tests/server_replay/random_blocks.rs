use domain::{BlockPos, ChunkPos, Dimension, Season, Weather, WorldState, WorldStateParts};
use server::contracts::{
    ChunkKey, EnvironmentState, FixtureState, PhaseReport, RuleCall, RuleEffect, RulePhase,
    RuleTunables, RuleTunablesParts, ServerLimits, TickBudget,
};
use server::core::world::ReadyChunk;
use server::rules::random_blocks;
use server::state::{AuthorityState, TickContext};
use storage::{Chunk, ContainerSnapshot, StorageKind};

fn key() -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    }
}
fn neighbor_key() -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(1, 0),
    }
}
fn chunk(cells: &[(BlockPos, u16)]) -> Chunk {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: vec![],
            packed: vec![]
        };
        24
    ];
    for (pos, block) in cells {
        let section = ((pos.y() + 64) / 16) as usize;
        if sections[section].kind == StorageKind::Single {
            sections[section] = ContainerSnapshot {
                kind: StorageKind::Direct,
                bits: 15,
                single: 0,
                palette: vec![],
                packed: vec![0; 1024],
            };
        }
        let index = (((pos.y() + 64) % 16) * 256 + (pos.z() & 15) * 16 + (pos.x() & 15)) as usize;
        sections[section].packed[index / 4] |= u64::from(*block) << ((index % 4) * 15);
    }
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        furnaces: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        chests: std::iter::repeat_with(|| Default::default())
            .take(16)
            .collect(),
    }
}
fn tunables(attempts: u8) -> RuleTunables {
    RuleTunables::try_new(RuleTunablesParts {
        physics: RuleTunables::source_defaults().physics(),
        eating_ticks: 32,
        furnace_burn_ticks: 1600,
        furnace_smelt_ticks: 200,
        fluid_delay: 5,
        random_attempts: attempts,
        interaction_reach: 6.0,
        eye_height: 1.62,
        drop_pickup_delay_ticks: 10,
        player_drop_pickup_delay_ticks: 40,
        drop_lifetime_ticks: 6000,
    })
    .unwrap()
}
fn environment(tick: u64, attempts: u8) -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: tick,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: tunables(attempts),
    }
}
fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap()
}
fn world() -> WorldState {
    WorldState::try_new(WorldStateParts {
        day_phase_offset: 0,
        world_time_ticks: 0,
        weather: Weather::Clear,
        season: Season::Spring,
        season_progress: 0,
        temperature: 0,
    })
    .unwrap()
}
fn snapshot_run(
    chunks: &[(ChunkKey, Vec<(BlockPos, u16)>)],
    env: EnvironmentState,
    active: &[ChunkKey],
) -> (FixtureState, PhaseReport) {
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    for (chunk_key, cells) in chunks {
        ctx.preload_ready_chunk(ReadyChunk::try_new(*chunk_key, 1, 1, chunk(cells)).unwrap());
    }
    ctx.stage(RuleEffect::Environment(env)).unwrap();
    let report = random_blocks::advance(&mut ctx, active).unwrap();
    (ctx.snapshot_state(world()), report)
}
fn sampled_position(tick: u64, section: u8, attempts: u8) -> BlockPos {
    sampled_at_key(tick, key(), section, attempts)
}
fn sampled_at_key(tick: u64, chunk_key: ChunkKey, section: u8, attempts: u8) -> BlockPos {
    let index = random_blocks::sample_cells(7, tick, chunk_key, section, attempts).unwrap()[0];
    BlockPos::new(
        chunk_key.pos.x() * 16 + i32::from(index & 15),
        -64 + i32::from(section) * 16 + i32::from(index >> 8),
        chunk_key.pos.z() * 16 + i32::from((index >> 4) & 15),
    )
}
fn run_at(
    cells: &[(BlockPos, u16)],
    env: EnvironmentState,
    inspect: BlockPos,
) -> (Option<u16>, PhaseReport) {
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    ctx.preload_ready_chunk(ReadyChunk::try_new(key(), 1, 1, chunk(cells)).unwrap());
    ctx.stage(RuleEffect::Environment(env)).unwrap();
    let report = random_blocks::advance(&mut ctx, &[key(), key()]).unwrap();
    (ctx.read().block(Dimension::OVERWORLD, inspect), report)
}
fn run_with_neighbor(
    cells: &[(BlockPos, u16)],
    env: EnvironmentState,
    inspect: BlockPos,
) -> (Option<u16>, PhaseReport) {
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    ctx.preload_ready_chunk(ReadyChunk::try_new(key(), 1, 1, chunk(cells)).unwrap());
    ctx.preload_ready_chunk(ReadyChunk::try_new(neighbor_key(), 1, 1, chunk(&[])).unwrap());
    ctx.stage(RuleEffect::Environment(env)).unwrap();
    let report = random_blocks::advance(&mut ctx, &[key()]).unwrap();
    (ctx.read().block(Dimension::OVERWORLD, inspect), report)
}

#[test]
fn sampler_kat_and_endpoints() {
    let key = ChunkKey {
        dimension: Dimension::DEPTHS,
        pos: ChunkPos::new(5, -7),
    };
    assert_eq!(
        random_blocks::sample_cells(-42, 777, key, 9, 8).unwrap(),
        [3835, 318, 2309, 2970, 832, 2023, 3058, 3225]
    );
    assert!(
        random_blocks::sample_cells(-42, 777, key, 9, 0)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        random_blocks::sample_cells(-42, 777, key, 9, 64)
            .unwrap()
            .len(),
        64
    );
    assert!(random_blocks::sample_cells(-42, 777, key, 9, 65).is_err());
    assert!(random_blocks::sample_cells(-42, 777, key, 24, 1).is_err());
}

#[test]
fn sampled_crop_grows_once_and_mature_stays() {
    let (tick, pos) = (0..512)
        .find_map(|tick| {
            let pos = sampled_position(tick, 8, 1);
            let below = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
            (run_at(&[(pos, 37), (below, 36)], environment(tick, 1), pos).0 == Some(38))
                .then_some((tick, pos))
        })
        .expect("crop growth roll must hit in bounded search");
    let below = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(key(), 1, 1, chunk(&[(pos, 37), (below, 36)])).unwrap(),
    );
    ctx.stage(RuleEffect::Environment(environment(tick, 1)))
        .unwrap();
    let report = random_blocks::advance(&mut ctx, &[key()]).unwrap();
    let expected_sections = if pos.y() == 64 { 2 } else { 1 };
    assert_eq!(report.examined, expected_sections);
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, pos), Some(38));
    assert_eq!(report.applied, 1);
}

#[test]
fn unavailable_and_extreme_keys_are_refused_without_writes() {
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    ctx.stage(RuleEffect::Environment(environment(1, 1)))
        .unwrap();
    assert_eq!(
        random_blocks::advance(&mut ctx, &[key(), key()])
            .unwrap()
            .examined,
        0
    );
    let extreme = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(i32::MAX, 0),
    };
    assert!(random_blocks::advance(&mut ctx, &[key(), extreme]).is_err());
}

#[test]
fn all_crop_families_require_sky_and_follow_horizon_speed() {
    for (start, mature) in [(37, 44), (46, 53), (54, 61)] {
        let (tick, pos) = (0..512)
            .find_map(|tick| {
                let pos = sampled_position(tick, 8, 1);
                let below = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
                (run_at(&[(pos, start), (below, 36)], environment(tick, 1), pos).0
                    == Some(start + 1))
                .then_some((tick, pos))
            })
            .expect("crop growth roll must hit in bounded search");
        let below = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
        let roof = BlockPos::new(pos.x(), pos.y() + 2, pos.z());
        assert_eq!(
            run_at(&[(pos, start), (below, 36)], environment(tick, 1), pos).0,
            Some(start + 1)
        );
        assert_eq!(
            run_at(&[(pos, mature), (below, 36)], environment(tick, 1), pos).0,
            Some(mature)
        );
        assert_eq!(
            run_at(
                &[(pos, start), (below, 36), (roof, 2)],
                environment(tick, 1),
                pos
            )
            .0,
            Some(start)
        );
    }
}

#[test]
fn snow_grows_caps_and_melts_under_roof() {
    let tick = 2;
    let ground = sampled_position(tick, 8, 1);
    let layer = BlockPos::new(ground.x(), ground.y() + 1, ground.z());
    let roof = BlockPos::new(ground.x(), ground.y() + 2, ground.z());
    let mut cold = environment(tick, 1);
    cold.weather = Weather::Rain;
    cold.season_offset = 216_000;
    cold.world_time = 6_000;
    assert_eq!(run_at(&[(ground, 4)], cold.clone(), layer).0, Some(85));
    assert_eq!(
        run_at(&[(ground, 4), (layer, 85)], cold.clone(), layer).0,
        Some(86)
    );
    assert_eq!(
        run_at(&[(ground, 4), (layer, 88)], cold.clone(), layer).0,
        Some(88)
    );
    assert_eq!(
        run_at(&[(ground, 4), (roof, 2)], cold.clone(), layer).0,
        Some(0)
    );
    let mut hot = environment(tick, 1);
    hot.world_time = 6_000;
    hot.season_offset = 66_000;
    assert_eq!(
        run_at(&[(ground, 4), (layer, 86), (roof, 2)], hot, layer).0,
        Some(85)
    );
}

#[test]
fn canopy_snow_thaws_without_accumulating() {
    let tick = 2;
    let crown = sampled_position(tick, 8, 1);
    let layer = BlockPos::new(crown.x(), crown.y() + 1, crown.z());
    let mut hot = environment(tick, 1);
    hot.world_time = 6_000;
    hot.season_offset = 66_000;
    let mut cold = hot.clone();
    cold.weather = Weather::Rain;
    cold.season_offset = 216_000;
    for block in [17, 19] {
        let snow = |id, env| run_at(&[(crown, block), (layer, id)], env, layer).0;
        assert_eq!(snow(85, hot.clone()), Some(0));
        assert_eq!(snow(88, hot.clone()), Some(87));
        assert_eq!(snow(0, cold.clone()), Some(0));
        assert_eq!(snow(85, cold.clone()), Some(85));
    }
}

#[test]
fn snow_holds_inside_temperature_band() {
    let (tick, ground) = (0..128)
        .find_map(|tick| {
            let pos = sampled_position(tick, 8, 1);
            (pos.y() == 68).then_some((tick, pos))
        })
        .expect("sample must reach the hold-band height");
    let layer = BlockPos::new(ground.x(), 69, ground.z());
    let mut hold = environment(tick, 1);
    hold.world_time = 6_000;
    hold.season_offset = 282_000;
    hold.weather = Weather::Rain;
    assert_eq!(run_at(&[(ground, 4), (layer, 86)], hold, layer).0, Some(86));
}

#[test]
fn cold_rain_snow_accumulates_in_overworld_but_not_depths() {
    let tick = 2;
    let ground = sampled_position(tick, 8, 1);
    let layer = BlockPos::new(ground.x(), ground.y() + 1, ground.z());
    let depths_key = ChunkKey {
        dimension: Dimension::DEPTHS,
        pos: ChunkPos::new(0, 0),
    };
    let depths_ground = sampled_at_key(tick, depths_key, 8, 1);
    let depths_layer = BlockPos::new(depths_ground.x(), depths_ground.y() + 1, depths_ground.z());
    let mut cold = environment(tick, 1);
    cold.weather = Weather::Rain;
    cold.season_offset = 216_000;
    cold.world_time = 6_000;

    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    ctx.preload_ready_chunk(ReadyChunk::try_new(key(), 1, 1, chunk(&[(ground, 4)])).unwrap());
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(depths_key, 1, 1, chunk(&[(depths_ground, 4)])).unwrap(),
    );
    ctx.stage(RuleEffect::Environment(cold)).unwrap();
    let report = random_blocks::advance(&mut ctx, &[key(), depths_key]).unwrap();
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, layer), Some(85));
    assert_eq!(ctx.read().block(Dimension::DEPTHS, depths_layer), Some(0));
    assert_eq!(report.applied, 1);
}

#[test]
fn repeated_sample_reads_new_layer_and_height() {
    let (tick, ground) = (0..128)
        .find_map(|tick| {
            let cells = random_blocks::sample_cells(7, tick, key(), 8, 64).unwrap();
            let repeated = cells
                .iter()
                .copied()
                .find(|cell| cells.iter().filter(|other| *other == cell).count() == 2)?;
            Some((
                tick,
                BlockPos::new(
                    i32::from(repeated & 15),
                    64 + i32::from(repeated >> 8),
                    i32::from((repeated >> 4) & 15),
                ),
            ))
        })
        .expect("64 samples should repeat a cell twice");
    let layer = BlockPos::new(ground.x(), ground.y() + 1, ground.z());
    let mut cold = environment(tick, 64);
    cold.weather = Weather::Rain;
    cold.season_offset = 216_000;
    cold.world_time = 6_000;
    let (block, report) = run_at(&[(ground, 4)], cold, layer);
    assert_eq!(block, Some(86));
    assert_eq!(report.applied, 2);
}

#[test]
fn dry_farmland_reverts_when_dry_and_clear_overhead() {
    let tick = 1;
    let pos = sampled_position(tick, 8, 1);
    assert_eq!(run_at(&[(pos, 35)], environment(tick, 1), pos).0, Some(3));
    let above = BlockPos::new(pos.x(), pos.y() + 1, pos.z());
    assert_eq!(
        run_at(&[(pos, 35), (above, 37)], environment(tick, 1), pos).0,
        Some(35)
    );
}

#[test]
fn grass_spreads_to_dirt_including_slopes_and_decays_under_opaque_cover() {
    let (tick, pos, target) = (0..512)
        .find_map(|tick| {
            let pos = sampled_position(tick, 8, 1);
            if !(1..15).contains(&pos.x())
                || !(1..15).contains(&pos.z())
                || !(67..79).contains(&pos.y())
            {
                return None;
            }
            let slope_target = BlockPos::new(pos.x() + 1, pos.y() - 1, pos.z());
            (run_at(
                &[(pos, 4), (slope_target, 3)],
                environment(tick, 1),
                slope_target,
            )
            .0 == Some(4))
            .then_some((tick, pos, slope_target))
        })
        .expect("grass spread roll must hit a slope dirt neighbor in bounded search");
    let grass_roof = BlockPos::new(pos.x(), pos.y() + 2, pos.z());
    let target_cover = BlockPos::new(target.x(), target.y() + 1, target.z());
    assert_eq!(
        run_at(
            &[(pos, 4), (target, 3), (grass_roof, 2)],
            environment(tick, 1),
            target
        )
        .0,
        Some(3)
    );
    assert_eq!(
        run_at(
            &[(pos, 4), (target, 3), (target_cover, 2)],
            environment(tick, 1),
            target
        )
        .0,
        Some(3)
    );
    let direct_cover = BlockPos::new(pos.x(), pos.y() + 1, pos.z());
    assert_eq!(
        run_at(&[(pos, 4), (direct_cover, 2)], environment(tick, 1), pos).0,
        Some(3)
    );
    assert_eq!(
        run_at(&[(pos, 4), (direct_cover, 27)], environment(tick, 1), pos).0,
        Some(3)
    );
    for transparent in [19, 20, 28, 85] {
        assert_eq!(
            run_at(
                &[(pos, 4), (direct_cover, transparent)],
                environment(tick, 1),
                pos
            )
            .0,
            Some(4),
            "grass survives under {transparent}"
        );
    }
}

#[test]
fn grass_spreads_across_ready_chunk_boundary_and_ignores_unready_neighbor() {
    let (tick, pos) = (0..4096)
        .find_map(|tick| {
            let pos = sampled_position(tick, 8, 1);
            if pos.x() != 15 || !(1..15).contains(&pos.z()) {
                return None;
            }
            let east = BlockPos::new(16, pos.y(), pos.z());
            let mut state = authority();
            let mut ctx = TickContext::harness(&mut state, TickBudget::full());
            ctx.preload_ready_chunk(ReadyChunk::try_new(key(), 1, 1, chunk(&[(pos, 4)])).unwrap());
            ctx.preload_ready_chunk(
                ReadyChunk::try_new(neighbor_key(), 1, 1, chunk(&[(east, 3)])).unwrap(),
            );
            ctx.stage(RuleEffect::Environment(environment(tick, 1)))
                .unwrap();
            random_blocks::advance(&mut ctx, &[key()]).unwrap();
            (ctx.read().block(Dimension::OVERWORLD, east) == Some(4)).then_some((tick, pos))
        })
        .expect("grass roll should spread across east chunk boundary");
    assert_eq!(run_at(&[(pos, 4)], environment(tick, 1), pos).0, Some(4));
}

#[test]
fn zero_attempts_leave_sampled_world_unchanged() {
    let pos = sampled_position(1, 8, 1);
    let below = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
    let (block, report) = run_at(&[(pos, 37), (below, 36)], environment(1, 0), pos);
    assert_eq!(block, Some(37));
    assert_eq!(report.examined, 0);
    assert_eq!(report.applied, 0);
}

#[test]
fn same_fixture_seed_tick_and_active_set_repeat_full_snapshot() {
    let (tick, crop) = (0..512)
        .find_map(|tick| {
            let pos = sampled_position(tick, 8, 1);
            let support = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
            (run_at(&[(pos, 37), (support, 36)], environment(tick, 1), pos).0 == Some(38))
                .then_some((tick, pos))
        })
        .expect("crop roll must hit in bounded search");
    let support = BlockPos::new(crop.x(), crop.y() - 1, crop.z());
    let fixtures = vec![(key(), vec![(crop, 37), (support, 36)])];
    let env = environment(tick, 1);
    let first = snapshot_run(&fixtures, env.clone(), &[key()]);
    let second = snapshot_run(&fixtures, env, &[key()]);
    assert_eq!(first.1.applied, 1);
    assert_eq!(first.1, second.1);
    assert_eq!(first.0, second.0);
}

#[test]
fn two_ready_keys_permutation_and_duplicates_repeat_full_snapshot() {
    let (tick, first_crop, second_crop) = (0..1024)
        .find_map(|tick| {
            let first = sampled_at_key(tick, key(), 8, 1);
            let second = sampled_at_key(tick, neighbor_key(), 8, 1);
            let first_support = BlockPos::new(first.x(), first.y() - 1, first.z());
            let second_support = BlockPos::new(second.x(), second.y() - 1, second.z());
            let fixtures = vec![
                (key(), vec![(first, 37), (first_support, 36)]),
                (neighbor_key(), vec![(second, 46), (second_support, 36)]),
            ];
            let (_, report) =
                snapshot_run(&fixtures, environment(tick, 1), &[key(), neighbor_key()]);
            (report.applied == 2).then_some((tick, first, second))
        })
        .expect("both crop rolls must hit in bounded search");
    let first_support = BlockPos::new(first_crop.x(), first_crop.y() - 1, first_crop.z());
    let second_support = BlockPos::new(second_crop.x(), second_crop.y() - 1, second_crop.z());
    let fixtures = vec![
        (key(), vec![(first_crop, 37), (first_support, 36)]),
        (
            neighbor_key(),
            vec![(second_crop, 46), (second_support, 36)],
        ),
    ];
    let env = environment(tick, 1);
    let sorted = snapshot_run(&fixtures, env.clone(), &[key(), neighbor_key()]);
    let permuted = snapshot_run(
        &fixtures,
        env,
        &[neighbor_key(), key(), neighbor_key(), key()],
    );
    let expected_sections =
        usize::from(first_crop.y() == 64) + 1 + usize::from(second_crop.y() == 64) + 1;
    assert_eq!(sorted.1.examined, expected_sections);
    assert_eq!(sorted.1.applied, 2);
    assert_eq!(sorted.1, permuted.1);
    assert_eq!(sorted.0, permuted.0);
}

#[test]
fn malformed_batch_does_not_advance() {
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    ctx.stage(RuleEffect::Environment(environment(1, 64)))
        .unwrap();
    let report = random_blocks::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::Support,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .unwrap();
    assert_eq!(report.examined, 0);
    assert_eq!(report.applied, 0);
}

#[test]
fn sapling_uses_native_tree_and_aborts_on_obstruction() {
    let (tick, pos) = (0..512)
        .find_map(|tick| {
            let pos = sampled_position(tick, 8, 1);
            if !(3..13).contains(&pos.x()) || !(3..13).contains(&pos.z()) {
                return None;
            }
            let below = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
            let result = run_at(&[(pos, 89), (below, 3)], environment(tick, 1), pos).0;
            (result == Some(17)).then_some((tick, pos))
        })
        .expect("source sapling roll must hit in bounded search");
    let below = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
    let trunk = BlockPos::new(pos.x(), pos.y() + 1, pos.z());
    assert_eq!(
        run_at(
            &[(pos, 89), (below, 3), (trunk, 2)],
            environment(tick, 1),
            pos
        )
        .0,
        Some(89)
    );
}

#[test]
fn sapling_root_height_bound_is_exclusive() {
    let (tick, root) = (0..4096)
        .find_map(|tick| {
            let pos = sampled_position(tick, 23, 1);
            if pos.y() != 311 || !(3..13).contains(&pos.x()) || !(3..13).contains(&pos.z()) {
                return None;
            }
            let below = BlockPos::new(pos.x(), 310, pos.z());
            (run_at(&[(pos, 89), (below, 3)], environment(tick, 1), pos).0 == Some(17))
                .then_some((tick, pos))
        })
        .expect("root at the maximum allowed height should grow on a source roll");
    assert_eq!(
        run_at(
            &[(root, 89), (BlockPos::new(root.x(), 310, root.z()), 3)],
            environment(tick, 1),
            root
        )
        .0,
        Some(17)
    );
    let (tick, too_high) = (0..512)
        .find_map(|tick| {
            let pos = sampled_position(tick, 23, 1);
            (pos.y() == 312 && (3..13).contains(&pos.x()) && (3..13).contains(&pos.z()))
                .then_some((tick, pos))
        })
        .expect("sample should reach the rejected root height");
    assert_eq!(
        run_at(
            &[
                (too_high, 89),
                (BlockPos::new(too_high.x(), 311, too_high.z()), 3)
            ],
            environment(tick, 1),
            too_high
        )
        .0,
        Some(89)
    );
}

#[test]
fn tree_cross_chunk_requires_all_targets_ready() {
    let (tick, root) = (0..4096)
        .find_map(|tick| {
            let pos = sampled_position(tick, 8, 1);
            if pos.x() != 15 || !(3..13).contains(&pos.z()) {
                return None;
            }
            let below = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
            (run_with_neighbor(&[(pos, 89), (below, 3)], environment(tick, 1), pos).0 == Some(17))
                .then_some((tick, pos))
        })
        .expect("source roll should grow a boundary tree with both chunks ready");
    let below = BlockPos::new(root.x(), root.y() - 1, root.z());
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(key(), 1, 1, chunk(&[(root, 89), (below, 3)])).unwrap(),
    );
    ctx.stage(RuleEffect::Environment(environment(tick, 1)))
        .unwrap();
    let before = ctx.snapshot_state(world());
    let report = random_blocks::advance(&mut ctx, &[key()]).unwrap();
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, root), Some(89));
    assert_eq!(report.applied, 0);
    assert_eq!(ctx.snapshot_state(world()), before);
}

#[test]
fn biome_controls_snow_accumulation_and_desert_dryness() {
    let run_biome = |cells: &[(BlockPos, u16)],
                     biome: domain::BiomeId,
                     env: EnvironmentState,
                     inspect: BlockPos| {
        let mut c = chunk(cells);
        c.biomes = storage::uniform_biome_sections(biome.get());
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.preload_ready_chunk(ReadyChunk::try_new(key(), 1, 1, c).unwrap());
        ctx.stage(RuleEffect::Environment(env)).unwrap();
        random_blocks::advance(&mut ctx, &[key()]).unwrap();
        ctx.read().block(Dimension::OVERWORLD, inspect)
    };

    let (tick_y63, ground_y63) = (0..512)
        .find_map(|tick| {
            let pos = sampled_position(tick, 7, 1);
            (pos.y() == 63).then_some((tick, pos))
        })
        .expect("section 7 sample at y=63");
    let above_y64 = BlockPos::new(ground_y63.x(), 64, ground_y63.z());
    let mut spring_rain = environment(tick_y63, 1);
    spring_rain.world_time = 6_000;
    spring_rain.season_offset = 282_000;
    spring_rain.weather = Weather::Rain;
    assert_eq!(
        run_biome(
            &[(ground_y63, 2)],
            domain::BiomeId::PLAINS,
            spring_rain.clone(),
            above_y64
        ),
        Some(0),
        "plains at y=64 is above freezing during spring rain"
    );
    assert_eq!(
        run_biome(
            &[(ground_y63, 2)],
            domain::BiomeId::SNOWY_PLAINS,
            spring_rain.clone(),
            above_y64
        ),
        Some(85),
        "snowy plains accumulates snow on stone at y=64 during spring rain"
    );
    assert_eq!(
        run_biome(
            &[(ground_y63, 2)],
            domain::BiomeId::DESERT,
            spring_rain,
            above_y64
        ),
        Some(0),
        "desert never accumulates snow"
    );

    let tick_high = 2;
    let ground_high = sampled_position(tick_high, 11, 1);
    let above_high = BlockPos::new(ground_high.x(), ground_high.y() + 1, ground_high.z());
    let mut winter_rain = environment(tick_high, 1);
    winter_rain.world_time = 6_000;
    winter_rain.season_offset = 216_000;
    winter_rain.weather = Weather::Rain;
    assert_eq!(
        run_biome(
            &[(ground_high, 4)],
            domain::BiomeId::DESERT,
            winter_rain.clone(),
            above_high
        ),
        Some(0),
        "desert never accumulates snow even at freezing winter altitude"
    );
    let ground_low = sampled_position(tick_high, 8, 1);
    let above_low = BlockPos::new(ground_low.x(), ground_low.y() + 1, ground_low.z());
    assert_eq!(
        run_biome(
            &[(ground_low, 4), (above_low, 85)],
            domain::BiomeId::DESERT,
            winter_rain,
            above_low
        ),
        Some(0),
        "existing snow melts in desert when temperature exceeds 2 C"
    );
}
