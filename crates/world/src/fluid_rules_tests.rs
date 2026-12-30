use super::*;
use domain::blocks::{
    AIR as AIR_ID, BASALT, BIRCH_LOG, BLUE_ICE, BROWN_MUSHROOM, BlockState, CACTUS, COBBLESTONE,
    ChestType, Connect4, DANDELION, DRAGON_EGG, DripstoneThickness, FERN, FIRE, HorizontalFacing,
    JUNGLE_LEAVES, LARGE_FERN_LOWER, LARGE_FERN_UPPER, LAVA_FALLING, LAVA_LEVEL_7, LAVA_SOURCE,
    MELON, NETHERRACK, OAK_FENCE, OAK_LOG, OAK_PLANKS, OBSIDIAN, POINTED_DRIPSTONE, PUMPKIN,
    RED_MUSHROOM, RED_SAND, REDSTONE_TORCH, SHORT_GRASS, SOUL_FIRE, SOUL_SOIL, SOUL_TORCH,
    SPRUCE_PLANKS, SPRUCE_SAPLING, STONE, SUGAR_CANE, SlabType, StairShape, TALL_GRASS_LOWER,
    TALL_GRASS_UPPER, TNT, VerticalDirection, VerticalHalf, WATER_FALLING, WATER_SOURCE,
    WHITE_CARPET, WHITE_CONCRETE, WHITE_CONCRETE_POWDER, WHITE_WOOL, WallSide, WoodSpecies,
    is_waterlogged_state_id,
};

fn dir_for_facing(facing: HorizontalFacing) -> FluidDirection {
    match facing {
        HorizontalFacing::North => FluidDirection::North,
        HorizontalFacing::South => FluidDirection::South,
        HorizontalFacing::West => FluidDirection::West,
        HorizontalFacing::East => FluidDirection::East,
    }
}

fn dir_for_support_face(face: SupportFace) -> FluidDirection {
    match face {
        SupportFace::Down => FluidDirection::Down,
        SupportFace::Up => FluidDirection::Up,
        SupportFace::North => FluidDirection::North,
        SupportFace::South => FluidDirection::South,
        SupportFace::West => FluidDirection::West,
        SupportFace::East => FluidDirection::East,
    }
}

fn expected_partial_mask(state: BlockState) -> u8 {
    let block = state.block();
    if block.is_bed() {
        return FluidDirection::Down.bit();
    }
    match block {
        BlockId::Farmland => FluidDirection::Down.bit(),
        BlockId::Composter => OCCLUDES_ALL & !FluidDirection::Up.bit(),
        BlockId::Door => crate::block_support::door_slab_face(state.id())
            .map_or(OCCLUDES_NONE, |f| dir_for_support_face(f).bit()),
        BlockId::OakSlab | BlockId::CobblestoneSlab => match state.slab_type() {
            Some(SlabType::Bottom) => FluidDirection::Down.bit(),
            Some(SlabType::Top) => FluidDirection::Up.bit(),
            _ => OCCLUDES_ALL,
        },
        BlockId::OakStairs | BlockId::CobblestoneStairs => {
            let mut mask = match state.vertical_half() {
                Some(VerticalHalf::Bottom) => FluidDirection::Down.bit(),
                Some(VerticalHalf::Top) => FluidDirection::Up.bit(),
                None => OCCLUDES_NONE,
            };
            if let (Some(shape), Some(facing)) = (state.stair_shape(), state.facing()) {
                match shape {
                    StairShape::Straight => mask |= dir_for_facing(facing).bit(),
                    StairShape::InnerLeft => {
                        mask |= dir_for_facing(facing).bit()
                            | dir_for_facing(facing.counter_clockwise()).bit();
                    }
                    StairShape::InnerRight => {
                        mask |=
                            dir_for_facing(facing).bit() | dir_for_facing(facing.clockwise()).bit();
                    }
                    StairShape::OuterLeft | StairShape::OuterRight => {}
                }
            }
            mask
        }
        BlockId::OakTrapdoor => {
            if state.open() == Some(true) {
                state
                    .facing()
                    .map_or(OCCLUDES_NONE, |f| dir_for_facing(f.opposite()).bit())
            } else {
                match state.vertical_half() {
                    Some(VerticalHalf::Bottom) => FluidDirection::Down.bit(),
                    Some(VerticalHalf::Top) => FluidDirection::Up.bit(),
                    None => OCCLUDES_NONE,
                }
            }
        }
        BlockId::Chest
        | BlockId::OakFence
        | BlockId::OakFenceGate
        | BlockId::Ladder
        | BlockId::CobblestoneWall
        | BlockId::GlassPane
        | BlockId::IronBars
        | BlockId::Lantern
        | BlockId::SoulLantern
        | BlockId::Campfire
        | BlockId::SoulCampfire
        | BlockId::Anvil
        | BlockId::ChippedAnvil
        | BlockId::DamagedAnvil
        | BlockId::EnchantingTable
        | BlockId::OakSign
        | BlockId::OakWallSign
        | BlockId::PointedDripstone => OCCLUDES_NONE,
        block if block.is_leaves() => OCCLUDES_NONE,
        _ => OCCLUDES_ALL,
    }
}

