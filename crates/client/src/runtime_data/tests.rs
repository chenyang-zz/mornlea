use super::*;
use engine::native::contracts::{
    CollisionCell, CollisionGrid, CollisionOp, CollisionRequest, MeshOp, MeshQuad, MeshScratch,
    MeshView,
};
use engine::native::{collision::NativeCollision, mesh::NativeMesh};

#[test]
fn mesh_registry_matches_world_optics_and_visibility_rules() {
    use domain::blocks::{
        ACACIA_LEAVES, ACACIA_LOG, ACACIA_PLANKS, ACACIA_SAPLING, AIR, ALLIUM, ANVIL, AZURE_BLUET,
        Axis, BARRIER, BASALT, BED_FOOT_SOUTH, BED_HEAD_EAST, BIRCH_LEAVES, BIRCH_LOG,
        BIRCH_PLANKS, BIRCH_SAPLING, BLUE_ICE, BLUE_ORCHID, BROWN_MUSHROOM, BlockId, BlockState,
        CACTUS, CHIPPED_ANVIL, CORNFLOWER, ChestType, DAMAGED_ANVIL, DANDELION, DOOR_LOWER_FIRST,
        DOOR_UPPER, DRAGON_EGG, DoorHalf, DoorHinge, DripstoneThickness, FARMLAND_DRY,
        FARMLAND_WET, FERN, FIRE, FIRE_AGE_EXTRA_BASE, GLASS, GRASS, HorizontalFacing,
        JUNGLE_LEAVES, JUNGLE_LOG, JUNGLE_PLANKS, JUNGLE_SAPLING, LARGE_FERN_LOWER,
        LARGE_FERN_UPPER, LAVA_FALLING, LAVA_LEVEL_7, LAVA_SOURCE, LILY_OF_THE_VALLEY, MELON,
        NETHERRACK, OAK_LOG, OBSIDIAN, OXEYE_DAISY, POINTED_DRIPSTONE, POPPY, PUMPKIN,
        RED_MUSHROOM, RED_SAND, SAPLING, SHORT_GRASS, SNOW_BLOCK, SNOW_LAYER_1, SNOW_LAYER_4,
        SOUL_FIRE, SOUL_SOIL, SPRUCE_LEAVES, SPRUCE_LOG, SPRUCE_PLANKS, SPRUCE_SAPLING, STONE,
        SUGAR_CANE, SlabType, TALL_GRASS_LOWER, TALL_GRASS_UPPER, TNT, TORCH_STANDING,
        TORCH_WALL_NEG_Z, VerticalDirection, WATER_LEVEL_7, WATER_SOURCE, WHITE_CONCRETE,
        WHITE_CONCRETE_POWDER, WORKBENCH, WoodSpecies, block_id, is_waterlogged_state_id, state_of,
    };
    use engine::native::contracts::MeshModel;

    const WORDS_PER_ROW: usize = (BLOCK_ID_MAX as usize).div_ceil(64);
    assert_eq!(BLOCK_ID_MAX, 1386);
    assert_eq!(WORDS_PER_ROW, 22);

    let registry = mesh_registry().unwrap();
    assert_eq!(registry.entries().len(), usize::from(BLOCK_ID_MAX));
    assert_eq!(
        registry.visibility().len(),
        usize::from(BLOCK_ID_MAX) * WORDS_PER_ROW
    );
    assert_eq!((registry.air(), registry.barrier()), (AIR, BARRIER));
    assert_eq!(registry.water_overlay_material(), Some(28));
    assert_eq!(registry.entry(BLOCK_ID_MAX), None);
    assert_eq!(registry.entry(u16::MAX), None);
    assert!(!registry.is_waterlogged(BLOCK_ID_MAX));

    let mut waterlogged_count = 0usize;
    for id in 0..BLOCK_ID_MAX {
        let entry = registry.entry(id).expect("dense entry");
        let state = state_of(id).expect("registered state");
        let waterlogged = state.is_waterlogged();
        if waterlogged {
            waterlogged_count += 1;
        }
        assert_eq!(entry.id, id);
        assert_eq!(registry.is_waterlogged(id), waterlogged, "wl {id}");
        assert_eq!(waterlogged, is_waterlogged_state_id(id), "wl id {id}");
        assert_eq!(entry.opaque, world::is_block_opaque(id), "opaque {id}");
        assert_eq!(entry.emission, world::block_emission(id), "emission {id}");
        assert_eq!(
            entry.light_attenuation,
            world::block_light_attenuation(id),
            "attenuation {id}"
        );
        if waterlogged {
            assert!(!entry.opaque, "waterlogged {id} must be non-opaque");
            assert_eq!(entry.light_attenuation, 1, "waterlogged {id} attenuation");
        }
        let expected_fluid = if waterlogged {
            14
        } else {
            match id {
                WATER_SOURCE..=WATER_LEVEL_7 => 14 - (id - WATER_SOURCE) as u8,
                LAVA_SOURCE => 14,
                LAVA_FALLING..=LAVA_LEVEL_7 => 14 - (id - LAVA_FALLING + 1) as u8,
                _ => 0,
            }
        };
        assert_eq!(entry.fluid_height, expected_fluid, "fluid {id}");
        let expected_top = match id {
            FARMLAND_DRY | FARMLAND_WET => 14,
            SNOW_LAYER_1..=SNOW_LAYER_4 => (id - SNOW_LAYER_1 + 1) as u8,
            _ => 0,
        };
        assert_eq!(entry.block_top_raw, expected_top, "top {id}");
    }
    assert_eq!(waterlogged_count, 462);

    assert_eq!(registry.entry(GRASS).unwrap().material, [3, 3, 1, 2, 3, 3]);
    assert_eq!(
        registry.entry(OAK_LOG).unwrap().material,
        [18, 18, 19, 19, 18, 18]
    );
    assert_eq!(
        registry
            .entry(BlockState::oak_log(Axis::X).id())
            .unwrap()
            .material,
        [19, 19, 18, 18, 18, 18]
    );
    assert_eq!(
        registry
            .entry(BlockState::oak_log(Axis::Z).id())
            .unwrap()
            .material,
        [18, 18, 18, 18, 19, 19]
    );
    for (facing, face_idx) in [
        (HorizontalFacing::West, 0usize),
        (HorizontalFacing::East, 1),
        (HorizontalFacing::North, 4),
        (HorizontalFacing::South, 5),
    ] {
        for lit in [false, true] {
            let entry = registry
                .entry(BlockState::furnace(facing, lit).id())
                .unwrap();
            let mut expected = [15; 6];
            expected[face_idx] = 8;
            assert_eq!(entry.material, expected, "furnace {facing:?} lit={lit}");
            assert_eq!(entry.emission, if lit { 13 } else { 0 });
        }
        for chest_type in ChestType::ALL {
            let dry = BlockState::chest(facing, chest_type);
            let wet = dry.with_waterlogged(true).expect("waterlogged chest");
            let mut expected = [20; 6];
            expected[face_idx] = 10;
            for state in [dry, wet] {
                let entry = registry.entry(state.id()).unwrap();
                assert_eq!(entry.material, expected, "chest {facing:?} {chest_type:?}");
                assert_eq!(entry.model, MeshModel::SubBoxes);
                assert!(!entry.opaque);
                assert_eq!(registry.sub_boxes(state.id()).len(), 1);
            }
        }
    }
    assert_eq!(
        registry.entry(SNOW_BLOCK).unwrap().material,
        [26, 26, 26, 25, 26, 26]
    );
    assert_eq!(
        registry.entry(WORKBENCH).unwrap().material,
        [57, 57, 58, 56, 57, 57]
    );
    assert_eq!(
        registry.entry(BED_FOOT_SOUTH).unwrap().model,
        MeshModel::Bed
    );
    assert_eq!(
        registry.entry(BED_HEAD_EAST).unwrap().material,
        [20, 20, 20, 67, 20, 20]
    );
    assert_eq!(
        registry.entry(TORCH_STANDING).unwrap().model,
        MeshModel::StandingTorch
    );
    assert_eq!(
        registry.entry(TORCH_WALL_NEG_Z).unwrap().model,
        MeshModel::WallTorchNegZ
    );
    assert_eq!(registry.entry(SAPLING).unwrap().material, [164; 6]);
    let lava = registry.entry(LAVA_SOURCE).unwrap();
    assert_eq!(lava.emission, 15);
    assert_eq!(lava.fluid_height, 14);
    assert!(!lava.opaque);
    assert_eq!(lava.light_attenuation, 0);
    assert_eq!(lava.material, [181; 6]);
    for id in LAVA_FALLING..=LAVA_LEVEL_7 {
        let flowing = registry.entry(id).unwrap();
        assert_eq!(flowing.emission, 15, "flowing lava {id}");
        assert_eq!(flowing.fluid_height, 14 - (id - LAVA_FALLING + 1) as u8);
        assert!(!flowing.opaque);
        assert_eq!(flowing.light_attenuation, 0);
        assert_eq!(flowing.material, [181; 6]);
    }
    assert_eq!(registry.entry(OBSIDIAN).unwrap().material, [250; 6]);
    assert_eq!(
        registry.entry(BASALT).unwrap().material,
        [251, 251, 252, 252, 251, 251]
    );
    assert_eq!(
        registry
            .entry(BlockState::basalt(Axis::X).id())
            .unwrap()
            .material,
        [252, 252, 251, 251, 251, 251]
    );
    assert_eq!(
        registry
            .entry(BlockState::basalt(Axis::Z).id())
            .unwrap()
            .material,
        [251, 251, 251, 251, 252, 252]
    );
    assert_eq!(registry.entry(SOUL_SOIL).unwrap().material, [253; 6]);
    assert_eq!(registry.entry(BLUE_ICE).unwrap().material, [254; 6]);
    for age in 0..=15u8 {
        let fire_id = BlockState::fire(age).unwrap().id();
        let expected_id = if age == 0 {
            FIRE
        } else {
            FIRE_AGE_EXTRA_BASE + u16::from(age - 1)
        };
        assert_eq!(fire_id, expected_id);
        let fire = registry.entry(fire_id).unwrap();
        assert_eq!(fire.emission, 15, "fire age {age}");
        assert!(!fire.opaque, "fire age {age}");
        assert_eq!(fire.light_attenuation, 0, "fire age {age}");
        assert_eq!(fire.material, [255; 6], "fire age {age}");
    }
    let soul_fire = registry.entry(SOUL_FIRE).unwrap();
    assert_eq!(soul_fire.emission, 10);
    assert!(!soul_fire.opaque);
    assert_eq!(soul_fire.light_attenuation, 0);
    assert_eq!(soul_fire.material, [452; 6]);
    let netherrack = registry.entry(NETHERRACK).unwrap();
    assert_eq!(netherrack.emission, 0);
    assert!(netherrack.opaque);
    assert_eq!(netherrack.material, [453; 6]);
    let tnt = registry.entry(TNT).unwrap();
    assert_eq!(tnt.emission, 0);
    assert!(tnt.opaque);
    assert_eq!(tnt.model, MeshModel::Default);
    assert_eq!(tnt.material, [455, 455, 457, 456, 455, 455]);
    assert_eq!(registry.entry(RED_SAND).unwrap().material, [445; 6]);
    assert_eq!(
        registry.entry(WHITE_CONCRETE_POWDER).unwrap().material,
        [446; 6]
    );
    assert_eq!(registry.entry(WHITE_CONCRETE).unwrap().material, [447; 6]);
    for (base, top_layer) in [(ANVIL, 271), (CHIPPED_ANVIL, 272), (DAMAGED_ANVIL, 273)] {
        for offset in 0..4u16 {
            let entry = registry.entry(base + offset).unwrap();
            assert_eq!(entry.material, [270, 270, 270, top_layer, 270, 270]);
            assert_eq!(entry.model, MeshModel::SubBoxes);
            assert!(!entry.opaque);
            assert!(!registry.sub_boxes(base + offset).is_empty());
        }
    }
    let dragon_egg = registry.entry(DRAGON_EGG).unwrap();
    assert_eq!(dragon_egg.material, [448; 6]);
    assert_eq!(dragon_egg.model, MeshModel::SubBoxes);
    assert!(!dragon_egg.opaque);
    assert!(!registry.sub_boxes(DRAGON_EGG).is_empty());
    let dry_dripstone = registry.entry(POINTED_DRIPSTONE).unwrap();
    assert_eq!(dry_dripstone.material, [449; 6]);
    assert_eq!(dry_dripstone.model, MeshModel::SubBoxes);
    assert!(!dry_dripstone.opaque);
    assert!(!registry.sub_boxes(POINTED_DRIPSTONE).is_empty());
    assert_eq!(dry_dripstone.fluid_height, 0);
    let wl_dripstone_id =
        BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Tip, true).id();
    let wl_dripstone = registry.entry(wl_dripstone_id).unwrap();
    assert_eq!(wl_dripstone.material, [449; 6]);
    assert_eq!(wl_dripstone.model, MeshModel::SubBoxes);
    assert!(!registry.sub_boxes(wl_dripstone_id).is_empty());
    assert_eq!(wl_dripstone.fluid_height, 14);
    assert!(registry.is_waterlogged(wl_dripstone_id));
    assert_eq!(
        registry.entry(domain::blocks::DEEPSLATE).unwrap().material,
        [183, 183, 182, 182, 183, 183]
    );
    assert_eq!(
        registry
            .entry(domain::blocks::DEEPSLATE_DIAMOND_ORE)
            .unwrap()
            .material,
        [196; 6]
    );
    for (species, side, top, planks, leaves, sapling) in [
        (WoodSpecies::Birch, 204, 205, 212, 222, 226),
        (WoodSpecies::Spruce, 206, 207, 213, 223, 227),
        (WoodSpecies::Jungle, 208, 209, 214, 224, 228),
        (WoodSpecies::Acacia, 210, 211, 215, 225, 229),
    ] {
        assert_eq!(
            registry
                .entry(BlockState::wood_log(species, Axis::Y).id())
                .unwrap()
                .material,
            [side, side, top, top, side, side]
        );
        assert_eq!(
            registry
                .entry(BlockState::wood_log(species, Axis::X).id())
                .unwrap()
                .material,
            [top, top, side, side, side, side]
        );
        assert_eq!(
            registry
                .entry(BlockState::wood_log(species, Axis::Z).id())
                .unwrap()
                .material,
            [side, side, side, side, top, top]
        );
        assert_eq!(
            registry
                .entry(species.planks_block().default_state_id())
                .unwrap()
                .material,
            [planks; 6]
        );
        assert_eq!(
            registry
                .entry(species.sapling_block().default_state_id())
                .unwrap()
                .material,
            [sapling; 6]
        );
        for distance in 1..=7u8 {
            for persistent in [false, true] {
                let leaf = BlockState::wood_leaves(species, distance, persistent)
                    .unwrap()
                    .id();
                assert_eq!(registry.entry(leaf).unwrap().material, [leaves; 6]);
            }
        }
    }
    for (id, expected) in [
        (BIRCH_LOG, [204, 204, 205, 205, 204, 204]),
        (SPRUCE_LOG, [206, 206, 207, 207, 206, 206]),
        (JUNGLE_LOG, [208, 208, 209, 209, 208, 208]),
        (ACACIA_LOG, [210, 210, 211, 211, 210, 210]),
        (BIRCH_PLANKS, [212; 6]),
        (SPRUCE_PLANKS, [213; 6]),
        (JUNGLE_PLANKS, [214; 6]),
        (ACACIA_PLANKS, [215; 6]),
        (BIRCH_LEAVES, [222; 6]),
        (SPRUCE_LEAVES, [223; 6]),
        (JUNGLE_LEAVES, [224; 6]),
        (ACACIA_LEAVES, [225; 6]),
        (BIRCH_SAPLING, [226; 6]),
        (SPRUCE_SAPLING, [227; 6]),
        (JUNGLE_SAPLING, [228; 6]),
        (ACACIA_SAPLING, [229; 6]),
        (DANDELION, [230; 6]),
        (POPPY, [231; 6]),
        (BLUE_ORCHID, [232; 6]),
        (ALLIUM, [233; 6]),
        (AZURE_BLUET, [234; 6]),
        (OXEYE_DAISY, [235; 6]),
        (CORNFLOWER, [236; 6]),
        (LILY_OF_THE_VALLEY, [237; 6]),
        (FERN, [238; 6]),
        (TALL_GRASS_LOWER, [239; 6]),
        (TALL_GRASS_UPPER, [240; 6]),
        (LARGE_FERN_LOWER, [241; 6]),
        (LARGE_FERN_UPPER, [242; 6]),
        (SUGAR_CANE, [243; 6]),
        (CACTUS, [217, 217, 216, 216, 217, 217]),
        (BROWN_MUSHROOM, [244; 6]),
        (RED_MUSHROOM, [245; 6]),
        (PUMPKIN, [219, 219, 218, 218, 219, 219]),
        (MELON, [221, 221, 220, 220, 221, 221]),
    ] {
        assert_eq!(registry.entry(id).unwrap().material, expected, "block {id}");
    }

    let vis = registry.visibility();
    let bit = |id: u16, adj: u16| -> bool {
        let row = usize::from(id) * WORDS_PER_ROW;
        let col = usize::from(adj);
        vis[row + (col >> 6)] & (1_u64 << (col & 63)) != 0
    };
    for id in 0..BLOCK_ID_MAX {
        for adj in 0..BLOCK_ID_MAX {
            let block = block_id(id).expect("registered");
            let expected = if block.is_sapling() || block.is_flower() || block.is_mushroom() {
                false
            } else if block.is_leaves() {
                adj == AIR
                    || (world::is_water(adj) && !block_id(adj).is_some_and(BlockId::is_leaves))
            } else {
                match block {
                    BlockId::Air
                    | BlockId::Wheat
                    | BlockId::Potato
                    | BlockId::Carrot
                    | BlockId::ShortGrass
                    | BlockId::Fern
                    | BlockId::TallGrass
                    | BlockId::LargeFern
                    | BlockId::SugarCane
                    | BlockId::Fire
                    | BlockId::SoulFire => false,
                    BlockId::Water => !world::is_block_opaque(adj) && !world::is_water(adj),
                    BlockId::Glass
                    | BlockId::Torch
                    | BlockId::RedstoneTorch
                    | BlockId::SoulTorch
                    | BlockId::SnowLayer => adj == AIR,
                    BlockId::Lava => !world::is_lava(adj) && !world::is_block_opaque(adj),
                    BlockId::Cactus => {
                        block_id(adj) != Some(BlockId::Cactus) && !world::is_block_opaque(adj)
                    }
                    _ => !world::is_block_opaque(adj),
                }
            };
            assert_eq!(bit(id, adj), expected, "vis ({id}, {adj})");
        }
    }
    let dry_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let wl_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    assert!(bit(WATER_SOURCE, AIR));
    assert!(bit(WATER_SOURCE, GLASS));
    assert!(bit(WATER_SOURCE, dry_slab));
    assert!(!bit(WATER_SOURCE, STONE));
    assert!(!bit(WATER_SOURCE, WATER_SOURCE));
    assert!(!bit(WATER_SOURCE, wl_slab));
    let aged_cactus = BlockState::cactus(7).unwrap().id();
    assert!(bit(CACTUS, AIR));
    assert!(bit(CACTUS, SHORT_GRASS));
    assert!(!bit(CACTUS, CACTUS));
    assert!(!bit(CACTUS, aged_cactus));
    assert!(!bit(CACTUS, STONE));
    for distance in 1..=7u8 {
        for persistent in [false, true] {
            let leaf_state = BlockState::leaves(distance, persistent).unwrap();
            let leaf = leaf_state.id();
            let wl_leaf = leaf_state.with_waterlogged(true).unwrap().id();
            assert_eq!(registry.entry(leaf).unwrap().material, [12; 6]);
            assert!(bit(leaf, AIR));
            assert!(bit(leaf, WATER_SOURCE));
            assert!(bit(leaf, wl_slab));
            assert!(!bit(leaf, GLASS));
            assert!(!bit(leaf, leaf));
            assert!(!bit(leaf, wl_leaf));
            assert!(!bit(WATER_SOURCE, wl_leaf));
        }
    }
    for facing in HorizontalFacing::ALL {
        for half in DoorHalf::ALL {
            for hinge in DoorHinge::ALL {
                for open in [false, true] {
                    let door = BlockState::door(facing, half, hinge, open).id();
                    assert_eq!(registry.entry(door).unwrap().material, [55; 6]);
                    assert!(bit(door, AIR));
                    assert!(bit(door, GLASS));
                    assert!(!bit(door, STONE));
                }
            }
        }
    }
    assert!(bit(DOOR_LOWER_FIRST, AIR));
    assert!(bit(DOOR_UPPER, GLASS));
    assert!(bit(DOOR_LOWER_FIRST, DOOR_UPPER));
    assert!(bit(LAVA_SOURCE, AIR));
    assert!(!bit(LAVA_SOURCE, LAVA_SOURCE));
    assert!(!bit(LAVA_SOURCE, LAVA_FALLING));
    assert!(!bit(LAVA_FALLING, LAVA_SOURCE));
    assert!(!bit(LAVA_FALLING, LAVA_LEVEL_7));
    assert!(bit(LAVA_FALLING, AIR));
    assert!(!bit(LAVA_SOURCE, STONE));
    assert!(bit(LAVA_SOURCE, WATER_SOURCE));
    assert!(!bit(FIRE, AIR));
    assert!(!bit(BlockState::fire(15).unwrap().id(), AIR));
    assert!(!bit(SOUL_FIRE, AIR));
    assert!(bit(NETHERRACK, AIR));
    assert!(!bit(NETHERRACK, STONE));
    assert!(bit(TNT, AIR));
    assert!(!bit(TNT, STONE));
    assert!(bit(OBSIDIAN, AIR));
    assert!(!bit(OBSIDIAN, BASALT));
}

