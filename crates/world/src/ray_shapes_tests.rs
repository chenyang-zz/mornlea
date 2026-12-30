use super::*;
use domain::blocks::{
    ALLIUM, AZURE_BLUET, BASALT, BLOCK_ID_MAX, BLUE_ICE, BLUE_ORCHID, BROWN_MUSHROOM, BlockState,
    CORNFLOWER, CRYING_OBSIDIAN, ChestType, DANDELION, DoorHalf, DoorHinge, FERN, FIRE,
    HorizontalFacing, JACK_O_LANTERN, LARGE_FERN_LOWER, LARGE_FERN_UPPER, LAVA_FALLING,
    LAVA_LEVEL_7, LAVA_SOURCE, LILY_OF_THE_VALLEY, MAGMA_BLOCK, MELON, NETHERRACK, OBSIDIAN,
    OXEYE_DAISY, POPPY, PUMPKIN, RED_MUSHROOM, REDSTONE_LAMP, REDSTONE_TORCH, SEA_LANTERN,
    SHORT_GRASS, SHROOMLIGHT, SOUL_FIRE, SOUL_SOIL, SOUL_TORCH, SlabType, TALL_GRASS_LOWER,
    TALL_GRASS_UPPER, TNT, TORCH_STANDING, WATER_FALLING, WATER_SOURCE, WoodSpecies,
};

#[test]
fn block_ray_shapes_cover_all_registered_blocks_and_modes() {
    for id in 0..BLOCK_ID_MAX {
        let shape = block_ray_shape(id, RayBlockMode::Outline);
        let expected_empty = matches!(
            block_id(id),
            Some(BlockId::Air | BlockId::Water | BlockId::Lava)
        );
        assert_eq!(shape.is_empty(), expected_empty, "outline id {id}");
        if let Some(state) = state_of(id)
            && state.is_waterlogged()
        {
            let dry = state.with_waterlogged(false).unwrap().id();
            for mode in [
                RayBlockMode::Outline,
                RayBlockMode::Collider,
                RayBlockMode::Visual,
            ] {
                assert_eq!(
                    block_ray_shape(id, mode),
                    block_ray_shape(dry, mode),
                    "waterlogged block {id} vs dry {dry} mode {mode:?}"
                );
            }
        }
    }
    assert!(is_lava(LAVA_SOURCE));
    assert!(is_lava(LAVA_FALLING));
    assert!(is_lava(LAVA_LEVEL_7));
    assert!(is_lava_source(LAVA_SOURCE));
    assert!(!is_lava_source(LAVA_FALLING));
    assert!(is_fluid_source(WATER_SOURCE));
    assert!(is_fluid_source(LAVA_SOURCE));
    assert!(!is_fluid_source(WATER_FALLING));
    assert!(!is_fluid_source(LAVA_FALLING));
    assert!(is_fluid(WATER_SOURCE));
    assert!(is_fluid(LAVA_LEVEL_7));
    assert!(!is_fluid(FIRE));
    assert!(!is_lava(WATER_SOURCE));
    assert!(!is_lava(BLOCK_ID_MAX));
    assert_eq!(
        block_ray_shape(BLOCK_ID_MAX, RayBlockMode::Outline),
        RayShape::Box(RayBox::UNIT)
    );
    assert!(block_ray_shape(20, RayBlockMode::Visual).is_empty());
    assert!(!block_ray_shape(20, RayBlockMode::Collider).is_empty());
    assert!(!block_ray_shape(20, RayBlockMode::Outline).is_empty());
}