#[test]
fn table_covers_all_registered_blocks_and_waterlogging_rules() {
    let mut waterlogged_count = 0usize;
    let mut dry_waterloggable_count = 0usize;
    for id in 0..=BLOCK_ID_MAX {
        let info = block_fluid_info(id);
        match state_of(id) {
            Some(state) => match state.block() {
                BlockId::Air => {
                    assert!(
                        info.is_spread_target()
                            && !info.solid_support
                            && !info.can_waterlog
                            && !info.waterlogged_container
                    );
                    assert_eq!(info.occludes_faces, OCCLUDES_NONE);
                }
                BlockId::Water if state.water_level() == Some(0) => {
                    assert!(
                        info.is_water()
                            && info.is_source_of(FluidKind::Water)
                            && !info.can_hold_fluid
                            && !info.can_waterlog
                            && !info.waterlogged_container
                            && !info.is_spread_target()
                    );
                    assert!(info.supports_infinite_fluid(FluidKind::Water));
                    assert!(!info.supports_infinite_fluid(FluidKind::Lava));
                    assert_eq!(info.occludes_faces, OCCLUDES_NONE);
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
                    assert!(
                        info.is_water()
                            && info.can_hold_fluid
                            && !info.can_waterlog
                            && !info.waterlogged_container
                            && !info.is_source()
                    );
                    assert_eq!(info.occludes_faces, OCCLUDES_NONE);
                }
                BlockId::Lava if state.lava_level() == Some(0) => {
                    assert!(
                        info.is_lava()
                            && info.is_source_of(FluidKind::Lava)
                            && !info.can_hold_fluid
                            && !info.can_waterlog
                            && !info.waterlogged_container
                            && !info.is_spread_target()
                    );
                    assert!(info.supports_infinite_fluid(FluidKind::Lava));
                    assert!(!info.supports_infinite_fluid(FluidKind::Water));
                    assert_eq!(info.occludes_faces, OCCLUDES_NONE);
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
                    assert!(
                        info.is_lava()
                            && info.can_hold_fluid
                            && !info.can_waterlog
                            && !info.waterlogged_container
                            && !info.is_source()
                    );
                    assert_eq!(info.occludes_faces, OCCLUDES_NONE);
                }
                BlockId::SoulSoil | BlockId::BlueIce => {
                    assert!(info.lava_catalyst);
                    assert!(
                        !info.can_hold_fluid
                            && !info.can_waterlog
                            && !info.waterlogged_container
                            && info.solid_support
                            && !info.is_fluid()
                    );
                    assert_eq!(info.occludes_faces, OCCLUDES_ALL);
                    assert!(is_fluid_solid_wall_face(id));
                    assert!(!is_fluid_washable(id));
                }
                block
                    if matches!(
                        block,
                        BlockId::Wheat
                            | BlockId::Potato
                            | BlockId::Carrot
                            | BlockId::Torch
                            | BlockId::RedstoneTorch
                            | BlockId::SoulTorch
                            | BlockId::ShortGrass
                            | BlockId::SnowLayer
                            | BlockId::Fern
                            | BlockId::WhiteCarpet
                            | BlockId::Fire
                            | BlockId::SoulFire
                    ) || block.is_sapling()
                        || block.is_flower()
                        || block.is_mushroom()
                        || block.is_double_plant() =>
                {
                    assert!(info.is_spread_target(), "washable {id}");
                    assert!(!info.can_waterlog, "washable {id}");
                    assert!(!info.waterlogged_container, "washable {id}");
                    assert!(is_fluid_washable(id), "washable {id}");
                    assert_eq!(info.occludes_faces, OCCLUDES_NONE, "washable {id}");
                }
                _ if state.is_waterlogged() => {
                    waterlogged_count += 1;
                    assert!(is_waterlogged_state_id(id), "waterlogged id {id}");
                    assert!(state.block().is_waterloggable(), "waterlogged id {id}");
                    assert!(
                        !info.can_hold_fluid
                            && !info.can_waterlog
                            && info.waterlogged_container
                            && info.solid_support
                            && !info.lava_catalyst
                    );
                    assert_eq!(
                        info.raw_fluid,
                        RawFluid::Source(FluidKind::Water),
                        "waterlogged {id}"
                    );
                    assert_eq!(
                        info.occludes_faces,
                        expected_partial_mask(state),
                        "waterlogged mask {id}"
                    );
                    assert_ne!(info.occludes_faces, OCCLUDES_ALL, "waterlogged {id}");
                    assert!(!is_fluid_washable(id));
                }
                _ if state.can_waterlog() => {
                    dry_waterloggable_count += 1;
                    assert!(
                        !info.can_hold_fluid
                            && info.can_waterlog
                            && !info.waterlogged_container
                            && info.solid_support
                            && !info.lava_catalyst
                    );
                    assert_eq!(info.raw_fluid, RawFluid::None, "dry waterloggable {id}");
                    assert!(info.is_source_spread_target(FluidKind::Water));
                    assert!(!info.is_source_spread_target(FluidKind::Lava));
                    assert!(!info.is_spread_target());
                    assert_eq!(
                        info.occludes_faces,
                        expected_partial_mask(state),
                        "dry waterloggable mask {id}"
                    );
                    assert_ne!(info.occludes_faces, OCCLUDES_ALL, "dry waterloggable {id}");
                    assert!(!is_fluid_washable(id));
                }
                block
                    if block.is_bed()
                        || matches!(
                            block,
                            BlockId::Farmland
                                | BlockId::Door
                                | BlockId::OakFenceGate
                                | BlockId::Anvil
                                | BlockId::ChippedAnvil
                                | BlockId::DamagedAnvil
                                | BlockId::EnchantingTable
                                | BlockId::Composter
                        ) =>
                {
                    assert!(
                        !info.can_hold_fluid
                            && !info.can_waterlog
                            && !info.waterlogged_container
                            && info.solid_support
                            && !info.lava_catalyst
                    );
                    assert_eq!(info.raw_fluid, RawFluid::None);
                    assert_eq!(
                        info.occludes_faces,
                        expected_partial_mask(state),
                        "partial {id}"
                    );
                    assert!(!is_fluid_washable(id));
                }
                _ => {
                    assert_eq!(info, FluidBlockInfo::SEALED, "sealed block {id}");
                    assert!(!is_fluid_washable(id));
                }
            },
            None => {
                assert_eq!(info, FluidBlockInfo::SEALED, "unregistered {id}");
                assert!(!is_fluid_washable(id));
            }
        }
    }

    assert_eq!(waterlogged_count, 462);
    assert_eq!(dry_waterloggable_count, 462);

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
        BlockState::fire(15).unwrap().id(),
        SOUL_FIRE,
        REDSTONE_TORCH,
        SOUL_TORCH,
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
        OBSIDIAN,
        BASALT,
        NETHERRACK,
        TNT,
        RED_SAND,
        WHITE_CONCRETE_POWDER,
        WHITE_CONCRETE,
        DRAGON_EGG,
        BlockState::slab(BlockId::OakSlab, SlabType::Double)
            .unwrap()
            .id(),
        BlockState::slab(BlockId::CobblestoneSlab, SlabType::Double)
            .unwrap()
            .id(),
    ] {
        assert_eq!(block_fluid_info(sealed), FluidBlockInfo::SEALED);
        assert!(!is_fluid_washable(sealed));
    }
    assert!(block_fluid_info(POINTED_DRIPSTONE).can_waterlog);
    assert_eq!(
        block_fluid_info(POINTED_DRIPSTONE).occludes_faces,
        OCCLUDES_NONE
    );
    let wet_dripstone =
        BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Tip, true).id();
    assert!(block_fluid_info(wet_dripstone).waterlogged_container);
    assert_eq!(
        block_fluid_info(wet_dripstone).occludes_faces,
        OCCLUDES_NONE
    );
    assert!(block_fluid_info(JUNGLE_LEAVES).can_waterlog);
    assert_eq!(
        block_fluid_info(JUNGLE_LEAVES).occludes_faces,
        OCCLUDES_NONE
    );
    assert!(!is_fluid_washable(AIR_ID));
    assert!(!is_fluid_washable(WATER_SOURCE));
    assert!(!is_fluid_washable(WATER_FALLING));
    assert!(!is_fluid_washable(LAVA_SOURCE));
    assert!(!is_fluid_washable(LAVA_FALLING));
}

