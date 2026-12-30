use super::*;
use domain::blocks::{
    AIR, ANVIL, BARRIER, BASALT, BEDROCK, BLOCK_ID_MAX, BLUE_ICE, BOOKSHELF, BlockState, CACTUS,
    CAMPFIRE, CHEST, CHIPPED_ANVIL, CLAY, COAL_ORE, COBBLESTONE, COMPOSTER, CRYING_OBSIDIAN,
    DAMAGED_ANVIL, DANDELION, DEEPSLATE, DIRT, DRAGON_EGG, DyeColor, ENCHANTING_TABLE,
    FARMLAND_DRY, FIRE, FURNACE, GLASS, GLOWSTONE, GRASS, GRAVEL, IRON_BLOCK, JACK_O_LANTERN,
    LADDER, LANTERN, LAVA_FALLING, LAVA_SOURCE, LEAVES, LIGHT_BLOCK, MAGMA_BLOCK, MELON,
    NETHERRACK, OAK_LOG, OAK_PLANKS, OAK_SIGN, OAK_SLAB, OAK_STAIRS, OBSIDIAN, POINTED_DRIPSTONE,
    PUMPKIN, RED_SAND, REDSTONE_LAMP, REDSTONE_TORCH, SAND, SANDSTONE, SEA_LANTERN, SHORT_GRASS,
    SHROOMLIGHT, SNOW_BLOCK, SNOW_LAYER_1, SOUL_CAMPFIRE, SOUL_FIRE, SOUL_LANTERN, SOUL_SOIL,
    SOUL_TORCH, STONE, SlabType, TNT, TORCH_STANDING, WATER_FALLING, WATER_SOURCE, WHEAT_FIRST,
    WHITE_CARPET, WHITE_CONCRETE, WHITE_CONCRETE_POWDER, WHITE_WOOL, WoodSpecies, state_of,
};

