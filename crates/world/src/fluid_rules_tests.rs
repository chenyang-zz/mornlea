use super::*;
use domain::blocks::{
    BIRCH_LOG, BROWN_MUSHROOM, BlockState, CACTUS, ChestType, Connect4, DANDELION, FERN,
    HorizontalFacing, JUNGLE_LEAVES, LARGE_FERN_LOWER, LARGE_FERN_UPPER, LAVA_SOURCE, MELON,
    PUMPKIN, RED_MUSHROOM, SPRUCE_PLANKS, SPRUCE_SAPLING, SUGAR_CANE, SlabType, StairShape,
    TALL_GRASS_LOWER, TALL_GRASS_UPPER, VerticalHalf, WATERLOGGED_FIRST, WallSide, WoodSpecies,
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
    match state.block() {
        BlockId::Farmland | BlockId::Bed => FluidDirection::Down.bit(),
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
        | BlockId::IronBars => OCCLUDES_NONE,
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
                    assert!(info.is_spread_target() && !info.solid_support && !info.can_waterlog);
                    assert_eq!(info.occludes_faces, OCCLUDES_NONE);
                }
                BlockId::Water if state.water_level() == Some(0) => {
                    assert!(
                        info.is_source()
                            && !info.can_hold_water
                            && !info.can_waterlog
                            && !info.is_spread_target()
                    );
                    assert!(info.supports_infinite_water());
                    assert_eq!(info.occludes_faces, OCCLUDES_NONE);
                }
                BlockId::Water => {
                    let expected = 8 - state.water_level().expect("water level");
                    assert_eq!(info.raw_water, RawWater::Flowing(expected));
                    assert!(
                        info.is_water()
                            && info.can_hold_water
                            && !info.can_waterlog
                            && !info.is_source()
                    );
                    assert_eq!(info.occludes_faces, OCCLUDES_NONE);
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
                    ) || block.is_sapling()
                        || block.is_flower()
                        || block.is_mushroom()
                        || block.is_double_plant() =>
                {
                    assert!(info.is_spread_target(), "washable {id}");
                    assert!(!info.can_waterlog, "washable {id}");
                    assert!(is_fluid_washable_non_water(id), "washable {id}");
                    assert_eq!(info.occludes_faces, OCCLUDES_NONE, "washable {id}");
                }
                _ if state.is_waterlogged() => {
                    waterlogged_count += 1;
                    assert!(id >= WATERLOGGED_FIRST, "waterlogged id {id}");
                    assert!(!info.can_hold_water && !info.can_waterlog && info.solid_support);
                    assert_eq!(info.raw_water, RawWater::Source, "waterlogged {id}");
                    assert_eq!(
                        info.occludes_faces,
                        expected_partial_mask(state),
                        "waterlogged mask {id}"
                    );
                    assert_ne!(info.occludes_faces, OCCLUDES_ALL, "waterlogged {id}");
                    assert!(!is_fluid_washable_non_water(id));
                }
                _ if state.can_waterlog() => {
                    dry_waterloggable_count += 1;
                    assert!(!info.can_hold_water && info.can_waterlog && info.solid_support);
                    assert_eq!(info.raw_water, RawWater::None, "dry waterloggable {id}");
                    assert!(info.is_source_spread_target());
                    assert!(!info.is_spread_target());
                    assert_eq!(
                        info.occludes_faces,
                        expected_partial_mask(state),
                        "dry waterloggable mask {id}"
                    );
                    assert_ne!(info.occludes_faces, OCCLUDES_ALL, "dry waterloggable {id}");
                    assert!(!is_fluid_washable_non_water(id));
                }
                BlockId::Farmland | BlockId::Door | BlockId::Bed | BlockId::OakFenceGate => {
                    assert!(!info.can_hold_water && !info.can_waterlog && info.solid_support);
                    assert_eq!(info.raw_water, RawWater::None);
                    assert_eq!(
                        info.occludes_faces,
                        expected_partial_mask(state),
                        "partial {id}"
                    );
                    assert!(!is_fluid_washable_non_water(id));
                }
                _ => {
                    assert_eq!(info, FluidBlockInfo::SEALED, "sealed block {id}");
                    assert!(!is_fluid_washable_non_water(id));
                }
            },
            None => {
                assert_eq!(info, FluidBlockInfo::SEALED, "unregistered {id}");
                assert!(!is_fluid_washable_non_water(id));
            }
        }
    }

    assert_eq!(waterlogged_count, 396);
    assert_eq!(dry_waterloggable_count, 396);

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
    ] {
        assert!(is_fluid_washable_non_water(washable));
    }
    for sealed in [
        SUGAR_CANE,
        CACTUS,
        PUMPKIN,
        MELON,
        BIRCH_LOG,
        SPRUCE_PLANKS,
        LAVA_SOURCE,
        BlockState::slab(BlockId::OakSlab, SlabType::Double)
            .unwrap()
            .id(),
        BlockState::slab(BlockId::CobblestoneSlab, SlabType::Double)
            .unwrap()
            .id(),
    ] {
        assert_eq!(block_fluid_info(sealed), FluidBlockInfo::SEALED);
        assert!(!is_fluid_washable_non_water(sealed));
    }
    assert!(block_fluid_info(JUNGLE_LEAVES).can_waterlog);
    assert_eq!(
        block_fluid_info(JUNGLE_LEAVES).occludes_faces,
        OCCLUDES_NONE
    );
    assert!(!is_fluid_washable_non_water(0));
    assert!(!is_fluid_washable_non_water(27));
    assert!(!is_fluid_washable_non_water(28));
}