#[test]
fn door_ray_shapes_cover_all_32_states() {
    for facing in HorizontalFacing::ALL {
        let left_open = BlockState::door(facing, DoorHalf::Lower, DoorHinge::Left, true).id();
        let right_open = BlockState::door(facing, DoorHalf::Lower, DoorHinge::Right, true).id();
        assert_ne!(door_box(left_open), door_box(right_open));
        for hinge in DoorHinge::ALL {
            for open in [false, true] {
                let lower = BlockState::door(facing, DoorHalf::Lower, hinge, open).id();
                let upper = BlockState::door(facing, DoorHalf::Upper, hinge, open).id();
                let expected = RayShape::Box(door_box(lower));
                for mode in [
                    RayBlockMode::Outline,
                    RayBlockMode::Collider,
                    RayBlockMode::Visual,
                ] {
                    assert_eq!(
                        block_ray_shape(lower, mode),
                        expected,
                        "lower door {lower} mode {mode:?}"
                    );
                    assert_eq!(
                        block_ray_shape(upper, mode),
                        expected,
                        "upper door {upper} mode {mode:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn sub_voxel_dimensions_match_contract() {
    assert_eq!(
        block_ray_shape(35, RayBlockMode::Outline),
        RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 15.0 / 16.0, 1.0]))
    );
    assert_eq!(
        block_ray_shape(76, RayBlockMode::Outline),
        RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 9.0 / 16.0, 1.0]))
    );
    assert_eq!(
        block_ray_shape(71, RayBlockMode::Outline),
        RayShape::Box(RayBox::new(
            [6.0 / 16.0, 0.0, 6.0 / 16.0],
            [10.0 / 16.0, 10.0 / 16.0, 10.0 / 16.0]
        ))
    );
    for (id, expected_h) in [
        (37u16, 2.0 / 16.0),
        (44, 16.0 / 16.0),
        (46, 2.0 / 16.0),
        (53, 9.0 / 16.0),
        (54, 2.0 / 16.0),
        (61, 9.0 / 16.0),
        (85, 2.0 / 16.0),
        (88, 5.0 / 16.0),
    ] {
        let RayShape::Box(b) = block_ray_shape(id, RayBlockMode::Outline) else {
            panic!("expected box for {id}");
        };
        assert!((b.max[1] - expected_h).abs() < 1e-12, "id {id}");
        assert!(block_ray_shape(id, RayBlockMode::Collider).is_empty());
    }
    assert!(block_ray_shape(84, RayBlockMode::Collider).is_empty());
    assert!(block_ray_shape(89, RayBlockMode::Collider).is_empty());

    let assert_outline_only = |id: u16, min: [f64; 3], max: [f64; 3]| {
        assert_eq!(
            block_ray_shape(id, RayBlockMode::Outline),
            RayShape::Box(RayBox::new(min, max)),
            "outline box for {id}"
        );
        assert!(
            block_ray_shape(id, RayBlockMode::Collider).is_empty(),
            "collider {id}"
        );
        assert!(
            block_ray_shape(id, RayBlockMode::Visual).is_empty(),
            "visual {id}"
        );
    };
    assert_outline_only(FIRE, [0.0, 0.0, 0.0], [1.0, PX, 1.0]);
    assert_outline_only(
        BlockState::fire(15).expect("fire age 15").id(),
        [0.0, 0.0, 0.0],
        [1.0, PX, 1.0],
    );
    assert_outline_only(SOUL_FIRE, [0.0, 0.0, 0.0], [1.0, PX, 1.0]);
    for species in WoodSpecies::ALL {
        assert_outline_only(
            species.sapling_block().default_state_id(),
            [2.0 * PX, 0.0, 2.0 * PX],
            [14.0 * PX, 12.0 * PX, 14.0 * PX],
        );
        for mode in [
            RayBlockMode::Outline,
            RayBlockMode::Collider,
            RayBlockMode::Visual,
        ] {
            assert_eq!(
                block_ray_shape(species.log_block().default_state_id(), mode),
                RayShape::Box(RayBox::UNIT)
            );
            assert_eq!(
                block_ray_shape(species.planks_block().default_state_id(), mode),
                RayShape::Box(RayBox::UNIT)
            );
            assert_eq!(
                block_ray_shape(species.leaves_block().default_state_id(), mode),
                RayShape::Box(RayBox::UNIT)
            );
        }
    }
    for flower in [
        DANDELION,
        POPPY,
        BLUE_ORCHID,
        ALLIUM,
        AZURE_BLUET,
        OXEYE_DAISY,
        CORNFLOWER,
        LILY_OF_THE_VALLEY,
    ] {
        assert_outline_only(
            flower,
            [5.0 * PX, 0.0, 5.0 * PX],
            [11.0 * PX, 10.0 * PX, 11.0 * PX],
        );
    }
    for grass_like in [SHORT_GRASS, FERN] {
        assert_outline_only(
            grass_like,
            [2.0 * PX, 0.0, 2.0 * PX],
            [14.0 * PX, 13.0 * PX, 14.0 * PX],
        );
    }
    for tall in [
        TALL_GRASS_LOWER,
        TALL_GRASS_UPPER,
        LARGE_FERN_LOWER,
        LARGE_FERN_UPPER,
    ] {
        assert_outline_only(tall, [2.0 * PX, 0.0, 2.0 * PX], [14.0 * PX, 1.0, 14.0 * PX]);
    }
    for age in 0..=15u8 {
        assert_outline_only(
            BlockState::sugar_cane(age).expect("sugar cane").id(),
            [2.0 * PX, 0.0, 2.0 * PX],
            [14.0 * PX, 1.0, 14.0 * PX],
        );
        let cactus = BlockState::cactus(age).expect("cactus").id();
        let cactus_box = RayShape::Box(RayBox::new(
            [1.0 * PX, 0.0, 1.0 * PX],
            [15.0 * PX, 1.0, 15.0 * PX],
        ));
        for mode in [
            RayBlockMode::Outline,
            RayBlockMode::Collider,
            RayBlockMode::Visual,
        ] {
            assert_eq!(
                block_ray_shape(cactus, mode),
                cactus_box,
                "cactus age {age} {mode:?}"
            );
        }
    }
    for mushroom in [BROWN_MUSHROOM, RED_MUSHROOM] {
        assert_outline_only(
            mushroom,
            [5.0 * PX, 0.0, 5.0 * PX],
            [11.0 * PX, 6.0 * PX, 11.0 * PX],
        );
    }
    for full in [
        PUMPKIN,
        MELON,
        OBSIDIAN,
        BASALT,
        SOUL_SOIL,
        BLUE_ICE,
        NETHERRACK,
        TNT,
        SEA_LANTERN,
        JACK_O_LANTERN,
        REDSTONE_LAMP,
        SHROOMLIGHT,
        MAGMA_BLOCK,
        CRYING_OBSIDIAN,
    ] {
        for mode in [
            RayBlockMode::Outline,
            RayBlockMode::Collider,
            RayBlockMode::Visual,
        ] {
            assert_eq!(block_ray_shape(full, mode), RayShape::Box(RayBox::UNIT));
        }
    }
    for (offset, mount) in TorchMount::ALL.into_iter().enumerate() {
        let base_torch = TORCH_STANDING + offset as u16;
        let expected = block_ray_shape(base_torch, RayBlockMode::Outline);
        for torch_id in [
            BlockState::redstone_torch(mount, true).id(),
            BlockState::redstone_torch(mount, false).id(),
            BlockState::soul_torch(mount).id(),
        ] {
            assert_eq!(block_ray_shape(torch_id, RayBlockMode::Outline), expected);
            assert!(block_ray_shape(torch_id, RayBlockMode::Collider).is_empty());
            assert!(block_ray_shape(torch_id, RayBlockMode::Visual).is_empty());
        }
    }
    assert_eq!(
        REDSTONE_TORCH,
        BlockState::redstone_torch(TorchMount::Standing, true).id()
    );
    assert_eq!(
        SOUL_TORCH,
        BlockState::soul_torch(TorchMount::Standing).id()
    );
    let single_chest = BlockState::chest(HorizontalFacing::North, ChestType::Single).id();
    let expected_single = RayShape::Box(RayBox::new(
        [1.0 * PX, 0.0, 1.0 * PX],
        [15.0 * PX, 14.0 * PX, 15.0 * PX],
    ));
    for mode in [
        RayBlockMode::Outline,
        RayBlockMode::Collider,
        RayBlockMode::Visual,
    ] {
        assert_eq!(block_ray_shape(single_chest, mode), expected_single);
    }
}

