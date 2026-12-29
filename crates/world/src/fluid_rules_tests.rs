use super::*;
use domain::blocks::{
    AIR as AIR_ID, BASALT, BIRCH_LOG, BLUE_ICE, BROWN_MUSHROOM, CACTUS, COBBLESTONE, DANDELION,
    FERN, FIRE, JUNGLE_LEAVES, LARGE_FERN_LOWER, LARGE_FERN_UPPER, LAVA_FALLING, LAVA_LEVEL_7,
    LAVA_SOURCE, MELON, OAK_FENCE, OAK_LOG, OAK_PLANKS, OBSIDIAN, PUMPKIN, RED_MUSHROOM,
    SHORT_GRASS, SOUL_SOIL, SPRUCE_PLANKS, SPRUCE_SAPLING, STONE, SUGAR_CANE, TALL_GRASS_LOWER,
    TALL_GRASS_UPPER, WATER_FALLING, WATER_SOURCE, WHITE_CARPET, WHITE_WOOL,
};

#[test]
fn table_covers_all_registered_blocks_and_horizon_rules() {
    for id in 0..=BLOCK_ID_MAX {
        let info = block_fluid_info(id);
        match state_of(id) {
            Some(state) => match state.block() {
                BlockId::Air => assert!(info.is_spread_target() && !info.solid_support),
                BlockId::Water if state.water_level() == Some(0) => {
                    assert!(
                        info.is_water()
                            && info.is_source_of(FluidKind::Water)
                            && !info.can_hold_fluid
                            && !info.is_spread_target()
                    );
                    assert!(info.supports_infinite_fluid(FluidKind::Water));
                    assert!(!info.supports_infinite_fluid(FluidKind::Lava));
                }
                BlockId::Water => {
                    let expected = 8 - state.water_level().expect("water level");
                    assert_eq!(
                        info.raw_fluid,
                        RawFluid::Flowing {
                            kind: FluidKind::Water,
                            amount: expected,
                        }
                    );
                    assert!(info.is_water() && info.can_hold_fluid && !info.is_source());
                }
                BlockId::Lava if state.lava_level() == Some(0) => {
                    assert!(
                        info.is_lava()
                            && info.is_source_of(FluidKind::Lava)
                            && !info.can_hold_fluid
                            && !info.is_spread_target()
                    );
                    assert!(info.supports_infinite_fluid(FluidKind::Lava));
                    assert!(!info.supports_infinite_fluid(FluidKind::Water));
                }
                BlockId::Lava => {
                    let expected = 8 - state.lava_level().expect("lava level");
                    assert_eq!(
                        info.raw_fluid,
                        RawFluid::Flowing {
                            kind: FluidKind::Lava,
                            amount: expected,
                        }
                    );
                    assert!(info.is_lava() && info.can_hold_fluid && !info.is_source());
                }
                BlockId::SoulSoil | BlockId::BlueIce => {
                    assert!(info.lava_catalyst);
                    assert!(!info.can_hold_fluid && info.solid_support && !info.is_fluid());
                    assert_eq!(info.occludes_wall, WallOcclusion::FullCube);
                    assert!(is_fluid_solid_wall_face(id));
                    assert!(!is_fluid_washable(id));
                }
                BlockId::Farmland
                | BlockId::Door
                | BlockId::Bed
                | BlockId::OakStairs
                | BlockId::CobblestoneStairs
                | BlockId::OakFence
                | BlockId::OakFenceGate
                | BlockId::OakTrapdoor
                | BlockId::Ladder
                | BlockId::CobblestoneWall
                | BlockId::GlassPane
                | BlockId::IronBars => {
                    assert!(!info.can_hold_fluid && info.solid_support && !info.lava_catalyst);
                    assert_eq!(info.occludes_wall, WallOcclusion::Partial);
                }
                BlockId::OakSlab | BlockId::CobblestoneSlab
                    if state.slab_type() != Some(domain::blocks::SlabType::Double) =>
                {
                    assert!(!info.can_hold_fluid && info.solid_support);
                    assert_eq!(info.occludes_wall, WallOcclusion::Partial);
                }
                block
                    if matches!(
                        block,
                        BlockId::Wheat
                            | BlockId::Potato
                            | BlockId::Carrot
                            | BlockId::Torch
                            | BlockId::ShortGrass
                            | BlockId::SnowLayer
                            | BlockId::Fern
                            | BlockId::WhiteCarpet
                            | BlockId::Fire
                    ) || block.is_sapling()
                        || block.is_flower()
                        || block.is_mushroom()
                        || block.is_double_plant() =>
                {
                    assert!(info.is_spread_target(), "washable {id}");
                    assert!(is_fluid_washable(id), "washable {id}");
                    assert_eq!(info.occludes_wall, WallOcclusion::Empty, "washable {id}");
                }
                _ => {
                    assert_eq!(info, FluidBlockInfo::SEALED, "block {id}");
                    assert!(!is_fluid_washable(id));
                }
            },
            None => {
                assert_eq!(info, FluidBlockInfo::SEALED, "unregistered {id}");
                assert!(!is_fluid_washable(id));
            }
        }
    }
    for washable in [
        SPRUCE_SAPLING,
        DANDELION,
        FERN,
        TALL_GRASS_LOWER,
        TALL_GRASS_UPPER,
        LARGE_FERN_LOWER,
        LARGE_FERN_UPPER,
        BROWN_MUSHROOM,
        RED_MUSHROOM,
        FIRE,
    ] {
        assert!(is_fluid_washable(washable));
    }
    for sealed in [
        SUGAR_CANE,
        CACTUS,
        PUMPKIN,
        MELON,
        BIRCH_LOG,
        SPRUCE_PLANKS,
        JUNGLE_LEAVES,
        OBSIDIAN,
        BASALT,
    ] {
        assert_eq!(block_fluid_info(sealed), FluidBlockInfo::SEALED);
        assert!(!is_fluid_washable(sealed));
    }
    assert!(!is_fluid_washable(AIR_ID));
    assert!(!is_fluid_washable(WATER_SOURCE));
    assert!(!is_fluid_washable(WATER_FALLING));
    assert!(!is_fluid_washable(LAVA_SOURCE));
    assert!(!is_fluid_washable(LAVA_FALLING));
}