#[test]
fn collision_shapes_preserve_loaded_empty_and_registered_bounds() {
    use domain::blocks::{BlockState, DoorHalf, DoorHinge, HorizontalFacing};

    assert_eq!(
        block_collision_box(BLOCK_ID_MAX),
        Err(ClientError::InvalidInput)
    );
    assert_eq!(
        block_collision_box(u16::MAX),
        Err(ClientError::InvalidInput)
    );
    for id in [0, 27, 34, 37, 44, 46, 61, 71, 75, 84, 85, 88, 89, 90] {
        assert_eq!(block_collision_box(id).unwrap(), None, "id {id}");
    }
    for id in [1, 2, 19, 26] {
        assert_eq!(block_collision_box(id).unwrap(), Some(CollisionBox::UNIT));
    }
    for (ids, height) in [
        (&[35, 36][..], 15.0 / 16.0),
        (&[76, 77, 78, 79, 80, 81, 82, 83][..], 9.0 / 16.0),
    ] {
        for &id in ids {
            assert_eq!(
                block_collision_box(id).unwrap(),
                Some(CollisionBox::new([0.0; 3], [1.0, height, 1.0]))
            );
        }
    }
    for (id, expected) in [
        (
            domain::blocks::CACTUS,
            Some(CollisionBox::new(
                [1.0 / 16.0, 0.0, 1.0 / 16.0],
                [15.0 / 16.0, 1.0, 15.0 / 16.0],
            )),
        ),
        (domain::blocks::PUMPKIN, Some(CollisionBox::UNIT)),
        (domain::blocks::MELON, Some(CollisionBox::UNIT)),
        (domain::blocks::BIRCH_LOG, Some(CollisionBox::UNIT)),
        (domain::blocks::BIRCH_LEAVES, Some(CollisionBox::UNIT)),
        (domain::blocks::DANDELION, None),
        (domain::blocks::FERN, None),
        (domain::blocks::TALL_GRASS_LOWER, None),
        (domain::blocks::TALL_GRASS_UPPER, None),
        (domain::blocks::LARGE_FERN_LOWER, None),
        (domain::blocks::SUGAR_CANE, None),
        (domain::blocks::BROWN_MUSHROOM, None),
        (domain::blocks::BIRCH_SAPLING, None),
        (domain::blocks::LAVA_FALLING, None),
        (domain::blocks::LAVA_LEVEL_7, None),
        (domain::blocks::FIRE, None),
        (BlockState::fire(15).unwrap().id(), None),
        (domain::blocks::SOUL_FIRE, None),
        (domain::blocks::NETHERRACK, Some(CollisionBox::UNIT)),
        (domain::blocks::TNT, Some(CollisionBox::UNIT)),
        (domain::blocks::OBSIDIAN, Some(CollisionBox::UNIT)),
        (domain::blocks::BASALT, Some(CollisionBox::UNIT)),
        (domain::blocks::SOUL_SOIL, Some(CollisionBox::UNIT)),
        (domain::blocks::BLUE_ICE, Some(CollisionBox::UNIT)),
    ] {
        assert_eq!(block_collision_box(id).unwrap(), expected, "id {id}");
    }
    for facing in HorizontalFacing::ALL {
        for half in DoorHalf::ALL {
            for hinge in DoorHinge::ALL {
                for open in [false, true] {
                    let id = BlockState::door(facing, half, hinge, open).id();
                    let dir = if !open {
                        facing
                    } else {
                        match hinge {
                            DoorHinge::Left => facing.counter_clockwise(),
                            DoorHinge::Right => facing.clockwise(),
                        }
                    };
                    let (minimum, maximum) = match dir {
                        HorizontalFacing::South => ([0.0, 0.0, 13.0 / 16.0], [1.0; 3]),
                        HorizontalFacing::West => ([0.0; 3], [3.0 / 16.0, 1.0, 1.0]),
                        HorizontalFacing::North => ([0.0; 3], [1.0, 1.0, 3.0 / 16.0]),
                        HorizontalFacing::East => ([13.0 / 16.0, 0.0, 0.0], [1.0; 3]),
                    };
                    assert_eq!(
                        block_collision_box(id).unwrap(),
                        Some(CollisionBox::new(minimum, maximum)),
                        "door {id} facing={facing:?} half={half:?} hinge={hinge:?} open={open}"
                    );
                }
            }
        }
    }
}