#[test]
fn directional_occlusion_masks_match_dry_and_waterlogged_shapes() {
    let assert_pair_mask = |dry: BlockState, expected_mask: u8| {
        let wl = dry.with_waterlogged(true).expect("waterloggable");
        let dry_info = block_fluid_info(dry.id());
        let wl_info = block_fluid_info(wl.id());
        assert!(dry_info.can_waterlog);
        assert!(!dry_info.waterlogged_container);
        assert!(!dry_info.is_water());
        assert!(!wl_info.can_waterlog);
        assert!(wl_info.waterlogged_container);
        assert!(wl_info.is_source_of(FluidKind::Water));
        assert_eq!(dry_info.occludes_faces, expected_mask, "dry {dry:?}");
        assert_eq!(wl_info.occludes_faces, expected_mask, "wl {wl:?}");
    };

    for slab_block in [BlockId::OakSlab, BlockId::CobblestoneSlab] {
        assert_pair_mask(
            BlockState::slab(slab_block, SlabType::Bottom).unwrap(),
            FluidDirection::Down.bit(),
        );
        assert_pair_mask(
            BlockState::slab(slab_block, SlabType::Top).unwrap(),
            FluidDirection::Up.bit(),
        );
        let double = BlockState::slab(slab_block, SlabType::Double).unwrap();
        assert_eq!(block_fluid_info(double.id()), FluidBlockInfo::SEALED);
    }

    for stairs_block in [BlockId::OakStairs, BlockId::CobblestoneStairs] {
        for half in VerticalHalf::ALL {
            let half_bit = match half {
                VerticalHalf::Bottom => FluidDirection::Down.bit(),
                VerticalHalf::Top => FluidDirection::Up.bit(),
            };
            for facing in HorizontalFacing::ALL {
                let f = dir_for_facing(facing).bit();
                let cw = dir_for_facing(facing.clockwise()).bit();
                let ccw = dir_for_facing(facing.counter_clockwise()).bit();
                for (shape, expected) in [
                    (StairShape::Straight, half_bit | f),
                    (StairShape::InnerLeft, half_bit | f | ccw),
                    (StairShape::InnerRight, half_bit | f | cw),
                    (StairShape::OuterLeft, half_bit),
                    (StairShape::OuterRight, half_bit),
                ] {
                    assert_pair_mask(
                        BlockState::stairs(stairs_block, facing, half, shape).unwrap(),
                        expected,
                    );
                }
            }
        }
    }

    for facing in HorizontalFacing::ALL {
        for half in VerticalHalf::ALL {
            let closed_bit = match half {
                VerticalHalf::Bottom => FluidDirection::Down.bit(),
                VerticalHalf::Top => FluidDirection::Up.bit(),
            };
            assert_pair_mask(BlockState::trapdoor(facing, half, false), closed_bit);
            assert_pair_mask(
                BlockState::trapdoor(facing, half, true),
                dir_for_facing(facing.opposite()).bit(),
            );
        }
        assert_pair_mask(BlockState::ladder(facing), OCCLUDES_NONE);
        for chest_type in ChestType::ALL {
            assert_pair_mask(BlockState::chest(facing, chest_type), OCCLUDES_NONE);
        }
    }

    let full_conn = Connect4::from_dirs(true, true, true, true);
    for open_block in [
        BlockState::fence(Connect4::NONE),
        BlockState::fence(full_conn),
        BlockState::glass_pane(Connect4::NONE),
        BlockState::glass_pane(full_conn),
        BlockState::iron_bars(Connect4::NONE),
        BlockState::iron_bars(full_conn),
        BlockState::wall(
            true,
            WallSide::Tall,
            WallSide::Low,
            WallSide::Tall,
            WallSide::Low,
        ),
        BlockState::wood_leaves(WoodSpecies::Oak, 1, false).unwrap(),
        BlockState::wood_leaves(WoodSpecies::Acacia, 7, true).unwrap(),
    ] {
        assert_pair_mask(open_block, OCCLUDES_NONE);
    }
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

    let dry_stair = BlockId::OakStairs.default_state();
    let wl_stair = dry_stair.with_waterlogged(true).unwrap().id();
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
            LAVA_SOURCE,
            STONE,
            [AIR_ID, wl_stair, AIR_ID, AIR_ID, AIR_ID]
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
        lava_reaction_block(
            LAVA_FALLING,
            STONE,
            [AIR_ID, wl_stair, AIR_ID, AIR_ID, AIR_ID]
        ),
        Some(COBBLESTONE)
    );
    assert_eq!(
        lava_reaction_block(
            LAVA_SOURCE,
            STONE,
            [AIR_ID, dry_stair.id(), AIR_ID, AIR_ID, AIR_ID]
        ),
        None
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
        domain::blocks::RED_WOOL,
        domain::blocks::BLUE_BED,
        domain::blocks::BOOKSHELF,
        WHITE_CARPET,
        OAK_FENCE,
        dry_stair.id(),
        SHORT_GRASS,
        FERN,
        TALL_GRASS_LOWER,
        LARGE_FERN_UPPER,
    ] {
        assert!(is_lava_flammable(flammable), "flammable {flammable}");
    }
    for id in 0..BLOCK_ID_MAX {
        if state_of(id).is_some_and(BlockState::is_waterlogged) {
            assert!(
                !is_lava_flammable(id),
                "waterlogged block {id} must never ignite"
            );
        }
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
        SOUL_FIRE,
        NETHERRACK,
        COBBLESTONE,
    ] {
        assert!(
            !is_lava_flammable(inflammable),
            "non-flammable {inflammable}"
        );
    }
    assert!(blocks_lava_fire_spread(STONE));
    assert!(blocks_lava_fire_spread(OBSIDIAN));
    assert!(blocks_lava_fire_spread(NETHERRACK));
    assert!(!blocks_lava_fire_spread(AIR_ID));
    assert!(!blocks_lava_fire_spread(LAVA_SOURCE));
    assert!(!blocks_lava_fire_spread(FIRE));
    assert!(!blocks_lava_fire_spread(SOUL_FIRE));
}