#[test]
fn blast_resistance_matches_horizon_table_waterlogging_and_unknown_blocks() {
    assert_eq!(block_blast_resistance(AIR), None);
    assert_eq!(block_blast_resistance(BLOCK_ID_MAX), Some(3_600_000.0));
    assert_eq!(block_blast_resistance(u16::MAX), Some(3_600_000.0));

    let pinned = [
        (BEDROCK, 3_600_000.0),
        (BARRIER, 3_600_000.8),
        (OBSIDIAN, 1_200.0),
        (ENCHANTING_TABLE, 1_200.0),
        (ANVIL, 1_200.0),
        (CHIPPED_ANVIL, 1_200.0),
        (DAMAGED_ANVIL, 1_200.0),
        (WATER_SOURCE, 100.0),
        (WATER_FALLING, 100.0),
        (LAVA_SOURCE, 100.0),
        (LAVA_FALLING, 100.0),
        (DRAGON_EGG, 9.0),
        (STONE, 6.0),
        (COBBLESTONE, 6.0),
        (DEEPSLATE, 6.0),
        (IRON_BLOCK, 6.0),
        (BASALT, 4.2),
        (FURNACE, 3.5),
        (LANTERN, 3.5),
        (COAL_ORE, 3.0),
        (OAK_PLANKS, 3.0),
        (OAK_STAIRS, 3.0),
        (OAK_SLAB, 3.0),
        (POINTED_DRIPSTONE, 3.0),
        (BLUE_ICE, 2.8),
        (CHEST, 2.5),
        (OAK_LOG, 2.0),
        (CAMPFIRE, 2.0),
        (WHITE_CONCRETE, 1.8),
        (BOOKSHELF, 1.5),
        (PUMPKIN, 1.0),
        (MELON, 1.0),
        (OAK_SIGN, 1.0),
        (SANDSTONE, 0.8),
        (WHITE_WOOL, 0.8),
        (GRASS, 0.6),
        (GRAVEL, 0.6),
        (CLAY, 0.6),
        (FARMLAND_DRY, 0.6),
        (COMPOSTER, 0.6),
        (DIRT, 0.5),
        (SAND, 0.5),
        (RED_SAND, 0.5),
        (SOUL_SOIL, 0.5),
        (WHITE_CONCRETE_POWDER, 0.5),
        (NETHERRACK, 0.4),
        (CACTUS, 0.4),
        (LADDER, 0.4),
        (GLASS, 0.3),
        (GLOWSTONE, 0.3),
        (LIGHT_BLOCK, 0.3),
        (LEAVES, 0.2),
        (SNOW_BLOCK, 0.2),
        (SNOW_LAYER_1, 0.1),
        (WHITE_CARPET, 0.1),
        (TNT, 0.0),
        (FIRE, 0.0),
        (SOUL_FIRE, 0.0),
        (WHEAT_FIRST, 0.0),
        (TORCH_STANDING, 0.0),
        (REDSTONE_TORCH, 0.0),
        (SOUL_TORCH, 0.0),
        (SEA_LANTERN, 0.3),
        (REDSTONE_LAMP, 0.3),
        (MAGMA_BLOCK, 0.5),
        (JACK_O_LANTERN, 1.0),
        (SHROOMLIGHT, 1.0),
        (SOUL_CAMPFIRE, 2.0),
        (SOUL_LANTERN, 3.5),
        (CRYING_OBSIDIAN, 1_200.0),
        (SHORT_GRASS, 0.0),
        (DANDELION, 0.0),
    ];
    for (id, expected) in pinned {
        assert_eq!(block_blast_resistance(id), Some(expected), "block id {id}");
    }

    for color in DyeColor::ALL {
        assert_eq!(
            block_blast_resistance(color.wool_block().default_state_id()),
            Some(0.8)
        );
        assert_eq!(
            block_blast_resistance(color.bed_block().default_state_id()),
            Some(0.2)
        );
    }
    for species in WoodSpecies::ALL {
        assert_eq!(
            block_blast_resistance(species.log_block().default_state_id()),
            Some(2.0)
        );
        assert_eq!(
            block_blast_resistance(species.planks_block().default_state_id()),
            Some(3.0)
        );
        assert_eq!(
            block_blast_resistance(species.leaves_block().default_state_id()),
            Some(0.2)
        );
        assert_eq!(
            block_blast_resistance(species.sapling_block().default_state_id()),
            Some(0.0)
        );
    }

    let wet_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wet_chest = BlockId::Chest
        .default_state()
        .with_waterlogged(true)
        .unwrap()
        .id();
    assert_eq!(
        block_blast_resistance(wet_slab),
        Some(FLUID_BLAST_RESISTANCE)
    );
    assert_eq!(
        block_blast_resistance(wet_chest),
        Some(FLUID_BLAST_RESISTANCE)
    );

    for id in 0..BLOCK_ID_MAX {
        let state = state_of(id).expect("registered state");
        let resistance = block_blast_resistance(id);
        if state.block() == BlockId::Air {
            assert_eq!(resistance, None);
        } else {
            let value = resistance.expect("non-air resistance");
            assert!(value.is_finite() && value >= 0.0, "block id {id}");
            if state.is_waterlogged() || matches!(state.block(), BlockId::Water | BlockId::Lava) {
                assert!(value >= FLUID_BLAST_RESISTANCE, "fluid/wet id {id}");
            }
        }
    }
}

#[test]
fn ray_steps_and_attenuation_match_horizon_geometry() {
    let steps = explosion_ray_steps();
    assert_eq!(steps.len(), EXPLOSION_RAY_COUNT);

    let expected_step_len = f64::from(0.3f32);
    for (i, step) in steps.iter().enumerate() {
        let len = (step[0] * step[0] + step[1] * step[1] + step[2] * step[2]).sqrt();
        assert!(
            (len - expected_step_len).abs() < 1.0e-12,
            "step {i} length {len} != {expected_step_len}"
        );
    }

    let diag = expected_step_len / 3.0_f64.sqrt();
    for axis in 0..3 {
        assert!((steps[0][axis] + diag).abs() < 1.0e-12);
        assert!((steps[EXPLOSION_RAY_COUNT - 1][axis] - diag).abs() < 1.0e-12);
    }

    assert_eq!(ray_step_attenuation(None), 0.0);
    assert_eq!(ray_step_attenuation(Some(0.0)), 0.3 * 0.3);
    assert_eq!(ray_step_attenuation(Some(6.0)), (6.0 + 0.3) * 0.3);
    assert_eq!(
        ray_step_attenuation(Some(FLUID_BLAST_RESISTANCE)),
        (100.0 + 0.3) * 0.3
    );
}