#[test]
fn native_collision_lands_on_real_stone_bed_and_farmland() {
    use engine::native::contracts::Aabb;
    let to_cell = |id| {
        let mut boxes = [Aabb {
            minimum: [0.0; 3],
            maximum: [0.0; 3],
        }; 8];
        match block_collision_box(id).unwrap() {
            Some(b) => {
                boxes[0] = Aabb {
                    minimum: b.minimum.map(|v| v as f32),
                    maximum: b.maximum.map(|v| v as f32),
                };
                CollisionCell::try_new(true, boxes, 1).unwrap()
            }
            None => CollisionCell::try_new(true, boxes, 0).unwrap(),
        }
    };
    for (id, height) in [(2, 1.0), (35, 15.0 / 16.0), (76, 9.0 / 16.0)] {
        let mut cells = vec![to_cell(0); 6 * 6 * 6];
        cells[(2 * 6 + 2) * 6 + 2] = to_cell(id);
        let grid = CollisionGrid::try_new([-2, -2, -2], [6, 6, 6], &cells).unwrap();
        let result = NativeCollision
            .resolve(&CollisionRequest {
                position: [0.5, 2.0, 0.5],
                displacement: [0.0, -2.0, 0.0],
                began_grounded: false,
                step_height: 0.0,
                grid,
            })
            .unwrap();
        assert_eq!(result.position, [0.5, height, 0.5], "id {id}");
        assert!(result.on_ground);
        assert!(!result.hit_unknown);
    }
}