#[test]
fn fluid_state_round_trips_to_block_ids_for_water_and_lava() {
    assert_eq!(fluid_state_to_block(FluidState::Empty), AIR_ID);
    assert_eq!(
        fluid_state_to_block(FluidState::Source(FluidKind::Water)),
        WATER_SOURCE
    );
    assert_eq!(
        fluid_state_to_block(FluidState::Falling(FluidKind::Water)),
        WATER_FALLING
    );
    assert_eq!(
        fluid_state_to_block(FluidState::Source(FluidKind::Lava)),
        LAVA_SOURCE
    );
    assert_eq!(
        fluid_state_to_block(FluidState::Falling(FluidKind::Lava)),
        LAVA_FALLING
    );
    for amount in 1..=7u8 {
        let w = fluid_state_to_block(FluidState::Flowing {
            kind: FluidKind::Water,
            amount,
        });
        assert_eq!(
            block_fluid_info(w).raw_fluid,
            RawFluid::Flowing {
                kind: FluidKind::Water,
                amount,
            }
        );
        let l = fluid_state_to_block(FluidState::Flowing {
            kind: FluidKind::Lava,
            amount,
        });
        assert_eq!(
            block_fluid_info(l).raw_fluid,
            RawFluid::Flowing {
                kind: FluidKind::Lava,
                amount,
            }
        );
    }
    assert_eq!(
        fluid_state_to_block(FluidState::Flowing {
            kind: FluidKind::Lava,
            amount: 7,
        }),
        LAVA_FALLING
    );
    assert_eq!(
        fluid_state_to_block(FluidState::Flowing {
            kind: FluidKind::Lava,
            amount: 1,
        }),
        LAVA_LEVEL_7
    );
}