#[test]
fn fluid_predicates_and_shapes_cover_water_lava_waterlogged_and_dry_blocks() {
    let source_box = RayShape::Box(RayBox::new(
        [0.0, 0.0, 0.0],
        [1.0, f64::from(8.0_f32 / 9.0), 1.0],
    ));

    assert!(fluid_ray_shape(27, RayFluidMode::None, || panic!("unused")).is_empty());
    assert!(fluid_ray_shape(28, RayFluidMode::SourceOnly, || panic!("unused")).is_empty());
    assert_eq!(
        fluid_ray_shape(27, RayFluidMode::SourceOnly, || Some(0)),
        source_box
    );
    assert_eq!(
        fluid_ray_shape(34, RayFluidMode::Any, || Some(0)),
        RayShape::Box(RayBox::new(
            [0.0, 0.0, 0.0],
            [1.0, f64::from(1.0_f32 / 9.0), 1.0]
        ))
    );
    assert_eq!(
        fluid_ray_shape(30, RayFluidMode::Water, || Some(27)),
        RayShape::Box(RayBox::UNIT)
    );
    assert!(fluid_ray_shape(2, RayFluidMode::Any, || panic!("unused")).is_empty());

    assert!(fluid_ray_shape(LAVA_SOURCE, RayFluidMode::None, || panic!("unused")).is_empty());
    assert!(fluid_ray_shape(LAVA_SOURCE, RayFluidMode::Water, || panic!("unused")).is_empty());
    assert!(
        fluid_ray_shape(LAVA_FALLING, RayFluidMode::SourceOnly, || panic!("unused")).is_empty()
    );
    assert_eq!(
        fluid_ray_shape(LAVA_SOURCE, RayFluidMode::SourceOnly, || Some(0)),
        source_box
    );
    assert_eq!(
        fluid_ray_shape(LAVA_LEVEL_7, RayFluidMode::Any, || Some(WATER_SOURCE)),
        RayShape::Box(RayBox::new(
            [0.0, 0.0, 0.0],
            [1.0, f64::from(1.0_f32 / 9.0), 1.0]
        ))
    );
    assert_eq!(
        fluid_ray_shape(LAVA_FALLING, RayFluidMode::Any, || Some(LAVA_SOURCE)),
        RayShape::Box(RayBox::UNIT)
    );

    let dry_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let double_slab = BlockState::slab(BlockId::OakSlab, SlabType::Double)
        .unwrap()
        .id();
    let wl_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();

    for dry in [dry_slab, double_slab] {
        assert!(!is_water(dry));
        assert!(!is_water_source(dry));
        assert!(fluid_ray_shape(dry, RayFluidMode::Any, || panic!("unused")).is_empty());
        assert!(fluid_ray_shape(dry, RayFluidMode::SourceOnly, || panic!("unused")).is_empty());
    }

    assert_eq!(
        fluid_ray_shape(WATER_FALLING, RayFluidMode::Any, || Some(wl_slab)),
        RayShape::Box(RayBox::UNIT)
    );
    assert_eq!(
        fluid_ray_shape(wl_slab, RayFluidMode::SourceOnly, || Some(wl_slab)),
        RayShape::Box(RayBox::UNIT)
    );
    assert_eq!(
        fluid_ray_shape(wl_slab, RayFluidMode::Any, || Some(LAVA_SOURCE)),
        source_box
    );
    assert_eq!(
        fluid_ray_shape(LAVA_SOURCE, RayFluidMode::Any, || Some(wl_slab)),
        source_box
    );

    for id in 0..=BLOCK_ID_MAX {
        let state = state_of(id);
        let expected_water =
            state.is_some_and(|s| s.block() == BlockId::Water || s.is_waterlogged());
        let expected_source = state.is_some_and(|s| {
            s.is_waterlogged() || (s.block() == BlockId::Water && s.water_level() == Some(0))
        });
        assert_eq!(is_water(id), expected_water, "is_water {id}");
        assert_eq!(is_water_source(id), expected_source, "is_water_source {id}");
    }

    for id in 0..BLOCK_ID_MAX {
        if !state_of(id).is_some_and(BlockState::is_waterlogged) {
            continue;
        }
        assert!(is_water(id));
        assert!(is_water_source(id));
        assert!(is_fluid(id));
        assert!(is_fluid_source(id));
        assert!(!is_lava(id));
        assert!(fluid_ray_shape(id, RayFluidMode::None, || panic!("unused")).is_empty());
        assert_eq!(
            fluid_ray_shape(id, RayFluidMode::SourceOnly, || Some(0)),
            source_box,
            "waterlogged SourceOnly {id}"
        );
        assert_eq!(
            fluid_ray_shape(id, RayFluidMode::Any, || Some(0)),
            source_box,
            "waterlogged Any {id}"
        );
        assert_eq!(
            fluid_ray_shape(id, RayFluidMode::Water, || Some(WATER_SOURCE)),
            RayShape::Box(RayBox::UNIT),
            "waterlogged under water {id}"
        );
        assert_eq!(
            fluid_ray_shape(id, RayFluidMode::Water, || Some(wl_slab)),
            RayShape::Box(RayBox::UNIT),
            "waterlogged under waterlogged {id}"
        );
    }
}
