use super::*;
use crate::core::contracts::{
    RuleEffect, RuleTunables, RuleTunablesParts, ServerLimits, TickBudget,
};
use crate::core::state::AuthorityState;
use crate::core::world::ReadyChunk;
use domain::ChunkPos;
use domain::blocks::{BlockState, OAK_LOG, SAPLING, WoodSpecies};
use domain::items::{ITEM_SAPLING, ITEM_STONE};
use storage::{Chunk, ContainerSnapshot, DropSlot, ItemStack, StorageKind};

fn sapling_chunk(root: BlockPos) -> Chunk {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: vec![],
            packed: vec![],
        };
        24
    ];
    for (pos, block) in [
        (root, SAPLING),
        (BlockPos::new(root.x(), root.y() - 1, root.z()), DIRT),
    ] {
        let sec = ((pos.y() + 64) / 16) as usize;
        if sections[sec].kind == StorageKind::Single {
            sections[sec] = ContainerSnapshot {
                kind: StorageKind::Direct,
                bits: 15,
                single: 0,
                palette: vec![],
                packed: vec![0; 1024],
            };
        }
        let idx = (((pos.y() + 64) % 16) * 256 + (pos.z() & 15) * 16 + (pos.x() & 15)) as usize;
        sections[sec].packed[idx / 4] |= u64::from(block) << ((idx % 4) * 15);
    }
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    }
}

#[test]
fn climate_source_anchors() {
    let mut env = EnvironmentState {
        seed: 7,
        next_tick: 0,
        world_time: 7_800,
        day_phase_offset: 0,
        season_offset: 64_200,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    };
    assert_eq!(climate(&env, 64), 30.0);
    assert_eq!(climate(&env, 88), 0.0);
    env.world_time = 4_200;
    env.season_offset = 211_800;
    assert_eq!(climate(&env, 64), -8.0);
    env.world_time = 6_000;
    env.season_offset = 282_000;
    env.weather = Weather::Rain;
    assert_eq!(climate(&env, 69), 0.75);
}

#[test]
fn sapling_grows_on_one_in_seven_and_rejects_one_in_eight_only_roll() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let find_tick = |want_mod7: bool, want_mod8: bool| {
        (0..2048u64)
            .find_map(|tick| {
                let cell = sample_cells(7, tick, key, 8, 1).unwrap()[0];
                let pos = BlockPos::new(
                    i32::from(cell & 15),
                    64 + i32::from(cell >> 8),
                    i32::from((cell >> 4) & 15),
                );
                if !(3..13).contains(&pos.x()) || !(3..13).contains(&pos.z()) {
                    return None;
                }
                let h = roll(7, tick, Dimension::OVERWORLD, pos, SAPLING_GROWTH_SALT);
                (h.is_multiple_of(7) == want_mod7 && ((h & 7) == 0) == want_mod8)
                    .then_some((tick, pos))
            })
            .expect("matching sapling roll")
    };
    let run_sapling = |tick, pos| {
        let mut state = AuthorityState::try_new(
            ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            0,
        )
        .unwrap();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, sapling_chunk(pos)).unwrap());
        let mut env = EnvironmentState {
            seed: 7,
            next_tick: tick,
            world_time: 6_000,
            day_phase_offset: 0,
            season_offset: 66_000,
            weather: Weather::Clear,
            weather_remaining: 0,
            difficulty: 0,
            tunables: RuleTunables::source_defaults(),
        };
        env.tunables = RuleTunables::try_new(RuleTunablesParts {
            physics: env.tunables.physics(),
            eating_ticks: 32,
            furnace_burn_ticks: 1600,
            furnace_smelt_ticks: 200,
            fluid_delay: 5,
            random_attempts: 1,
            interaction_reach: 6.0,
            eye_height: 1.62,
            drop_pickup_delay_ticks: 10,
            player_drop_pickup_delay_ticks: 40,
            drop_lifetime_ticks: 6000,
        })
        .unwrap();
        ctx.stage(RuleEffect::Environment(env)).unwrap();
        advance(&mut ctx, &[key]).unwrap();
        ctx.read().block(Dimension::OVERWORLD, pos)
    };
    let (mod7_tick, mod7_pos) = find_tick(true, false);
    let (mod8_tick, mod8_pos) = find_tick(false, true);
    assert_eq!(run_sapling(mod7_tick, mod7_pos), Some(OAK_LOG));
    assert_eq!(run_sapling(mod8_tick, mod8_pos), Some(SAPLING));
}