#[test]
fn fluid_delays_reactions_and_flammability_match_horizon_rules() {
    assert_eq!(
        fluid_delay_ticks(FluidKind::Water, Dimension::OVERWORLD, 5),
        5
    );
    assert_eq!(fluid_delay_ticks(FluidKind::Water, Dimension::DEPTHS, 5), 5);
    assert_eq!(
        fluid_delay_ticks(FluidKind::Lava, Dimension::OVERWORLD, 5),
        30
    );
    assert_eq!(fluid_delay_ticks(FluidKind::Lava, Dimension::DEPTHS, 5), 10);

    assert_eq!(
        lava_reaction_block(
            LAVA_SOURCE,
            STONE,
            [WATER_SOURCE, AIR_ID, AIR_ID, AIR_ID, AIR_ID]
        ),
        Some(OBSIDIAN)
    );
    assert_eq!(
        lava_reaction_block(
            LAVA_FALLING,
            STONE,
            [AIR_ID, WATER_FALLING, AIR_ID, AIR_ID, AIR_ID]
        ),
        Some(COBBLESTONE)
    );
    assert_eq!(
        lava_reaction_block(LAVA_SOURCE, WATER_SOURCE, [AIR_ID; 5]),
        None
    );

    assert_eq!(
        lava_reaction_block(
            LAVA_SOURCE,
            SOUL_SOIL,
            [AIR_ID, AIR_ID, BLUE_ICE, AIR_ID, AIR_ID]
        ),
        Some(BASALT)
    );
    assert_eq!(
        lava_reaction_block(
            LAVA_LEVEL_7,
            SOUL_SOIL,
            [AIR_ID, AIR_ID, AIR_ID, AIR_ID, BLUE_ICE]
        ),
        Some(BASALT)
    );
    assert_eq!(
        lava_reaction_block(
            LAVA_SOURCE,
            STONE,
            [AIR_ID, BLUE_ICE, AIR_ID, AIR_ID, AIR_ID]
        ),
        None
    );
    assert_eq!(
        lava_reaction_block(
            LAVA_SOURCE,
            SOUL_SOIL,
            [WATER_SOURCE, BLUE_ICE, AIR_ID, AIR_ID, AIR_ID]
        ),
        Some(OBSIDIAN)
    );
    assert_eq!(
        lava_reaction_block(WATER_SOURCE, SOUL_SOIL, [BLUE_ICE; 5]),
        None
    );

    for flammable in [
        OAK_LOG,
        BIRCH_LOG,
        OAK_PLANKS,
        SPRUCE_PLANKS,
        JUNGLE_LEAVES,
        DANDELION,
        WHITE_WOOL,
        WHITE_CARPET,
        OAK_FENCE,
        SHORT_GRASS,
        FERN,
        TALL_GRASS_LOWER,
        LARGE_FERN_UPPER,
    ] {
        assert!(is_lava_flammable(flammable), "flammable {flammable}");
    }
    for inflammable in [
        AIR_ID,
        STONE,
        OBSIDIAN,
        BASALT,
        SOUL_SOIL,
        BLUE_ICE,
        WATER_SOURCE,
        LAVA_SOURCE,
        FIRE,
        COBBLESTONE,
    ] {
        assert!(
            !is_lava_flammable(inflammable),
            "non-flammable {inflammable}"
        );
    }
    assert!(blocks_lava_fire_spread(STONE));
    assert!(blocks_lava_fire_spread(OBSIDIAN));
    assert!(!blocks_lava_fire_spread(AIR_ID));
    assert!(!blocks_lava_fire_spread(LAVA_SOURCE));
    assert!(!blocks_lava_fire_spread(FIRE));
}