#[test]
fn native_mesh_uses_real_stone_water_plant_snow_bed_and_lava() {
    use domain::blocks::LAVA_SOURCE;

    let registry = mesh_registry().unwrap();
    let words_per_row = usize::from(BLOCK_ID_MAX).div_ceil(64);
    assert_eq!(registry.entries().len(), usize::from(BLOCK_ID_MAX));
    assert_eq!(
        registry.visibility().len(),
        usize::from(BLOCK_ID_MAX) * words_per_row
    );
    assert_eq!((registry.air(), registry.barrier()), (0, 1));
    assert_eq!(registry.entries()[89].material, [164; 6]);
    assert_eq!(
        registry.entries()[usize::from(LAVA_SOURCE)].material,
        [181; 6]
    );
    let mut scratch = MeshScratch::try_new().unwrap();
    for (id, count) in [(2, 6), (27, 6), (84, 4), (85, 6), (76, 5), (LAVA_SOURCE, 6)] {
        let mut blocks = vec![0; 110592].into_boxed_slice();
        blocks[13 * 4096 + (8 * 16 + 8) * 16 + 8] = id;
        let blocks: &[u16; 110592] = blocks.as_ref().try_into().unwrap();
        let view = MeshView {
            blocks,
            heights_present: &[false; 9],
            heights: &[[0; 256]; 9],
            section_origin_y: 0,
            registry: &registry,
        };
        let mut output = [MeshQuad::default(); 64];
        let actual = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        assert_eq!(actual, count, "id {id}");
        assert!(output[..actual].iter().all(|q| if id == 2 {
            q.material() == 0
        } else {
            q.material() != 0
        }));
        if id == 84 {
            assert!(
                output[..actual]
                    .iter()
                    .all(|q| q.face() == 6 || q.face() == 7)
            );
        }
        if id == 85 {
            assert!(output[..actual].iter().any(|q| q.corners() == [1; 4]));
        }
        if id == 76 {
            assert!(output[..actual].iter().any(|q| q.corners() == [8; 4]));
        }
        if id == LAVA_SOURCE {
            assert!(
                output[..actual]
                    .iter()
                    .all(|q| q.material() == 181 && q.light() == 0x0e),
                "dark lava quads: {:?}",
                &output[..actual]
            );
            assert!(
                output[..actual]
                    .iter()
                    .any(|q| q.face() == 3 && q.corners() == [14; 4])
            );
            let mut sky_heights = [[-65_i16; 256]; 9];
            sky_heights[4][8 * 16 + 8] = 8;
            let sky_view = MeshView {
                blocks,
                heights_present: &[true; 9],
                heights: &sky_heights,
                section_origin_y: 0,
                registry: &registry,
            };
            let sky_actual = NativeMesh
                .mesh(&sky_view, &mut scratch, &mut output)
                .unwrap();
            assert_eq!(sky_actual, 6);
            for q in &output[..sky_actual] {
                assert_eq!(q.material(), 181);
                let expected = if q.face() == 2 { 0xee } else { 0xfe };
                assert_eq!(q.light(), expected, "open-sky lava quad {q:?}");
            }

            let mut stone_under = vec![0; 110592].into_boxed_slice();
            stone_under[13 * 4096 + (7 * 16 + 8) * 16 + 8] = 2;
            stone_under[13 * 4096 + (8 * 16 + 8) * 16 + 8] = LAVA_SOURCE;
            let stone_under: &[u16; 110592] = stone_under.as_ref().try_into().unwrap();
            for (heights_present, expected_top_light) in [([false; 9], 0x0f), ([true; 9], 0xef)] {
                let view = MeshView {
                    blocks: stone_under,
                    heights_present: &heights_present,
                    heights: &sky_heights,
                    section_origin_y: 0,
                    registry: &registry,
                };
                let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
                let top = output[..n]
                    .iter()
                    .find(|q| q.face() == 3 && q.x() == 8 && q.y() == 7 && q.z() == 8)
                    .expect("stone top face under lava");
                assert_eq!(top.light(), expected_top_light);
            }
        }
    }
}