#[test]
fn section_mask_falls_back_when_unregistered_write_invalidates_estimate() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let empty = Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: vec![],
                packed: vec![],
            };
            24
        ],
        biomes: storage::uniform_biome_sections(0),
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    };
    let mut ready = ReadyChunk::try_new(key, 1, 1, empty).unwrap();
    assert_eq!(ready.random_tick_section_mask(false, |_, _| true), 0);
    ready.set_block(BlockPos::new(0, 64, 0), domain::blocks::BLOCK_ID_MAX);
    assert_eq!(
        ready.random_tick_section_mask(false, |_, _| false),
        (1u32 << 24) - 1
    );
}

#[test]
fn section_mask_respects_biome_precipitation_and_temperature_offset() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let stone_at_y63 = |biomes: Vec<storage::BiomeSnapshot>| {
        let mut sections = vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: vec![],
                packed: vec![],
            };
            24
        ];
        sections[7] = ContainerSnapshot {
            kind: StorageKind::Direct,
            bits: 15,
            single: 0,
            palette: vec![],
            packed: vec![0; 1024],
        };
        let index = 15 * 256;
        sections[7].packed[index / 4] |= u64::from(domain::blocks::STONE) << ((index % 4) * 15);
        ReadyChunk::try_new(
            key,
            1,
            1,
            Chunk {
                sections,
                biomes,
                drops: vec![Default::default(); 32],
                furnaces: vec![Default::default(); 32],
                chests: vec![Default::default(); 16],
            },
        )
        .unwrap()
    };

    let desert = stone_at_y63(storage::uniform_biome_sections(
        domain::BiomeId::DESERT.get(),
    ));
    assert_eq!(desert.section_min_precip_temp_offset_c(7), None);
    assert_eq!(desert.random_tick_section_mask(true, |_, _| true), 0);

    let plains = stone_at_y63(storage::uniform_biome_sections(
        domain::BiomeId::PLAINS.get(),
    ));
    assert_eq!(plains.section_min_precip_temp_offset_c(7), Some(0));
    assert_eq!(
        plains.random_tick_section_mask(true, |_, offset| 10 + i32::from(offset) <= 0),
        0
    );

    let snowy = stone_at_y63(storage::uniform_biome_sections(
        domain::BiomeId::SNOWY_PLAINS.get(),
    ));
    assert_eq!(snowy.section_min_precip_temp_offset_c(7), Some(-18));
    assert_eq!(
        snowy.random_tick_section_mask(true, |_, offset| 10 + i32::from(offset) <= 0),
        1u32 << 7
    );

    let mut mixed_cells = [domain::BiomeId::DESERT.get(); domain::BIOMES_PER_SECTION];
    mixed_cells[17] = domain::BiomeId::MOUNTAINS.get();
    let mut mixed_biomes = storage::uniform_biome_sections(domain::BiomeId::DESERT.get());
    mixed_biomes[7] = storage::BiomeSnapshot::Dense(Box::new(mixed_cells));
    let mixed = stone_at_y63(mixed_biomes);
    assert_eq!(mixed.section_min_precip_temp_offset_c(7), Some(-10));

    let mut upper_snow_biomes = storage::uniform_biome_sections(domain::BiomeId::DESERT.get());
    upper_snow_biomes[8] = storage::BiomeSnapshot::Single(domain::BiomeId::SNOWY_PLAINS.get());
    let upper_snow = stone_at_y63(upper_snow_biomes);
    assert_eq!(
        upper_snow.random_tick_section_mask(true, |_, offset| 10 + i32::from(offset) <= 0),
        1u32 << 7
    );
}