#[test]
fn explosion_impact_damage_and_knockback_match_vanilla_formulas_and_guards() {
    let tnt_radius = 4.0f32;
    let point_blank = explosion_impact(0.0, tnt_radius, 1.0).expect("point blank impact");
    assert_eq!(point_blank, 1.0);
    assert_eq!(explosion_damage(point_blank, tnt_radius), 57.0);

    let half_range = explosion_impact(4.0, tnt_radius, 1.0).expect("half range impact");
    assert!((half_range - 0.5).abs() < 1.0e-12);
    assert_eq!(explosion_damage(half_range, tnt_radius), 22.0);

    let half_exposed = explosion_impact(4.0, tnt_radius, 0.5).expect("half exposed");
    assert!((half_exposed - 0.25).abs() < 1.0e-12);

    assert_eq!(explosion_impact(8.0, tnt_radius, 1.0), Some(0.0));
    assert_eq!(explosion_damage(0.0, tnt_radius), 1.0);
    assert_eq!(explosion_impact(8.001, tnt_radius, 1.0), None);
    assert_eq!(explosion_impact(-0.1, tnt_radius, 1.0), None);
    assert_eq!(explosion_impact(1.0, 0.0, 1.0), None);
    assert_eq!(explosion_impact(1.0, -4.0, 1.0), None);
    assert_eq!(explosion_impact(f64::NAN, tnt_radius, 1.0), None);
    assert_eq!(explosion_impact(1.0, f32::INFINITY, 1.0), None);
    assert_eq!(explosion_impact(1.0, f32::MAX, 1.0), None);
    assert_eq!(explosion_impact(1.0, tnt_radius, f32::NAN), None);
    assert_eq!(explosion_impact(0.0, tnt_radius, -0.5), Some(0.0));
    assert_eq!(explosion_impact(0.0, tnt_radius, 2.0), Some(1.0));

    let creeper_radius = 3.0f32;
    assert_eq!(explosion_damage(1.0, creeper_radius), 43.0);
    assert_eq!(explosion_damage(-1.0, creeper_radius), 0.0);
    assert_eq!(explosion_damage(f64::NAN, creeper_radius), 0.0);
    assert_eq!(explosion_damage(1.0, 0.0), 0.0);
    assert_eq!(explosion_damage(1.0, f32::MAX), 0.0);

    let kb = explosion_knockback([0.0, 0.0, 0.0], [3.0, 4.0, 0.0], 0.5);
    assert!((kb[0] - 0.3).abs() < 1.0e-12);
    assert!((kb[1] - 0.4).abs() < 1.0e-12);
    assert_eq!(kb[2], 0.0);

    assert_eq!(
        explosion_knockback([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], 1.0),
        [0.0; 3]
    );
    assert_eq!(
        explosion_knockback([0.0, 0.0, 0.0], [5.0e-5, 0.0, 0.0], 1.0),
        [0.0; 3]
    );
    assert_eq!(
        explosion_knockback([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.0),
        [0.0; 3]
    );
    assert_eq!(
        explosion_knockback([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], f64::NAN),
        [0.0; 3]
    );
    assert_eq!(
        explosion_knockback([f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], 1.0),
        [0.0; 3]
    );
    assert_eq!(
        explosion_knockback([0.0, 0.0, 0.0], [1.0, f64::INFINITY, 0.0], 1.0),
        [0.0; 3]
    );

    assert_eq!(BlockInteraction::Keep, BlockInteraction::Keep);
    assert_ne!(
        BlockInteraction::Destroy,
        BlockInteraction::DestroyWithDecay
    );
}