#[test]
fn native_mesh_renders_flora_cross_quads_and_culls_stacked_cactus_seams() {
    use domain::blocks::{
        BIRCH_SAPLING, BROWN_MUSHROOM, CACTUS, DANDELION, MELON, PUMPKIN, SUGAR_CANE,
        TALL_GRASS_UPPER,
    };

    let registry = mesh_registry().unwrap();
    let mut scratch = MeshScratch::try_new().unwrap();
    let mut output = [MeshQuad::default(); 64];
    let cell = |x: usize, y: usize, z: usize| 13 * 4096 + y * 256 + z * 16 + x;

    for (id, expected_material) in [
        (BIRCH_SAPLING, 226),
        (DANDELION, 230),
        (TALL_GRASS_UPPER, 240),
        (SUGAR_CANE, 243),
        (BROWN_MUSHROOM, 244),
    ] {
        let mut blocks = Box::new([0_u16; 110592]);
        blocks[cell(8, 8, 8)] = id;
        let view = MeshView {
            blocks: &blocks,
            heights_present: &[false; 9],
            heights: &[[0; 256]; 9],
            section_origin_y: 0,
            registry: &registry,
        };
        let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        assert_eq!(n, 4, "flora block {id} must emit 4 cross quads");
        assert!(
            output[..n]
                .iter()
                .all(|q| (q.face() == 6 || q.face() == 7) && q.material() == expected_material),
            "flora block {id} quads: {:?}",
            &output[..n]
        );
    }

    let mut stacked_cactus = Box::new([0_u16; 110592]);
    stacked_cactus[cell(8, 8, 8)] = CACTUS;
    stacked_cactus[cell(8, 9, 8)] = CACTUS;
    let cactus_view = MeshView {
        blocks: &stacked_cactus,
        heights_present: &[false; 9],
        heights: &[[0; 256]; 9],
        section_origin_y: 0,
        registry: &registry,
    };
    let n = NativeMesh
        .mesh(&cactus_view, &mut scratch, &mut output)
        .unwrap();
    let mut top_faces = 0usize;
    let mut bottom_faces = 0usize;
    let mut side_faces = 0usize;
    for q in &output[..n] {
        match q.face() {
            2 => {
                bottom_faces += 1;
                assert_eq!(q.material(), 216);
                assert_eq!(q.y(), 8, "only lower cactus exposes bottom face");
            }
            3 => {
                top_faces += 1;
                assert_eq!(q.material(), 216);
                assert_eq!(q.y(), 9, "only upper cactus exposes top face");
            }
            0 | 1 | 4 | 5 => {
                side_faces += 1;
                assert_eq!(q.material(), 217);
            }
            other => panic!("unexpected cactus face {other}"),
        }
    }
    assert_eq!((bottom_faces, top_faces), (1, 1));
    assert!(side_faces >= 4, "stacked cactus keeps outer side faces");

    for (id, cap, side) in [(PUMPKIN, 218, 219), (MELON, 220, 221)] {
        let mut blocks = Box::new([0_u16; 110592]);
        blocks[cell(8, 8, 8)] = id;
        let view = MeshView {
            blocks: &blocks,
            heights_present: &[false; 9],
            heights: &[[0; 256]; 9],
            section_origin_y: 0,
            registry: &registry,
        };
        let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        assert_eq!(n, 6, "cube block {id}");
        for q in &output[..n] {
            let expected = if q.face() == 2 || q.face() == 3 {
                cap
            } else {
                side
            };
            assert_eq!(q.material(), expected, "block {id} face {}", q.face());
        }
    }
}

#[test]
fn native_mesh_lights_stone_under_a_torch_water_and_lit_furnace() {
    use domain::blocks::{BlockState, HorizontalFacing};

    let registry = mesh_registry().unwrap();
    let mut blocks = Box::new([0_u16; 110592]);
    let mut heights = [[-65_i16; 256]; 9];
    let cell = |x: usize, y: usize, z: usize| 13 * 4096 + y * 256 + z * 16 + x;
    let mut scratch = MeshScratch::try_new().unwrap();
    let mut output = [MeshQuad::default(); 128];
    for x in [7, 8] {
        blocks[cell(x, 0, 8)] = 2;
        heights[4][8 * 16 + x] = 1;
    }
    blocks[cell(7, 1, 8)] = 71;
    for water in 27..=34 {
        blocks[cell(8, 1, 8)] = water;
        let view = MeshView {
            blocks: &blocks,
            heights_present: &[true; 9],
            heights: &heights,
            section_origin_y: 0,
            registry: &registry,
        };
        let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        let floor_light = |x| {
            output[..n]
                .iter()
                .find(|q| q.face() == 3 && q.y() == 0 && q.z() == 8 && q.x() == x)
                .expect("stone top face")
                .light()
        };
        assert_eq!(floor_light(7), 0xfe, "direct sun and torch emission");
        assert_eq!(floor_light(8), 0xed, "water id {water}");
    }

    let mut dark = Box::new([0_u16; 110592]);
    dark[cell(8, 0, 9)] = 2;
    for (lit, expected_light) in [(false, 0x00_u8), (true, 0x0c_u8)] {
        dark[cell(8, 1, 8)] = BlockState::furnace(HorizontalFacing::South, lit).id();
        let view = MeshView {
            blocks: &dark,
            heights_present: &[false; 9],
            heights: &[[0; 256]; 9],
            section_origin_y: 0,
            registry: &registry,
        };
        let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        let front = output[..n]
            .iter()
            .find(|q| q.face() == 5 && q.x() == 8 && q.y() == 1 && q.z() == 8)
            .expect("furnace south face");
        assert_eq!(front.material(), 8);
        let adj_floor = output[..n]
            .iter()
            .find(|q| q.face() == 3 && q.x() == 8 && q.y() == 0 && q.z() == 9)
            .expect("adjacent stone top");
        assert_eq!(adj_floor.light(), expected_light, "furnace lit={lit}");
    }
}

#[test]
fn native_mesh_emits_level_15_light_for_lava_levels_and_fire_cross_quads() {
    use domain::blocks::{
        BlockState, FIRE, LAVA_FALLING, LAVA_LEVEL_7, LAVA_SOURCE, NETHERRACK, SOUL_FIRE, STONE,
    };

    let registry = mesh_registry().unwrap();
    let mut scratch = MeshScratch::try_new().unwrap();
    let mut output = [MeshQuad::default(); 128];
    let cell = |x: usize, y: usize, z: usize| 13 * 4096 + y * 256 + z * 16 + x;
    let aged_fire = BlockState::fire(15).unwrap().id();

    for emitter in std::iter::once(LAVA_SOURCE)
        .chain(LAVA_FALLING..=LAVA_LEVEL_7)
        .chain([FIRE, aged_fire])
    {
        let mut blocks = Box::new([0_u16; 110592]);
        blocks[cell(8, 8, 8)] = emitter;
        blocks[cell(8, 7, 8)] = STONE;
        blocks[cell(9, 7, 8)] = STONE;
        let view = MeshView {
            blocks: &blocks,
            heights_present: &[false; 9],
            heights: &[[0; 256]; 9],
            section_origin_y: 0,
            registry: &registry,
        };
        let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        let under_top = output[..n]
            .iter()
            .find(|q| q.face() == 3 && q.x() == 8 && q.y() == 7 && q.z() == 8)
            .expect("stone top under emitter");
        assert_eq!(under_top.light(), 0x0f, "direct light from {emitter}");
        let adjacent_top = output[..n]
            .iter()
            .find(|q| q.face() == 3 && q.x() == 9 && q.y() == 7 && q.z() == 8)
            .expect("adjacent air-topped stone");
        assert_eq!(
            adjacent_top.light(),
            0x0e,
            "adjacent air light from {emitter}"
        );
        if emitter == FIRE || emitter == aged_fire {
            let fire_quads: Vec<_> = output[..n].iter().filter(|q| q.material() == 255).collect();
            assert_eq!(fire_quads.len(), 4, "fire must emit 4 cross quads");
            assert!(
                fire_quads
                    .iter()
                    .all(|q| (q.face() == 6 || q.face() == 7) && q.light() == 0x0e),
                "fire cross quads must sample level-14 air-above light: {fire_quads:?}"
            );
        } else {
            let expected_height = if emitter == LAVA_SOURCE {
                14
            } else {
                14 - (emitter - LAVA_FALLING + 1) as u8
            };
            let top = output[..n]
                .iter()
                .find(|q| q.face() == 3 && q.x() == 8 && q.y() == 8 && q.z() == 8)
                .expect("lava top face");
            assert_eq!(top.material(), 181);
            assert_eq!(top.corners(), [expected_height; 4], "lava id {emitter}");
            assert_eq!(top.light(), 0x0e, "lava air-above light for {emitter}");
        }
    }

    let mut soul_blocks = Box::new([0_u16; 110592]);
    soul_blocks[cell(8, 8, 8)] = SOUL_FIRE;
    soul_blocks[cell(8, 7, 8)] = NETHERRACK;
    soul_blocks[cell(9, 7, 8)] = STONE;
    let soul_view = MeshView {
        blocks: &soul_blocks,
        heights_present: &[false; 9],
        heights: &[[0; 256]; 9],
        section_origin_y: 0,
        registry: &registry,
    };
    let n = NativeMesh
        .mesh(&soul_view, &mut scratch, &mut output)
        .unwrap();
    let soul_quads: Vec<_> = output[..n].iter().filter(|q| q.material() == 452).collect();
    assert_eq!(soul_quads.len(), 4, "soul fire must emit 4 cross quads");
    assert!(
        soul_quads
            .iter()
            .all(|q| (q.face() == 6 || q.face() == 7) && q.light() == 0x09),
        "soul fire cross quads must sample level-9 air-above light: {soul_quads:?}"
    );
    let netherrack_top = output[..n]
        .iter()
        .find(|q| q.face() == 3 && q.x() == 8 && q.y() == 7 && q.z() == 8)
        .expect("netherrack top under soul fire");
    assert_eq!(netherrack_top.material(), 453);
    assert_eq!(netherrack_top.light(), 0x0a);
    let adjacent_top = output[..n]
        .iter()
        .find(|q| q.face() == 3 && q.x() == 9 && q.y() == 7 && q.z() == 8)
        .expect("adjacent air-topped stone");
    assert_eq!(adjacent_top.light(), 0x09);
}