#[test]
fn directional_occlusion_masks_match_dry_and_waterlogged_shapes() {
    let assert_pair_mask = |dry: BlockState, expected_mask: u8| {
        let wl = dry.with_waterlogged(true).expect("waterloggable");
        let dry_info = block_fluid_info(dry.id());
        let wl_info = block_fluid_info(wl.id());
        assert!(dry_info.can_waterlog);
        assert!(!dry_info.is_water());
        assert!(!wl_info.can_waterlog);
        assert!(wl_info.is_source());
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
fn water_state_round_trips_to_block_ids() {
    assert_eq!(water_state_to_block(WaterState::Empty), 0);
    assert_eq!(water_state_to_block(WaterState::Source), 27);
    assert_eq!(water_state_to_block(WaterState::Falling), 28);
    for amount in 1..=7u8 {
        let block = water_state_to_block(WaterState::Flowing { amount });
        assert_eq!(block_fluid_info(block).raw_water, RawWater::Flowing(amount));
    }
}

#[test]
fn flow_height_camera_and_cell_info_handle_waterlogged_and_partial_blocks() {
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

    // Camera height above a water source reaches 1.0 under full cubes, bottom slabs, or water.
    assert_eq!(fluid_camera_height_at(WATER_SOURCE, || Some(2)), 1.0);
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
    assert_eq!(fluid_camera_height_at(wl_chest, || Some(0)), 8.0 / 9.0);
    assert_eq!(fluid_height_at(WATER_SOURCE, || Some(wl_chest)), 1.0);
    assert_eq!(fluid_height_at(wl_chest, || Some(WATER_FALLING)), 1.0);

    let wl_slab_cell = fluid_cell_info(wl_bottom_slab, true);
    assert!(wl_slab_cell.is_water && wl_slab_cell.is_source && !wl_slab_cell.is_falling);
    assert_eq!(wl_slab_cell.own_height, 8.0 / 9.0);
    assert!(!wl_slab_cell.blocks_flow);
    assert!(wl_slab_cell.sturdy_down);
    assert!(!wl_slab_cell.solid_wall);

    let dry_slab_cell = fluid_cell_info(bottom_slab, false);
    assert!(!dry_slab_cell.is_water && !dry_slab_cell.is_source && dry_slab_cell.blocks_flow);
    assert!(dry_slab_cell.sturdy_down);
    assert!(!dry_slab_cell.solid_wall);

    let double_cell = fluid_cell_info(double_slab, false);
    assert!(!double_cell.is_water && double_cell.blocks_flow);
    assert!(double_cell.sturdy_down && double_cell.solid_wall);

    let called = std::cell::Cell::new(false);
    for id in 0..=BLOCK_ID_MAX {
        called.set(false);
        let h = fluid_height_at(id, || {
            called.set(true);
            Some(0)
        });
        let info = block_fluid_info(id);
        if info.is_water() {
            assert!(called.get(), "water block {id} should query above");
            if info.is_source() {
                assert_eq!(fluid_own_height(id), 8.0 / 9.0);
                assert_eq!(h, 8.0 / 9.0);
                assert_eq!(fluid_height_at(id, || Some(28)), 1.0);
                assert_eq!(fluid_camera_height_at(id, || Some(2)), 1.0);
                assert_eq!(fluid_camera_height_at(id, || Some(0)), 8.0 / 9.0);
            } else {
                let level = state_of(id).and_then(BlockState::water_level).unwrap();
                let expected = f32::from(8 - level) / 9.0;
                assert_eq!(fluid_own_height(id), expected);
                assert_eq!(h, expected);
                assert_eq!(fluid_height_at(id, || Some(27)), 1.0);
                assert_eq!(fluid_camera_height_at(id, || Some(2)), expected);
            }
            assert!(!blocks_fluid_flow(id));
            assert!(!is_fluid_solid_wall_face(id));
        } else {
            assert!(!called.get(), "non-water block {id} must not query above");
            assert_eq!(fluid_own_height(id), 0.0);
            assert_eq!(h, 0.0);
            assert_eq!(blocks_fluid_flow(id), !info.can_hold_water);
            assert_eq!(
                is_fluid_solid_wall_face(id),
                info.occludes_faces == OCCLUDES_ALL
            );
        }
    }
}