#[test]
fn flow_and_height_helpers_cover_all_registered_blocks() {
    let called = std::cell::Cell::new(false);
    for id in 0..=BLOCK_ID_MAX {
        called.set(false);
        let h = fluid_height_at(id, || {
            called.set(true);
            Some(AIR_ID)
        });
        match state_of(id) {
            Some(state) if state.block() == BlockId::Water => {
                let level = state.water_level().expect("water level");
                assert!(called.get());
                if level == 0 {
                    assert_eq!(fluid_own_height(id), 8.0 / 9.0);
                    assert_eq!(h, 8.0 / 9.0);
                    assert_eq!(fluid_height_at(id, || Some(WATER_FALLING)), 1.0);
                    assert_eq!(fluid_height_at(id, || Some(LAVA_SOURCE)), 8.0 / 9.0);
                    assert_eq!(fluid_camera_height_at(id, || Some(STONE)), 1.0);
                    assert_eq!(fluid_camera_height_at(id, || Some(AIR_ID)), 8.0 / 9.0);
                } else {
                    let expected = f32::from(8 - level) / 9.0;
                    assert_eq!(fluid_own_height(id), expected);
                    assert_eq!(h, expected);
                    assert_eq!(fluid_height_at(id, || Some(WATER_SOURCE)), 1.0);
                    assert_eq!(fluid_camera_height_at(id, || Some(STONE)), expected);
                }
                assert!(water_cell_info(id, false).is_water);
                assert!(!blocks_fluid_flow(id));
                assert!(!is_fluid_solid_wall_face(id));
            }
            Some(state) if state.block() == BlockId::Lava => {
                let level = state.lava_level().expect("lava level");
                assert!(called.get());
                if level == 0 {
                    assert_eq!(fluid_own_height(id), 8.0 / 9.0);
                    assert_eq!(h, 8.0 / 9.0);
                    assert_eq!(fluid_height_at(id, || Some(LAVA_FALLING)), 1.0);
                    assert_eq!(fluid_height_at(id, || Some(WATER_SOURCE)), 8.0 / 9.0);
                    assert_eq!(fluid_camera_height_at(id, || Some(STONE)), 1.0);
                    assert_eq!(fluid_camera_height_at(id, || Some(AIR_ID)), 8.0 / 9.0);
                } else {
                    let expected = f32::from(8 - level) / 9.0;
                    assert_eq!(fluid_own_height(id), expected);
                    assert_eq!(h, expected);
                    assert_eq!(fluid_height_at(id, || Some(LAVA_SOURCE)), 1.0);
                    assert_eq!(fluid_camera_height_at(id, || Some(STONE)), expected);
                }
                let cell = water_cell_info(id, true);
                assert!(!cell.is_water);
                assert!(!cell.is_source);
                assert!(!cell.is_falling);
                assert_eq!(cell.own_height, 0.0);
                assert!(!blocks_fluid_flow(id));
                assert!(!is_fluid_solid_wall_face(id));
            }
            Some(state)
                if matches!(
                    state.block(),
                    BlockId::Air
                        | BlockId::Wheat
                        | BlockId::Potato
                        | BlockId::Carrot
                        | BlockId::Torch
                        | BlockId::ShortGrass
                        | BlockId::SnowLayer
                        | BlockId::Fern
                        | BlockId::WhiteCarpet
                        | BlockId::Fire
                ) || state.block().is_sapling()
                    || state.block().is_flower()
                    || state.block().is_mushroom()
                    || state.block().is_double_plant() =>
            {
                assert!(!called.get());
                assert_eq!(fluid_own_height(id), 0.0);
                assert_eq!(h, 0.0);
                assert!(!blocks_fluid_flow(id));
                assert!(!is_fluid_solid_wall_face(id));
            }
            Some(state)
                if matches!(
                    state.block(),
                    BlockId::Farmland | BlockId::Door | BlockId::Bed
                ) || crate::arch_shapes::is_non_full_arch_block(id) =>
            {
                assert!(!called.get());
                assert_eq!(fluid_own_height(id), 0.0);
                assert_eq!(h, 0.0);
                assert!(blocks_fluid_flow(id));
                assert!(!is_fluid_solid_wall_face(id));
            }
            _ => {
                assert!(!called.get());
                assert_eq!(fluid_own_height(id), 0.0);
                assert_eq!(h, 0.0);
                assert!(blocks_fluid_flow(id));
                assert!(is_fluid_solid_wall_face(id));
            }
        }
    }
}