#[test]
fn seeded_world_inputs_preserve_dimension_fluid_and_water_identity() {
    for (dimension, expected) in [
        (
            Dimension::OVERWORLD,
            "4d475731030000002a00000000000000c0ffffff400100000000020003000400050019000f0018001000080007001100130000005400cabe96547767ae059c8957483d42f88f7287596fb0c4c36e270a254bcc39b68ee5944452d8fdf532fa9d4793147a8dd3047ca6cd2886c10151497bbde4b5ac0d4a6a03c53eec3f192b178280e9691363643b7de3f31b9091462aef9222b79e3006c92965c2d9f0fe2c62d4d15c4d8c9bad404eee7e5612832ed01eb23c45760e3708b8eb5b79f918cfdd00a56875a716f7f45dbc31ea8aa415f69802df41e7e8b16c1fa9db2d84231ac0d24c7fb9dadc9a5511506174bae181c8d6a86d3ac6fb8b2085b33307385ae26ba1bf2426a37371af78950c36edf18821bbced70fdec7a2532f66f2d50997fc434f1ce6e0abaa70a01d5835b49f5effcb600b3499105fcabe96547767ae059c8957483d42f88f7287596fb0c4c36e270a254bcc39b68ee5944452d8fdf532fa9d4793147a8dd3047ca6cd2886c10151497bbde4b5ac0d4a6a03c53eec3f192b178280e9691363643b7de3f31b9091462aef9222b79e3006c92965c2d9f0fe2c62d4d15c4d8c9bad404eee7e5612832ed01eb23c45760e3708b8eb5b79f918cfdd00a56875a716f7f45dbc31ea8aa415f69802df41e7e8b16c1fa9db2d84231ac0d24c7fb9dadc9a5511506174bae181c8d6a86d3ac6fb8b2085b33307385ae26ba1bf2426a37371af78950c36edf18821bbced70fdec7a2532f66f2d50997fc434f1ce6e0abaa70a01d5835b49f5effcb600b3499105f",
        ),
        (
            Dimension::DEPTHS,
            "4d475731030000003f7c4a7fb979379ec0ffffff400100000000020003000400050019000f00180010000800070011001300000054004f76481a3f6f9b290367f630c74da7057e59baaf1880c3bd3aacbeff024039757860ad5dcb9d1f9e1e08318f2dc1b7d5dedc94717cc5f3814557680a2fa232d28daaf0386a5a0fed365ec26e9cb398d6dae0f73766fdfe6133d7b2432e9fb6d0a10c26043e094955f88306b9d9442751998b419a2ba98a4ef472e35fe2c63d9170a4cf86f5e1d8017d56e728bfb42c1393a34685105b52128cf9e9f2a684f1a5c8ca6382e56447cedb530777b019e6d4fbb8ab627935226d166987ebeffa96eabca8d39790237b501d20fc920bb13b006bb58874cd1cdd650ecc7a6c1454e4c034581b89c4ec0de8ee157f4a4bdfc9215c11ae8e73bb2442254c95d1172a3ca04f76481a3f6f9b290367f630c74da7057e59baaf1880c3bd3aacbeff024039757860ad5dcb9d1f9e1e08318f2dc1b7d5dedc94717cc5f3814557680a2fa232d28daaf0386a5a0fed365ec26e9cb398d6dae0f73766fdfe6133d7b2432e9fb6d0a10c26043e094955f88306b9d9442751998b419a2ba98a4ef472e35fe2c63d9170a4cf86f5e1d8017d56e728bfb42c1393a34685105b52128cf9e9f2a684f1a5c8ca6382e56447cedb530777b019e6d4fbb8ab627935226d166987ebeffa96eabca8d39790237b501d20fc920bb13b006bb58874cd1cdd650ecc7a6c1454e4c034581b89c4ec0de8ee157f4a4bdfc9215c11ae8e73bb2442254c95d1172a3ca0",
        ),
    ] {
        let params = worldgen_params(42, domain::WorldPreset::Default, dimension, false).unwrap();
        let mut bytes = b"MGW1".to_vec();
        bytes.extend(3u32.to_le_bytes());
        bytes.extend(params.seed().to_le_bytes());
        bytes.extend((-64i32).to_le_bytes());
        bytes.extend(320i32.to_le_bytes());
        for id in params.materials().as_slice() {
            bytes.extend(id.to_le_bytes());
        }
        bytes.extend(params.perm());
        let actual: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(actual, expected);
        assert_eq!(
            worldgen_params(42, domain::WorldPreset::Default, dimension, true)
                .unwrap()
                .materials()
                .water,
            27
        );
    }
    for id in 0..=BLOCK_ID_MAX {
        let expected_water = (27..=34).contains(&id) || domain::blocks::is_waterlogged_state_id(id);
        assert_eq!(world::is_water(id), expected_water, "is_water {id}");
        assert_eq!(
            world::is_lava(id),
            id == domain::blocks::LAVA_SOURCE
                || (domain::blocks::LAVA_FALLING..=domain::blocks::LAVA_LEVEL_7).contains(&id),
            "is_lava {id}"
        );
    }
    assert!(!world::is_water(u16::MAX));
    assert!(Dimension::new(2).is_err());
}