fn leaf_decay_chunk(pos: BlockPos, block: u16, occupied_slots: usize) -> Chunk {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: vec![],
            packed: vec![],
        };
        24
    ];
    let sec = ((pos.y() + 64) / 16) as usize;
    sections[sec] = ContainerSnapshot {
        kind: StorageKind::Direct,
        bits: 15,
        single: 0,
        palette: vec![],
        packed: vec![0; 1024],
    };
    let idx = (((pos.y() + 64) % 16) * 256 + (pos.z() & 15) * 16 + (pos.x() & 15)) as usize;
    sections[sec].packed[idx / 4] |= u64::from(block) << ((idx % 4) * 15);
    let mut drops = vec![DropSlot::default(); 32];
    for (i, slot) in drops.iter_mut().take(occupied_slots).enumerate() {
        *slot = DropSlot {
            generation: i as u32 + 1,
            active: true,
            stack: ItemStack {
                components: None,
                item: ITEM_STONE,
                count: 64,
                durability: 0,
            },
            block_index: 0,
            age_ticks: 0,
            pickup_delay_ticks: 0,
        };
    }
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops,
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    }
}

#[test]
fn decaying_leaf_rolling_sapling_is_preserved_when_drop_slots_are_full_and_retries() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let decaying_leaf = BlockState::leaves(7, false).unwrap().id();
    let find_tick = |want_sapling_only: bool| {
        (0..4096u64)
            .find_map(|tick| {
                let cell = sample_cells(7, tick, key, 8, 1).unwrap()[0];
                let pos = BlockPos::new(
                    i32::from(cell & 15),
                    64 + i32::from(cell >> 8),
                    i32::from((cell >> 4) & 15),
                );
                let drops = crate::rules::harvest::leaf_drops(WoodSpecies::Oak, 7, 0, pos);
                let matched = if want_sapling_only {
                    drops.len() == 1 && drops[0].item == ITEM_SAPLING
                } else {
                    drops.is_empty()
                };
                matched.then_some((tick, pos))
            })
            .expect("matching leaf drop roll")
    };
    let run_decay = |tick, pos, occupied_slots| {
        let mut state = AuthorityState::try_new(
            ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            0,
        )
        .unwrap();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(
                key,
                1,
                1,
                leaf_decay_chunk(pos, decaying_leaf, occupied_slots),
            )
            .unwrap(),
        );
        let mut env = EnvironmentState {
            seed: 7,
            next_tick: tick,
            world_time: 6_000,
            day_phase_offset: 0,
            season_offset: 66_000,
            weather: Weather::Clear,
            weather_remaining: 0,
            difficulty: 0,
            tunables: RuleTunables::source_defaults(),
        };
        env.tunables = RuleTunables::try_new(RuleTunablesParts {
            physics: env.tunables.physics(),
            eating_ticks: 32,
            furnace_burn_ticks: 1600,
            furnace_smelt_ticks: 200,
            fluid_delay: 5,
            random_attempts: 1,
            interaction_reach: 6.0,
            eye_height: 1.62,
            drop_pickup_delay_ticks: 10,
            player_drop_pickup_delay_ticks: 40,
            drop_lifetime_ticks: 6000,
        })
        .unwrap();
        ctx.stage(RuleEffect::Environment(env)).unwrap();
        let report = advance(&mut ctx, &[key]).unwrap();
        let block = ctx.read().block(Dimension::OVERWORLD, pos);
        let sapling_counts: Vec<u8> = ctx
            .read()
            .drops(key)
            .iter()
            .filter(|d| d.stack.item == ITEM_SAPLING)
            .map(|d| d.stack.count)
            .collect();
        (report, block, sapling_counts)
    };

    let (tick, pos) = find_tick(true);
    let (no_drop_tick, no_drop_pos) = find_tick(false);

    let (full_report, full_block, full_saplings) = run_decay(tick, pos, 32);
    assert_eq!(full_report.applied, 0);
    assert_eq!(full_block, Some(decaying_leaf));
    assert!(full_saplings.is_empty());

    let (retry_report, retry_block, retry_saplings) = run_decay(tick, pos, 31);
    assert_eq!(retry_report.applied, 1);
    assert_eq!(retry_block, Some(AIR));
    assert_eq!(retry_saplings, vec![1]);

    let (no_drop_report, no_drop_block, no_drop_saplings) =
        run_decay(no_drop_tick, no_drop_pos, 32);
    assert_eq!(no_drop_report.applied, 1);
    assert_eq!(no_drop_block, Some(AIR));
    assert!(no_drop_saplings.is_empty());
}