#[test]
fn flow_height_camera_and_cell_info_handle_waterlogged_lava_and_partial_blocks() {
    let bottom_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let top_slab = BlockState::slab(BlockId::OakSlab, SlabType::Top)
        .unwrap()
        .id();
    let double_slab = BlockState::slab(BlockId::OakSlab, SlabType::Double)
        .unwrap()
        .id();
    let wl_bottom_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wl_chest = BlockState::chest(HorizontalFacing::North, ChestType::Single)
        .with_waterlogged(true)
        .unwrap()
        .id();

    assert_eq!(fluid_camera_height_at(WATER_SOURCE, || Some(STONE)), 1.0);
    assert_eq!(
        fluid_camera_height_at(WATER_SOURCE, || Some(bottom_slab)),
        1.0
    );
    assert_eq!(
        fluid_camera_height_at(WATER_SOURCE, || Some(top_slab)),
        8.0 / 9.0
    );
    assert_eq!(fluid_camera_height_at(WATER_SOURCE, || Some(wl_chest)), 1.0);
    assert_eq!(
        fluid_camera_height_at(wl_bottom_slab, || Some(bottom_slab)),
        1.0
    );
    assert_eq!(
        fluid_camera_height_at(wl_bottom_slab, || Some(top_slab)),
        8.0 / 9.0
    );
    assert_eq!(fluid_camera_height_at(wl_chest, || Some(AIR_ID)), 8.0 / 9.0);
    assert_eq!(fluid_height_at(WATER_SOURCE, || Some(wl_chest)), 1.0);
    assert_eq!(fluid_height_at(wl_chest, || Some(WATER_FALLING)), 1.0);
    assert_eq!(fluid_height_at(wl_chest, || Some(LAVA_SOURCE)), 8.0 / 9.0);

    let wl_slab_cell = water_cell_info(wl_bottom_slab, true);
    assert!(wl_slab_cell.is_water && wl_slab_cell.is_source && !wl_slab_cell.is_falling);
    assert_eq!(wl_slab_cell.own_height, 8.0 / 9.0);
    assert!(!wl_slab_cell.blocks_flow);
    assert!(wl_slab_cell.sturdy_down);
    assert!(!wl_slab_cell.solid_wall);

    let dry_slab_cell = water_cell_info(bottom_slab, false);
    assert!(!dry_slab_cell.is_water && !dry_slab_cell.is_source && dry_slab_cell.blocks_flow);
    assert!(dry_slab_cell.sturdy_down);
    assert!(!dry_slab_cell.solid_wall);

    let double_cell = water_cell_info(double_slab, false);
    assert!(!double_cell.is_water && double_cell.blocks_flow);
    assert!(double_cell.sturdy_down && double_cell.solid_wall);

    let called = std::cell::Cell::new(false);
    for id in 0..=BLOCK_ID_MAX {
        called.set(false);
        let h = fluid_height_at(id, || {
            called.set(true);
            Some(AIR_ID)
        });
        let info = block_fluid_info(id);
        if info.is_water() {
            assert!(called.get(), "water block {id} should query above");
            if info.is_source() {
                assert_eq!(fluid_own_height(id), 8.0 / 9.0);
                assert_eq!(h, 8.0 / 9.0);
                assert_eq!(fluid_height_at(id, || Some(WATER_FALLING)), 1.0);
                assert_eq!(fluid_height_at(id, || Some(LAVA_SOURCE)), 8.0 / 9.0);
                assert_eq!(fluid_camera_height_at(id, || Some(STONE)), 1.0);
                assert_eq!(fluid_camera_height_at(id, || Some(AIR_ID)), 8.0 / 9.0);
            } else {
                let level = state_of(id).and_then(BlockState::water_level).unwrap();
                let expected = f32::from(8 - level) / 9.0;
                assert_eq!(fluid_own_height(id), expected);
                assert_eq!(h, expected);
                assert_eq!(fluid_height_at(id, || Some(WATER_SOURCE)), 1.0);
                assert_eq!(fluid_camera_height_at(id, || Some(STONE)), expected);
            }
            assert!(water_cell_info(id, false).is_water);
            assert!(!blocks_fluid_flow(id));
            assert!(!is_fluid_solid_wall_face(id));
        } else if info.is_lava() {
            let level = state_of(id).and_then(BlockState::lava_level).unwrap();
            assert!(called.get(), "lava block {id} should query above");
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
            assert!(!cell.is_water && !cell.is_source && !cell.is_falling);
            assert_eq!(cell.own_height, 0.0);
            assert!(!blocks_fluid_flow(id));
            assert!(!is_fluid_solid_wall_face(id));
        } else {
            assert!(!called.get(), "non-fluid block {id} must not query above");
            assert_eq!(fluid_own_height(id), 0.0);
            assert_eq!(h, 0.0);
            assert_eq!(blocks_fluid_flow(id), !info.can_hold_fluid);
            assert_eq!(
                is_fluid_solid_wall_face(id),
                info.occludes_faces == OCCLUDES_ALL
            );
        }
    }
}