#[test]
fn native_mesh_emits_dual_pass_waterlogged_quads_and_culls_adjacent_water() {
    use domain::blocks::{
        BlockId, BlockState, ChestType, HorizontalFacing, SlabType, StairShape, VerticalHalf,
        WATER_SOURCE,
    };

    let registry = mesh_registry().unwrap();
    let rebuilt = rebuild_mesh_registry_with_entries(&registry, registry.entries()).unwrap();
    assert_eq!(rebuilt.water_overlay_material(), Some(28));

    let wl_stairs = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::North,
        VerticalHalf::Bottom,
        StairShape::Straight,
    )
    .unwrap()
    .with_waterlogged(true)
    .unwrap()
    .id();
    let wl_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wl_chest = BlockState::chest(HorizontalFacing::South, ChestType::Single)
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wl_leaves = BlockState::leaves(1, true)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    assert!(rebuilt.is_waterlogged(wl_slab));

    let mut scratch = MeshScratch::try_new().unwrap();
    let mut output = [MeshQuad::default(); 256];
    let cell = |x: usize, y: usize, z: usize| 13 * 4096 + y * 256 + z * 16 + x;

    for (label, id, expect_sub_boxes, expected_materials) in [
        ("stairs", wl_stairs, true, &[20u16][..]),
        ("slab", wl_slab, true, &[20u16][..]),
        ("chest", wl_chest, true, &[10u16, 20u16][..]),
        ("leaves", wl_leaves, false, &[12u16][..]),
    ] {
        let mut blocks = Box::new([0_u16; 110592]);
        blocks[cell(8, 8, 8)] = id;
        let view = MeshView {
            blocks: &blocks,
            heights_present: &[false; 9],
            heights: &[[0; 256]; 9],
            section_origin_y: 0,
            registry: &registry,
        };
        let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        let block_quads: Vec<_> = output[..n].iter().filter(|q| q.material() != 28).collect();
        let water_quads: Vec<_> = output[..n].iter().filter(|q| q.material() == 28).collect();
        assert!(!block_quads.is_empty(), "{label} must emit block quads");
        assert!(
            block_quads
                .iter()
                .all(|q| expected_materials.contains(&q.material())),
            "{label} unexpected block materials: {:?}",
            block_quads
        );
        if expect_sub_boxes {
            assert!(
                block_quads.iter().all(|q| q.sub_bounds().is_some()),
                "{label} block quads must be sub-boxes"
            );
        } else {
            assert_eq!(block_quads.len(), 6, "{label} must emit 6 full-cube faces");
            assert!(
                block_quads
                    .iter()
                    .all(|q| q.sub_bounds().is_none() && q.corners() == [0; 4]),
                "{label} cube must remain undeformed"
            );
        }
        assert_eq!(
            water_quads.len(),
            6,
            "{label} must emit 6 water overlay faces"
        );
        assert!(water_quads.iter().all(|q| q.sub_bounds().is_none()));
        let top = water_quads
            .iter()
            .find(|q| q.face() == 3)
            .expect("water top quad");
        assert_eq!(top.corners(), [14; 4], "{label} water top height");
    }

    let mut row = Box::new([0_u16; 110592]);
    let flowing = WATER_SOURCE + 4;
    row[cell(3, 8, 8)] = flowing;
    row[cell(4, 8, 8)] = wl_slab;
    row[cell(5, 8, 8)] = WATER_SOURCE;
    let view = MeshView {
        blocks: &row,
        heights_present: &[false; 9],
        heights: &[[0; 256]; 9],
        section_origin_y: 0,
        registry: &registry,
    };
    let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
    let quads = &output[..n];
    assert!(
        !quads
            .iter()
            .any(|q| (q.x(), q.y(), q.z()) == (4, 8, 8) && q.material() == 28 && q.face() == 1),
        "waterlogged PosX water face must cull against WATER_SOURCE"
    );
    assert!(
        !quads
            .iter()
            .any(|q| (q.x(), q.y(), q.z()) == (5, 8, 8) && q.material() == 28 && q.face() == 0),
        "WATER_SOURCE NegX face must cull against waterlogged slab"
    );
    assert!(
        !quads
            .iter()
            .any(|q| (q.x(), q.y(), q.z()) == (4, 8, 8) && q.material() == 28 && q.face() == 0),
        "waterlogged NegX water face must cull against flowing water"
    );
    let flow_top = quads
        .iter()
        .find(|q| (q.x(), q.y(), q.z()) == (3, 8, 8) && q.material() == 28 && q.face() == 3)
        .expect("flowing water top");
    let wl_top = quads
        .iter()
        .find(|q| (q.x(), q.y(), q.z()) == (4, 8, 8) && q.material() == 28 && q.face() == 3)
        .expect("waterlogged top");
    let src_top = quads
        .iter()
        .find(|q| (q.x(), q.y(), q.z()) == (5, 8, 8) && q.material() == 28 && q.face() == 3)
        .expect("source water top");
    assert_eq!(flow_top.corners()[3], wl_top.corners()[0]);
    assert_eq!(flow_top.corners()[2], wl_top.corners()[1]);
    assert_eq!(wl_top.corners()[3], src_top.corners()[0]);
    assert_eq!(wl_top.corners()[2], src_top.corners()[1]);
    assert_eq!(wl_top.corners()[3], 14);
}

#[test]
fn mesh_registry_covers_survival_core_blocks_models_emission_and_waterlogging() {
    use domain::blocks::{
        BOOKSHELF, BedPart, BlockId, BlockState, COAL_BLOCK, COPPER_BLOCK, DIAMOND_BLOCK, DyeColor,
        ENCHANTING_TABLE, Facing6, GLOWSTONE, GOLD_BLOCK, HorizontalFacing, LAPIS_BLOCK,
        REDSTONE_BLOCK, SANDSTONE,
    };
    use engine::native::contracts::MeshModel;

    let registry = mesh_registry().unwrap();

    for (id, expected_material, expected_emission) in [
        (SANDSTONE, [258, 258, 259, 257, 258, 258], 0u8),
        (COAL_BLOCK, [260; 6], 0),
        (COPPER_BLOCK, [261; 6], 0),
        (GOLD_BLOCK, [262; 6], 0),
        (REDSTONE_BLOCK, [263; 6], 0),
        (LAPIS_BLOCK, [264; 6], 0),
        (DIAMOND_BLOCK, [265; 6], 0),
        (GLOWSTONE, [266; 6], 15),
        (BOOKSHELF, [277, 277, 20, 20, 277, 277], 0),
    ] {
        let entry = registry.entry(id).unwrap();
        assert_eq!(entry.material, expected_material, "material {id}");
        assert_eq!(entry.emission, expected_emission, "emission {id}");
        assert_eq!(entry.model, MeshModel::Default, "model {id}");
    }

    let enchanting = registry.entry(ENCHANTING_TABLE).unwrap();
    assert_eq!(enchanting.material, [275, 275, 276, 274, 275, 275]);
    assert_eq!(enchanting.emission, 7);
    assert_eq!(enchanting.model, MeshModel::SubBoxes);
    assert!(!registry.sub_boxes(ENCHANTING_TABLE).is_empty());

    for (block, top_layer) in [
        (BlockId::Anvil, 271u16),
        (BlockId::ChippedAnvil, 272),
        (BlockId::DamagedAnvil, 273),
    ] {
        for facing in HorizontalFacing::ALL {
            let id = BlockState::anvil(block, facing).unwrap().id();
            let entry = registry.entry(id).unwrap();
            assert_eq!(entry.material, [270, 270, 270, top_layer, 270, 270]);
            assert_eq!(entry.model, MeshModel::SubBoxes);
            assert!(!registry.sub_boxes(id).is_empty());
        }
    }

    for (facing, face_idx, opp_idx) in [
        (Facing6::West, 0usize, 1usize),
        (Facing6::East, 1, 0),
        (Facing6::Down, 2, 3),
        (Facing6::Up, 3, 2),
        (Facing6::North, 4, 5),
        (Facing6::South, 5, 4),
    ] {
        for open in [false, true] {
            let id = BlockState::barrel(facing, open).id();
            let mut expected = [280u16; 6];
            expected[face_idx] = if open { 279 } else { 278 };
            expected[opp_idx] = 281;
            let entry = registry.entry(id).unwrap();
            assert_eq!(entry.material, expected, "barrel {facing:?} open={open}");
            assert_eq!(entry.model, MeshModel::Default);
        }
    }

    for level in 0..=8u8 {
        let id = BlockState::composter(level).unwrap().id();
        let top = match level {
            0 => 283,
            1..=7 => 284,
            8 => 285,
            _ => unreachable!(),
        };
        let entry = registry.entry(id).unwrap();
        assert_eq!(entry.material, [282, 282, 283, top, 282, 282]);
        assert_eq!(entry.model, MeshModel::SubBoxes);
        assert!(!registry.sub_boxes(id).is_empty());
    }

    for color in DyeColor::NON_WHITE {
        let idx = color as u16 - 1;
        let wool_id = color.wool_block().default_state_id();
        let wool = registry.entry(wool_id).unwrap();
        assert_eq!(wool.material, [287 + idx; 6], "wool {color:?}");
        assert_eq!(wool.model, MeshModel::Default);

        for part in BedPart::ALL {
            for facing in HorizontalFacing::ALL {
                let bed_id = BlockState::bed_of(color, part, facing).id();
                let base = 302 + idx * 8 + if matches!(part, BedPart::Head) { 4 } else { 0 };
                let bed = registry.entry(bed_id).unwrap();
                assert_eq!(
                    bed.material,
                    [20, 20, 20, base + facing as u16, 20, 20],
                    "bed {color:?} {part:?} {facing:?}"
                );
                assert_eq!(bed.model, MeshModel::Bed);
            }
        }
    }

    let lit_campfire = BlockState::campfire(HorizontalFacing::North, true, false, false).id();
    let unlit_campfire = BlockState::campfire(HorizontalFacing::North, false, false, false).id();
    let wl_campfire = BlockState::campfire(HorizontalFacing::North, false, false, true).id();
    assert_eq!(
        registry.entry(lit_campfire).unwrap().material,
        [268, 268, 268, 269, 268, 268]
    );
    assert_eq!(registry.entry(lit_campfire).unwrap().emission, 15);
    assert_eq!(registry.entry(unlit_campfire).unwrap().material, [268; 6]);
    assert_eq!(registry.entry(unlit_campfire).unwrap().emission, 0);
    assert_eq!(
        registry.entry(lit_campfire).unwrap().model,
        MeshModel::SubBoxes
    );

    let wl_lantern = BlockState::lantern(true, true).id();
    let wl_sign = BlockState::oak_sign(0, true).unwrap().id();
    let wl_wall_sign = BlockState::oak_wall_sign(HorizontalFacing::East, true).id();
    assert_eq!(registry.entry(wl_lantern).unwrap().material, [267; 6]);
    assert_eq!(registry.entry(wl_lantern).unwrap().emission, 15);
    assert_eq!(registry.entry(wl_sign).unwrap().material, [286; 6]);
    assert_eq!(registry.entry(wl_wall_sign).unwrap().material, [286; 6]);

    let mut scratch = MeshScratch::try_new().unwrap();
    let mut output = [MeshQuad::default(); 256];
    let cell = |x: usize, y: usize, z: usize| 13 * 4096 + y * 256 + z * 16 + x;
    for (label, id, expected_mat) in [
        ("lantern", wl_lantern, 267u16),
        ("campfire", wl_campfire, 268),
        ("oak_sign", wl_sign, 286),
        ("oak_wall_sign", wl_wall_sign, 286),
    ] {
        assert!(registry.is_waterlogged(id), "{label} must be waterlogged");
        assert_eq!(registry.entry(id).unwrap().model, MeshModel::SubBoxes);
        let mut blocks = Box::new([0_u16; 110592]);
        blocks[cell(8, 8, 8)] = id;
        let view = MeshView {
            blocks: &blocks,
            heights_present: &[false; 9],
            heights: &[[0; 256]; 9],
            section_origin_y: 0,
            registry: &registry,
        };
        let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        let block_quads: Vec<_> = output[..n]
            .iter()
            .filter(|q| q.material() == expected_mat)
            .collect();
        let water_quads: Vec<_> = output[..n].iter().filter(|q| q.material() == 28).collect();
        assert!(!block_quads.is_empty(), "{label} sub-box quads");
        assert_eq!(water_quads.len(), 6, "{label} water overlay faces");
    }
}

#[test]
fn mesh_registry_covers_luminous_blocks_models_facing_emission_and_waterlogging() {
    use domain::blocks::{
        AIR, BlockState, CRYING_OBSIDIAN, HorizontalFacing, MAGMA_BLOCK, REDSTONE_LAMP,
        REDSTONE_TORCH, SEA_LANTERN, SHROOMLIGHT, SOUL_TORCH, STONE, TorchMount,
    };
    use engine::native::contracts::MeshModel;

    let registry = mesh_registry().unwrap();
    let words_per_row = usize::from(BLOCK_ID_MAX).div_ceil(64);
    let vis = registry.visibility();
    let bit = |id: u16, adj: u16| -> bool {
        let row = usize::from(id) * words_per_row;
        let col = usize::from(adj);
        vis[row + (col >> 6)] & (1_u64 << (col & 63)) != 0
    };

    for (mount, expected_model) in [
        (TorchMount::Standing, MeshModel::StandingTorch),
        (TorchMount::WallPosX, MeshModel::WallTorchPosX),
        (TorchMount::WallNegX, MeshModel::WallTorchNegX),
        (TorchMount::WallPosZ, MeshModel::WallTorchPosZ),
        (TorchMount::WallNegZ, MeshModel::WallTorchNegZ),
    ] {
        for (lit, expected_mat, expected_emission) in [(true, [459; 6], 7u8), (false, [460; 6], 0)]
        {
            let id = BlockState::redstone_torch(mount, lit).id();
            let entry = registry.entry(id).unwrap();
            assert_eq!(
                entry.material, expected_mat,
                "redstone torch {mount:?} {lit}"
            );
            assert_eq!(entry.emission, expected_emission);
            assert_eq!(entry.model, expected_model);
            assert!(!entry.opaque);
            assert!(bit(id, AIR));
            assert!(!bit(id, STONE));
        }

        let soul_id = BlockState::soul_torch(mount).id();
        let soul = registry.entry(soul_id).unwrap();
        assert_eq!(soul.material, [463; 6], "soul torch {mount:?}");
        assert_eq!(soul.emission, 10);
        assert_eq!(soul.model, expected_model);
        assert!(!soul.opaque);
        assert!(bit(soul_id, AIR));
        assert!(!bit(soul_id, STONE));
    }
    assert_eq!(block_collision_box(REDSTONE_TORCH).unwrap(), None);
    assert_eq!(block_collision_box(SOUL_TORCH).unwrap(), None);

    for (facing, face_idx) in [
        (HorizontalFacing::West, 0usize),
        (HorizontalFacing::East, 1),
        (HorizontalFacing::North, 4),
        (HorizontalFacing::South, 5),
    ] {
        let id = BlockState::jack_o_lantern(facing).id();
        let mut expected = [219, 219, 218, 218, 219, 219];
        expected[face_idx] = 462;
        let entry = registry.entry(id).unwrap();
        assert_eq!(entry.material, expected, "jack o lantern {facing:?}");
        assert_eq!(entry.emission, 15);
        assert!(entry.opaque);
        assert_eq!(entry.model, MeshModel::Default);
    }

    for (id, expected_mat, expected_emission) in [
        (SEA_LANTERN, [461; 6], 15u8),
        (REDSTONE_LAMP, [466; 6], 0),
        (BlockState::redstone_lamp(true).id(), [467; 6], 15),
        (SHROOMLIGHT, [468; 6], 15),
        (MAGMA_BLOCK, [469; 6], 3),
        (CRYING_OBSIDIAN, [470; 6], 10),
    ] {
        let entry = registry.entry(id).unwrap();
        assert_eq!(entry.material, expected_mat, "luminous block {id}");
        assert_eq!(entry.emission, expected_emission, "emission {id}");
        assert!(entry.opaque, "opaque {id}");
        assert_eq!(entry.model, MeshModel::Default, "model {id}");
        assert_eq!(block_collision_box(id).unwrap(), Some(CollisionBox::UNIT));
    }

    let lit_soul_campfire =
        BlockState::soul_campfire(HorizontalFacing::North, true, false, false).id();
    let unlit_soul_campfire =
        BlockState::soul_campfire(HorizontalFacing::North, false, false, false).id();
    let wl_soul_campfire =
        BlockState::soul_campfire(HorizontalFacing::North, false, false, true).id();
    assert_eq!(
        registry.entry(lit_soul_campfire).unwrap().material,
        [268, 268, 268, 465, 268, 268]
    );
    assert_eq!(registry.entry(lit_soul_campfire).unwrap().emission, 10);
    assert_eq!(
        registry.entry(unlit_soul_campfire).unwrap().material,
        [268; 6]
    );
    assert_eq!(registry.entry(unlit_soul_campfire).unwrap().emission, 0);
    assert_eq!(
        registry.entry(lit_soul_campfire).unwrap().model,
        MeshModel::SubBoxes
    );

    let wl_soul_lantern = BlockState::soul_lantern(true, true).id();
    assert_eq!(registry.entry(wl_soul_lantern).unwrap().material, [464; 6]);
    assert_eq!(registry.entry(wl_soul_lantern).unwrap().emission, 10);

    let mut scratch = MeshScratch::try_new().unwrap();
    let mut output = [MeshQuad::default(); 256];
    let cell = |x: usize, y: usize, z: usize| 13 * 4096 + y * 256 + z * 16 + x;
    for (label, id, expected_mat) in [
        ("soul_lantern", wl_soul_lantern, 464u16),
        ("soul_campfire", wl_soul_campfire, 268),
    ] {
        assert!(registry.is_waterlogged(id), "{label} must be waterlogged");
        assert_eq!(registry.entry(id).unwrap().model, MeshModel::SubBoxes);
        let mut blocks = Box::new([0_u16; 110592]);
        blocks[cell(8, 8, 8)] = id;
        let view = MeshView {
            blocks: &blocks,
            heights_present: &[false; 9],
            heights: &[[0; 256]; 9],
            section_origin_y: 0,
            registry: &registry,
        };
        let n = NativeMesh.mesh(&view, &mut scratch, &mut output).unwrap();
        let block_quads: Vec<_> = output[..n]
            .iter()
            .filter(|q| q.material() == expected_mat)
            .collect();
        let water_quads: Vec<_> = output[..n].iter().filter(|q| q.material() == 28).collect();
        assert!(!block_quads.is_empty(), "{label} sub-box quads");
        assert_eq!(water_quads.len(), 6, "{label} water overlay faces");
    }
}
