use std::collections::HashSet;

use super::*;

const ALL_KEYS: [PropertyKey; 30] = [
    PropertyKey::Axis,
    PropertyKey::Facing,
    PropertyKey::Lit,
    PropertyKey::ChestType,
    PropertyKey::Distance,
    PropertyKey::Persistent,
    PropertyKey::Half,
    PropertyKey::Hinge,
    PropertyKey::Open,
    PropertyKey::Level,
    PropertyKey::Moisture,
    PropertyKey::Age,
    PropertyKey::Mount,
    PropertyKey::Part,
    PropertyKey::Layers,
    PropertyKey::VerticalHalf,
    PropertyKey::StairShape,
    PropertyKey::SlabType,
    PropertyKey::North,
    PropertyKey::East,
    PropertyKey::South,
    PropertyKey::West,
    PropertyKey::InWall,
    PropertyKey::Up,
    PropertyKey::Waterlogged,
    PropertyKey::Hanging,
    PropertyKey::SignalFire,
    PropertyKey::Rotation,
    PropertyKey::VerticalDirection,
    PropertyKey::Thickness,
];

#[test]
fn pinned_legacy_ids_zero_through_104_preserve_exact_semantics() {
    let single_pins = [
        (AIR, BlockId::Air),
        (BARRIER, BlockId::Barrier),
        (STONE, BlockId::Stone),
        (DIRT, BlockId::Dirt),
        (GRASS, BlockId::Grass),
        (BEDROCK, BlockId::Bedrock),
        (STONE_BRICK, BlockId::StoneBrick),
        (COAL_ORE, BlockId::CoalOre),
        (IRON_ORE, BlockId::IronOre),
        (IRON_BLOCK, BlockId::IronBlock),
        (LIGHT_BLOCK, BlockId::LightBlock),
        (COBBLESTONE, BlockId::Cobblestone),
        (SMOOTH_STONE, BlockId::SmoothStone),
        (SAND, BlockId::Sand),
        (GRAVEL, BlockId::Gravel),
        (OAK_PLANKS, BlockId::OakPlanks),
        (GLASS, BlockId::Glass),
        (BRICK, BlockId::Brick),
        (WHITE_WOOL, BlockId::WhiteWool),
        (ROOF_TILE, BlockId::RoofTile),
        (CLAY, BlockId::Clay),
        (SNOW_BLOCK, BlockId::SnowBlock),
        (MOSSY_COBBLESTONE, BlockId::MossyCobblestone),
        (WORKBENCH, BlockId::Workbench),
        (SHORT_GRASS, BlockId::ShortGrass),
        (SAPLING, BlockId::Sapling),
        (LAVA_SOURCE, BlockId::Lava),
        (DEEPSLATE, BlockId::Deepslate),
        (COBBLED_DEEPSLATE, BlockId::CobbledDeepslate),
        (COPPER_ORE, BlockId::CopperOre),
        (GOLD_ORE, BlockId::GoldOre),
        (REDSTONE_ORE, BlockId::RedstoneOre),
        (LAPIS_ORE, BlockId::LapisOre),
        (DIAMOND_ORE, BlockId::DiamondOre),
        (DEEPSLATE_COAL_ORE, BlockId::DeepslateCoalOre),
        (DEEPSLATE_IRON_ORE, BlockId::DeepslateIronOre),
        (DEEPSLATE_COPPER_ORE, BlockId::DeepslateCopperOre),
        (DEEPSLATE_GOLD_ORE, BlockId::DeepslateGoldOre),
        (DEEPSLATE_REDSTONE_ORE, BlockId::DeepslateRedstoneOre),
        (DEEPSLATE_LAPIS_ORE, BlockId::DeepslateLapisOre),
        (DEEPSLATE_DIAMOND_ORE, BlockId::DeepslateDiamondOre),
    ];
    for (id, block) in single_pins {
        assert_eq!(state_of(id), Some(BlockState::default_of(block)));
        assert_eq!(block.default_state_id(), id);
    }

    assert_eq!(
        state_of(FURNACE),
        Some(BlockState::furnace(HorizontalFacing::North, false))
    );
    assert_eq!(
        state_of(CHEST),
        Some(BlockState::chest(
            HorizontalFacing::North,
            ChestType::Single
        ))
    );
    assert_eq!(state_of(OAK_LOG), Some(BlockState::oak_log(Axis::Y)));
    assert_eq!(state_of(LEAVES), BlockState::leaves(1, false));

    for level in 0..=7u8 {
        assert_eq!(
            state_of(WATER_SOURCE + u16::from(level)),
            BlockState::water(level)
        );
    }
    assert_eq!(state_of(FARMLAND_DRY), BlockState::farmland(0));
    assert_eq!(state_of(FARMLAND_WET), BlockState::farmland(1));
    for age in 0..=7u8 {
        assert_eq!(
            state_of(WHEAT_FIRST + u16::from(age)),
            BlockState::wheat(age)
        );
        assert_eq!(
            state_of(POTATO_FIRST + u16::from(age)),
            BlockState::potato(age)
        );
        assert_eq!(
            state_of(CARROT_FIRST + u16::from(age)),
            BlockState::carrot(age)
        );
    }
    for (offset, facing, open) in [
        (0, HorizontalFacing::South, false),
        (1, HorizontalFacing::South, true),
        (2, HorizontalFacing::West, false),
        (3, HorizontalFacing::West, true),
        (4, HorizontalFacing::North, false),
        (5, HorizontalFacing::North, true),
        (6, HorizontalFacing::East, false),
        (7, HorizontalFacing::East, true),
    ] {
        assert_eq!(
            state_of(DOOR_LOWER_SOUTH_CLOSED + offset),
            Some(BlockState::door(
                facing,
                DoorHalf::Lower,
                DoorHinge::Left,
                open
            ))
        );
    }
    assert_eq!(
        state_of(DOOR_UPPER),
        Some(BlockState::door(
            HorizontalFacing::South,
            DoorHalf::Upper,
            DoorHinge::Left,
            false
        ))
    );
    for (id, mount) in [
        (TORCH_STANDING, TorchMount::Standing),
        (TORCH_WALL_POS_X, TorchMount::WallPosX),
        (TORCH_WALL_NEG_X, TorchMount::WallNegX),
        (TORCH_WALL_POS_Z, TorchMount::WallPosZ),
        (TORCH_WALL_NEG_Z, TorchMount::WallNegZ),
    ] {
        assert_eq!(state_of(id), Some(BlockState::torch(mount)));
    }
    for (idx, facing) in HorizontalFacing::ALL.into_iter().enumerate() {
        assert_eq!(
            state_of(BED_FOOT_SOUTH + idx as u16),
            Some(BlockState::bed(BedPart::Foot, facing))
        );
        assert_eq!(
            state_of(BED_HEAD_SOUTH + idx as u16),
            Some(BlockState::bed(BedPart::Head, facing))
        );
    }
    for layers in 1..=4u8 {
        assert_eq!(
            state_of(SNOW_LAYER_1 + u16::from(layers - 1)),
            BlockState::snow_layer(layers)
        );
    }
    assert_eq!(state_of(BLOCK_ID_MAX), None);
    assert_eq!(block_id(BLOCK_ID_MAX), None);
}

#[test]
fn extended_state_table_is_bijective_and_in_deterministic_order() {
    assert_eq!(WATERLOGGED_FIRST, 619);
    assert_eq!(WATERLOGGED_END, 1015);
    assert_eq!(LAVA_FALLING, 1015);
    assert_eq!(RED_SAND, 1283);
    assert_eq!(POINTED_DRIPSTONE, 1287);
    assert_eq!(POINTED_DRIPSTONE_WATERLOGGED_FIRST, 1297);
    assert_eq!(POINTED_DRIPSTONE_WATERLOGGED_END, 1307);
    assert_eq!(FIRE_AGE_EXTRA_BASE, 1307);
    assert_eq!(SOUL_FIRE, 1322);
    assert_eq!(NETHERRACK, 1323);
    assert_eq!(TNT, 1324);
    assert_eq!(REDSTONE_TORCH, 1325);
    assert_eq!(SEA_LANTERN, 1335);
    assert_eq!(JACK_O_LANTERN, 1336);
    assert_eq!(SOUL_TORCH, 1340);
    assert_eq!(SOUL_LANTERN, 1345);
    assert_eq!(SOUL_CAMPFIRE, 1349);
    assert_eq!(REDSTONE_LAMP, 1381);
    assert_eq!(SHROOMLIGHT, 1383);
    assert_eq!(MAGMA_BLOCK, 1384);
    assert_eq!(CRYING_OBSIDIAN, 1385);
    assert_eq!(BLOCK_ID_MAX, 1386);
    assert_eq!(all_states().len(), 1386);
    assert_eq!(state_of(105), Some(BlockState::oak_log(Axis::X)));
    assert_eq!(state_of(106), Some(BlockState::oak_log(Axis::Z)));
    assert_eq!(
        state_of(107),
        Some(BlockState::furnace(HorizontalFacing::South, false))
    );
    assert_eq!(
        state_of(113),
        Some(BlockState::furnace(HorizontalFacing::East, true))
    );
    assert_eq!(
        state_of(114),
        Some(BlockState::chest(
            HorizontalFacing::South,
            ChestType::Single
        ))
    );
    assert_eq!(
        state_of(124),
        Some(BlockState::chest(HorizontalFacing::East, ChestType::Right))
    );
    assert_eq!(state_of(125), BlockState::leaves(1, true));
    assert_eq!(state_of(137), BlockState::leaves(7, true));
    assert_eq!(
        state_of(138),
        Some(BlockState::door(
            HorizontalFacing::South,
            DoorHalf::Lower,
            DoorHinge::Right,
            false
        ))
    );
    assert_eq!(
        state_of(160),
        Some(BlockState::door(
            HorizontalFacing::East,
            DoorHalf::Upper,
            DoorHinge::Right,
            true
        ))
    );

    for (base, species) in [
        (BIRCH_LOG, WoodSpecies::Birch),
        (SPRUCE_LOG, WoodSpecies::Spruce),
        (JUNGLE_LOG, WoodSpecies::Jungle),
        (ACACIA_LOG, WoodSpecies::Acacia),
    ] {
        assert_eq!(state_of(base), Some(BlockState::wood_log(species, Axis::Y)));
        assert_eq!(
            state_of(base + 1),
            Some(BlockState::wood_log(species, Axis::X))
        );
        assert_eq!(
            state_of(base + 2),
            Some(BlockState::wood_log(species, Axis::Z))
        );
        assert_eq!(species.log_block().default_state_id(), base);
    }

    for (id, block) in [
        (BIRCH_PLANKS, BlockId::BirchPlanks),
        (SPRUCE_PLANKS, BlockId::SprucePlanks),
        (JUNGLE_PLANKS, BlockId::JunglePlanks),
        (ACACIA_PLANKS, BlockId::AcaciaPlanks),
        (BIRCH_SAPLING, BlockId::BirchSapling),
        (SPRUCE_SAPLING, BlockId::SpruceSapling),
        (JUNGLE_SAPLING, BlockId::JungleSapling),
        (ACACIA_SAPLING, BlockId::AcaciaSapling),
        (DANDELION, BlockId::Dandelion),
        (POPPY, BlockId::Poppy),
        (BLUE_ORCHID, BlockId::BlueOrchid),
        (ALLIUM, BlockId::Allium),
        (AZURE_BLUET, BlockId::AzureBluet),
        (OXEYE_DAISY, BlockId::OxeyeDaisy),
        (CORNFLOWER, BlockId::Cornflower),
        (LILY_OF_THE_VALLEY, BlockId::LilyOfTheValley),
        (FERN, BlockId::Fern),
        (BROWN_MUSHROOM, BlockId::BrownMushroom),
        (RED_MUSHROOM, BlockId::RedMushroom),
        (PUMPKIN, BlockId::Pumpkin),
        (MELON, BlockId::Melon),
    ] {
        assert_eq!(state_of(id), Some(BlockState::default_of(block)));
        assert_eq!(block.default_state_id(), id);
    }

    for (base, species) in [
        (BIRCH_LEAVES, WoodSpecies::Birch),
        (SPRUCE_LEAVES, WoodSpecies::Spruce),
        (JUNGLE_LEAVES, WoodSpecies::Jungle),
        (ACACIA_LEAVES, WoodSpecies::Acacia),
    ] {
        assert_eq!(species.leaves_block().default_state_id(), base);
        for distance in 1..=7u8 {
            for persistent in [false, true] {
                let offset = u16::from(distance - 1) * 2 + u16::from(persistent);
                assert_eq!(
                    state_of(base + offset),
                    BlockState::wood_leaves(species, distance, persistent)
                );
            }
        }
    }

    assert_eq!(
        state_of(TALL_GRASS_LOWER),
        Some(BlockState::tall_grass(PlantHalf::Lower))
    );
    assert_eq!(
        state_of(TALL_GRASS_UPPER),
        Some(BlockState::tall_grass(PlantHalf::Upper))
    );
    assert_eq!(
        state_of(LARGE_FERN_LOWER),
        Some(BlockState::large_fern(PlantHalf::Lower))
    );
    assert_eq!(
        state_of(LARGE_FERN_UPPER),
        Some(BlockState::large_fern(PlantHalf::Upper))
    );
    for age in 0..=15u8 {
        assert_eq!(
            state_of(SUGAR_CANE + u16::from(age)),
            BlockState::sugar_cane(age)
        );
        assert_eq!(state_of(CACTUS + u16::from(age)), BlockState::cactus(age));
    }

    assert_eq!(state_of(LAVA_SOURCE), BlockState::lava(0));
    assert_eq!(BlockId::Lava.default_state_id(), LAVA_SOURCE);
    for level in 1..=7u8 {
        let id = LAVA_FALLING + u16::from(level - 1);
        let state = BlockState::lava(level).expect("valid lava level");
        assert_eq!(state_of(id), Some(state));
        assert_eq!(state.id(), id);
        assert_eq!(state.lava_level(), Some(level));
        assert_eq!(state.fluid_level(), Some(level));
        assert_eq!(state.water_level(), None);
    }
    assert_eq!(LAVA_FALLING + 6, LAVA_LEVEL_7);
    assert_eq!(
        state_of(OBSIDIAN),
        Some(BlockState::default_of(BlockId::Obsidian))
    );
    assert_eq!(state_of(BASALT), Some(BlockState::basalt(Axis::Y)));
    assert_eq!(state_of(BASALT + 1), Some(BlockState::basalt(Axis::X)));
    assert_eq!(state_of(BASALT + 2), Some(BlockState::basalt(Axis::Z)));
    assert_eq!(BlockId::Basalt.default_state_id(), BASALT);
    assert_eq!(
        state_of(SOUL_SOIL),
        Some(BlockState::default_of(BlockId::SoulSoil))
    );
    assert_eq!(
        state_of(BLUE_ICE),
        Some(BlockState::default_of(BlockId::BlueIce))
    );
    assert_eq!(state_of(FIRE), Some(BlockState::default_of(BlockId::Fire)));
    assert_eq!(state_of(FIRE), BlockState::fire(0));
    assert_eq!(BlockId::Fire.default_state_id(), FIRE);
    assert_eq!(BlockId::Fire.state_count(), 16);
    assert_eq!(BlockId::Fire.property_keys(), &[PropertyKey::Age]);
    for age in 1..=15u8 {
        let id = FIRE_AGE_EXTRA_BASE + u16::from(age - 1);
        let state = BlockState::fire(age).expect("valid fire age");
        assert_eq!(state_of(id), Some(state));
        assert_eq!(state.id(), id);
        assert_eq!(state.age(), Some(age));
    }
    assert_eq!(
        state_of(SOUL_FIRE),
        Some(BlockState::default_of(BlockId::SoulFire))
    );
    assert_eq!(BlockId::SoulFire.default_state_id(), SOUL_FIRE);
    assert_eq!(BlockId::SoulFire.state_count(), 1);
    assert!(BlockId::SoulFire.property_keys().is_empty());
    assert_eq!(
        state_of(NETHERRACK),
        Some(BlockState::default_of(BlockId::Netherrack))
    );
    assert_eq!(BlockId::Netherrack.default_state_id(), NETHERRACK);
    assert_eq!(BlockId::Netherrack.state_count(), 1);
    assert!(BlockId::Netherrack.property_keys().is_empty());
    assert_eq!(state_of(TNT), Some(BlockState::default_of(BlockId::Tnt)));
    assert_eq!(BlockId::Tnt.default_state_id(), TNT);
    assert_eq!(BlockId::Tnt.state_count(), 1);
    assert!(BlockId::Tnt.property_keys().is_empty());
    assert_eq!(
        state_of(RED_SAND),
        Some(BlockState::default_of(BlockId::RedSand))
    );
    assert_eq!(
        state_of(WHITE_CONCRETE_POWDER),
        Some(BlockState::default_of(BlockId::WhiteConcretePowder))
    );
    assert_eq!(
        state_of(WHITE_CONCRETE),
        Some(BlockState::default_of(BlockId::WhiteConcrete))
    );
    assert_eq!(
        state_of(DRAGON_EGG),
        Some(BlockState::default_of(BlockId::DragonEgg))
    );
    for (base, block) in [
        (ANVIL, BlockId::Anvil),
        (CHIPPED_ANVIL, BlockId::ChippedAnvil),
        (DAMAGED_ANVIL, BlockId::DamagedAnvil),
    ] {
        assert_eq!(block.default_state_id(), base);
        for (offset, facing) in [
            HorizontalFacing::North,
            HorizontalFacing::East,
            HorizontalFacing::South,
            HorizontalFacing::West,
        ]
        .into_iter()
        .enumerate()
        {
            let state = BlockState::anvil(block, facing).expect("valid anvil");
            assert_eq!(state_of(base + offset as u16), Some(state));
            assert_eq!(state.id(), base + offset as u16);
        }
    }
    assert_eq!(
        BlockId::PointedDripstone.default_state_id(),
        POINTED_DRIPSTONE
    );
    for (di, direction) in VerticalDirection::ALL.into_iter().enumerate() {
        for (ti, thickness) in DripstoneThickness::ALL.into_iter().enumerate() {
            let offset = (di * 5 + ti) as u16;
            let dry = BlockState::pointed_dripstone(direction, thickness, false);
            let wet = BlockState::pointed_dripstone(direction, thickness, true);
            assert_eq!(state_of(POINTED_DRIPSTONE + offset), Some(dry));
            assert_eq!(dry.id(), POINTED_DRIPSTONE + offset);
            assert_eq!(
                state_of(POINTED_DRIPSTONE_WATERLOGGED_FIRST + offset),
                Some(wet)
            );
            assert_eq!(wet.id(), POINTED_DRIPSTONE_WATERLOGGED_FIRST + offset);
        }
    }
    assert_eq!(
        BlockState::anvil(BlockId::Stone, HorizontalFacing::North),
        None
    );
    assert!(BlockId::Anvil.is_anvil());
    assert!(BlockId::ChippedAnvil.is_anvil());
    assert!(BlockId::DamagedAnvil.is_anvil());
    assert!(!BlockId::DragonEgg.is_anvil());
    assert_eq!(
        BlockId::Anvil.anvil_wear_next(),
        Some(BlockId::ChippedAnvil)
    );
    assert_eq!(
        BlockId::ChippedAnvil.anvil_wear_next(),
        Some(BlockId::DamagedAnvil)
    );
    assert_eq!(BlockId::DamagedAnvil.anvil_wear_next(), None);
    assert_eq!(
        BlockId::WhiteConcretePowder.concrete_solid_pair(),
        Some(BlockId::WhiteConcrete)
    );
    assert_eq!(BlockId::WhiteConcrete.concrete_solid_pair(), None);

    let mut seen = HashSet::new();
    for id in 0..BLOCK_ID_MAX {
        let state = BlockState::from_id(id).expect("registered id");
        assert_eq!(state.id(), id);
        assert!(seen.insert(state), "duplicate state at id {id}");
    }
}

#[test]
fn property_get_and_with_roundtrip_and_reject_invalid_values() {
    for &state in all_states() {
        let keys = state.block().property_keys();
        for key in ALL_KEYS {
            let value = state.get(key);
            assert_eq!(
                value.is_some(),
                keys.contains(&key),
                "property key presence mismatch for {state:?} key {key:?}"
            );
            if let Some(v) = value {
                assert_eq!(state.with(key, v), Some(state));
            }
        }
    }

    assert_eq!(BlockState::leaves(0, false), None);
    assert_eq!(BlockState::leaves(8, true), None);
    assert_eq!(BlockState::wood_leaves(WoodSpecies::Birch, 0, false), None);
    assert_eq!(BlockState::wood_leaves(WoodSpecies::Acacia, 8, true), None);
    assert_eq!(BlockState::leaves_of(BlockId::Stone, 1, false), None);
    assert_eq!(BlockState::log(BlockId::Stone, Axis::Y), None);
    assert_eq!(
        BlockState::double_plant(BlockId::ShortGrass, PlantHalf::Lower),
        None
    );
    assert_eq!(BlockState::sugar_cane(16), None);
    assert_eq!(BlockState::cactus(16), None);
    assert_eq!(BlockState::fire(16), None);
    assert_eq!(BlockState::water(8), None);
    assert_eq!(BlockState::lava(8), None);
    assert_eq!(BlockState::farmland(2), None);
    assert_eq!(BlockState::wheat(8), None);
    assert_eq!(BlockState::potato(8), None);
    assert_eq!(BlockState::carrot(8), None);
    assert_eq!(BlockState::snow_layer(0), None);
    assert_eq!(BlockState::snow_layer(5), None);

    let stone = BlockState::default_of(BlockId::Stone);
    assert_eq!(stone.with_axis(Axis::X), None);
    assert_eq!(stone.with_facing(HorizontalFacing::East), None);
    assert_eq!(
        stone.with(PropertyKey::Lit, PropertyValue::Bool(true)),
        None
    );

    let furnace = BlockState::default_of(BlockId::Furnace);
    assert_eq!(
        furnace.with(PropertyKey::Lit, PropertyValue::U8(1)),
        None,
        "wrong value type for property key must be rejected"
    );
    let lit_east = furnace
        .with_facing(HorizontalFacing::East)
        .and_then(|s| s.with_lit(true))
        .expect("valid furnace update");
    assert_eq!(lit_east.facing(), Some(HorizontalFacing::East));
    assert_eq!(lit_east.lit(), Some(true));
    assert_eq!(BlockState::from_id(lit_east.id()), Some(lit_east));

    let leaves = BlockState::default_of(BlockId::Leaves);
    assert_eq!(leaves.with_leaf_distance(0), None);
    assert_eq!(leaves.with_leaf_distance(8), None);
    let decayed = leaves
        .with_leaf_distance(7)
        .and_then(|s| s.with_persistent(true))
        .expect("valid leaves update");
    assert_eq!(decayed.leaf_distance(), Some(7));
    assert_eq!(decayed.persistent(), Some(true));

    let door = BlockState::default_of(BlockId::Door);
    assert_eq!(
        door.with(
            PropertyKey::Half,
            PropertyValue::PlantHalf(PlantHalf::Upper)
        ),
        None,
        "door must reject PlantHalf values"
    );
    let upper_right_open = door
        .with_facing(HorizontalFacing::North)
        .and_then(|s| s.with_door_half(DoorHalf::Upper))
        .and_then(|s| s.with_door_hinge(DoorHinge::Right))
        .and_then(|s| s.with_open(true))
        .expect("valid door update");
    assert_eq!(upper_right_open.facing(), Some(HorizontalFacing::North));
    assert_eq!(upper_right_open.door_half(), Some(DoorHalf::Upper));
    assert_eq!(upper_right_open.door_hinge(), Some(DoorHinge::Right));
    assert_eq!(upper_right_open.open(), Some(true));

    for species in WoodSpecies::ALL {
        let log = BlockState::log(species.log_block(), Axis::Y).expect("log constructor");
        let rotated = log.with_axis(Axis::Z).expect("log axis update");
        assert_eq!(rotated.block(), species.log_block());
        assert_eq!(rotated.axis(), Some(Axis::Z));

        let leaves =
            BlockState::leaves_of(species.leaves_block(), 2, false).expect("leaves constructor");
        let updated = leaves
            .with_leaf_distance(6)
            .and_then(|s| s.with_persistent(true))
            .expect("leaves update");
        assert_eq!(updated.block(), species.leaves_block());
        assert_eq!(updated.leaf_distance(), Some(6));
        assert_eq!(updated.persistent(), Some(true));
        assert_eq!(leaves.with_leaf_distance(0), None);
        assert_eq!(leaves.with_leaf_distance(8), None);
    }

    for block in [BlockId::TallGrass, BlockId::LargeFern] {
        let lower = BlockState::double_plant(block, PlantHalf::Lower).expect("double plant");
        assert_eq!(
            lower.with(PropertyKey::Half, PropertyValue::DoorHalf(DoorHalf::Upper)),
            None,
            "double plant must reject DoorHalf values"
        );
        let upper = lower.with_plant_half(PlantHalf::Upper).expect("plant half");
        assert_eq!(upper.block(), block);
        assert_eq!(upper.plant_half(), Some(PlantHalf::Upper));
        assert_eq!(
            upper.get(PropertyKey::Half),
            Some(PropertyValue::PlantHalf(PlantHalf::Upper))
        );
        assert_eq!(
            lower.with(
                PropertyKey::Half,
                PropertyValue::PlantHalf(PlantHalf::Upper)
            ),
            Some(upper)
        );
    }

    let wheat = BlockState::default_of(BlockId::Wheat);
    assert_eq!(wheat.with_age(7), BlockState::wheat(7));
    assert_eq!(wheat.with_age(8), None);

    let lava = BlockState::default_of(BlockId::Lava);
    assert_eq!(lava.lava_level(), Some(0));
    assert_eq!(lava.water_level(), None);
    assert_eq!(
        lava.with(PropertyKey::Level, PropertyValue::U8(6)),
        BlockState::lava(6)
    );
    assert_eq!(lava.with(PropertyKey::Level, PropertyValue::U8(8)), None);

    let basalt = BlockState::default_of(BlockId::Basalt);
    assert_eq!(basalt.axis(), Some(Axis::Y));
    assert_eq!(basalt.with_axis(Axis::X), Some(BlockState::basalt(Axis::X)));
    assert_eq!(
        basalt.with(PropertyKey::Axis, PropertyValue::Axis(Axis::Z)),
        Some(BlockState::basalt(Axis::Z))
    );

    for block in [BlockId::SugarCane, BlockId::Cactus, BlockId::Fire] {
        let base = BlockState::default_of(block);
        let max_age = base.with_age(15).expect("age 15 valid");
        assert_eq!(max_age.block(), block);
        assert_eq!(max_age.age(), Some(15));
        assert_eq!(max_age.get(PropertyKey::Age), Some(PropertyValue::U8(15)));
        assert_eq!(
            base.with(PropertyKey::Age, PropertyValue::U8(15)),
            Some(max_age)
        );
        assert_eq!(base.with_age(16), None);
    }
}

#[test]
fn block_names_and_property_enum_invariants() {
    let mut names = HashSet::new();
    for block in BlockId::ALL {
        let name = block.name();
        assert!(names.insert(name), "duplicate BlockId name {name}");
        assert_eq!(BlockId::from_name(name), Some(block));
    }
    assert_eq!(BlockId::from_name("unknown_block"), None);

    for axis in Axis::ALL {
        assert_eq!(Axis::from_name(axis.name()), Some(axis));
    }
    assert_eq!(Axis::from_name("w"), None);

    for facing in HorizontalFacing::ALL {
        assert_eq!(HorizontalFacing::from_u8(facing as u8), Some(facing));
        assert_eq!(HorizontalFacing::from_name(facing.name()), Some(facing));
        assert_eq!(facing.opposite().opposite(), facing);
        assert_eq!(facing.clockwise().counter_clockwise(), facing);
        assert_eq!(facing.counter_clockwise().clockwise(), facing);
        assert_eq!(facing.clockwise().clockwise(), facing.opposite());
        let (dx, dz) = facing.offset();
        let (ox, oz) = facing.opposite().offset();
        assert_eq!((dx + ox, dz + oz), (0, 0));
        assert_eq!(dx.abs() + dz.abs(), 1);
    }
    assert_eq!(HorizontalFacing::from_u8(4), None);
    assert_eq!(HorizontalFacing::North.clockwise(), HorizontalFacing::East);
    assert_eq!(
        HorizontalFacing::North.counter_clockwise(),
        HorizontalFacing::West
    );
    assert_eq!(HorizontalFacing::South.offset(), (0, 1));
    assert_eq!(HorizontalFacing::West.offset(), (-1, 0));
    assert_eq!(HorizontalFacing::North.offset(), (0, -1));
    assert_eq!(HorizontalFacing::East.offset(), (1, 0));

    for chest_type in ChestType::ALL {
        assert_eq!(ChestType::from_name(chest_type.name()), Some(chest_type));
        assert_eq!(chest_type.opposite().opposite(), chest_type);
    }
    assert_eq!(ChestType::Single.opposite(), ChestType::Single);
    assert_eq!(ChestType::Left.opposite(), ChestType::Right);

    for half in DoorHalf::ALL {
        assert_eq!(DoorHalf::from_name(half.name()), Some(half));
        assert_eq!(half.opposite().opposite(), half);
    }
    for half in PlantHalf::ALL {
        assert_eq!(PlantHalf::from_name(half.name()), Some(half));
        assert_eq!(half.opposite().opposite(), half);
    }
    assert_eq!(PlantHalf::from_name("middle"), None);
    for hinge in DoorHinge::ALL {
        assert_eq!(DoorHinge::from_name(hinge.name()), Some(hinge));
        assert_eq!(hinge.opposite().opposite(), hinge);
    }
    for mount in TorchMount::ALL {
        assert_eq!(TorchMount::from_name(mount.name()), Some(mount));
    }
    for part in BedPart::ALL {
        assert_eq!(BedPart::from_name(part.name()), Some(part));
        assert_eq!(part.opposite().opposite(), part);
    }
    for dir in VerticalDirection::ALL {
        assert_eq!(VerticalDirection::from_name(dir.name()), Some(dir));
        assert_eq!(dir.opposite().opposite(), dir);
    }
    assert_eq!(VerticalDirection::from_name("side"), None);
    for thickness in DripstoneThickness::ALL {
        assert_eq!(
            DripstoneThickness::from_name(thickness.name()),
            Some(thickness)
        );
    }
    assert_eq!(DripstoneThickness::from_name("wide"), None);
    let key_names: HashSet<_> = ALL_KEYS.into_iter().map(PropertyKey::name).collect();
    assert_eq!(key_names.len(), ALL_KEYS.len());
}

#[test]
fn wood_species_and_flora_predicates_partition_blocks_and_items() {
    use crate::items;

    let expected_species = [
        (
            WoodSpecies::Oak,
            "oak",
            BlockId::OakLog,
            BlockId::OakPlanks,
            BlockId::Leaves,
            BlockId::Sapling,
            items::ITEM_OAK_LOG,
            items::ITEM_OAK_PLANKS,
            items::ITEM_LEAVES,
            items::ITEM_SAPLING,
        ),
        (
            WoodSpecies::Birch,
            "birch",
            BlockId::BirchLog,
            BlockId::BirchPlanks,
            BlockId::BirchLeaves,
            BlockId::BirchSapling,
            items::ITEM_BIRCH_LOG,
            items::ITEM_BIRCH_PLANKS,
            items::ITEM_BIRCH_LEAVES,
            items::ITEM_BIRCH_SAPLING,
        ),
        (
            WoodSpecies::Spruce,
            "spruce",
            BlockId::SpruceLog,
            BlockId::SprucePlanks,
            BlockId::SpruceLeaves,
            BlockId::SpruceSapling,
            items::ITEM_SPRUCE_LOG,
            items::ITEM_SPRUCE_PLANKS,
            items::ITEM_SPRUCE_LEAVES,
            items::ITEM_SPRUCE_SAPLING,
        ),
        (
            WoodSpecies::Jungle,
            "jungle",
            BlockId::JungleLog,
            BlockId::JunglePlanks,
            BlockId::JungleLeaves,
            BlockId::JungleSapling,
            items::ITEM_JUNGLE_LOG,
            items::ITEM_JUNGLE_PLANKS,
            items::ITEM_JUNGLE_LEAVES,
            items::ITEM_JUNGLE_SAPLING,
        ),
        (
            WoodSpecies::Acacia,
            "acacia",
            BlockId::AcaciaLog,
            BlockId::AcaciaPlanks,
            BlockId::AcaciaLeaves,
            BlockId::AcaciaSapling,
            items::ITEM_ACACIA_LOG,
            items::ITEM_ACACIA_PLANKS,
            items::ITEM_ACACIA_LEAVES,
            items::ITEM_ACACIA_SAPLING,
        ),
    ];

    for (
        idx,
        (species, name, log_b, planks_b, leaves_b, sapling_b, log_i, planks_i, leaves_i, sapling_i),
    ) in expected_species.into_iter().enumerate()
    {
        assert_eq!(WoodSpecies::ALL[idx], species);
        assert_eq!(species.name(), name);
        assert_eq!(species.log_block(), log_b);
        assert_eq!(species.planks_block(), planks_b);
        assert_eq!(species.leaves_block(), leaves_b);
        assert_eq!(species.sapling_block(), sapling_b);
        assert_eq!(species.log_item(), log_i);
        assert_eq!(species.planks_item(), planks_i);
        assert_eq!(species.leaves_item(), leaves_i);
        assert_eq!(species.sapling_item(), sapling_i);
        assert_eq!(WoodSpecies::from_log_block(log_b), Some(species));
        assert_eq!(WoodSpecies::from_planks_block(planks_b), Some(species));
        assert_eq!(WoodSpecies::from_leaves_block(leaves_b), Some(species));
        assert_eq!(WoodSpecies::from_sapling_block(sapling_b), Some(species));
        assert_eq!(log_b.wood_species(), Some(species));
        assert_eq!(planks_b.wood_species(), Some(species));
        assert_eq!(leaves_b.wood_species(), Some(species));
        assert_eq!(sapling_b.wood_species(), Some(species));
    }

    assert_eq!(BlockId::ALL.iter().filter(|b| b.is_log()).count(), 5);
    assert_eq!(BlockId::ALL.iter().filter(|b| b.is_planks()).count(), 5);
    assert_eq!(BlockId::ALL.iter().filter(|b| b.is_leaves()).count(), 5);
    assert_eq!(BlockId::ALL.iter().filter(|b| b.is_sapling()).count(), 5);
    assert_eq!(
        BlockId::ALL
            .iter()
            .filter(|b| b.wood_species().is_some())
            .count(),
        20
    );
    assert_eq!(BlockId::ALL.iter().filter(|b| b.is_flower()).count(), 8);
    assert_eq!(
        BlockId::ALL.iter().filter(|b| b.is_double_plant()).count(),
        2
    );
    assert_eq!(BlockId::ALL.iter().filter(|b| b.is_mushroom()).count(), 2);
    assert_eq!(BlockId::ALL.iter().filter(|b| b.is_stairs()).count(), 2);
    assert_eq!(BlockId::ALL.iter().filter(|b| b.is_slab()).count(), 2);
    assert_eq!(
        BlockId::ALL.iter().filter(|b| b.is_arch_block()).count(),
        12
    );
    assert_eq!(
        BlockId::ALL.iter().filter(|b| b.is_pane_or_bars()).count(),
        2
    );
    assert_eq!(BlockId::Stone.wood_species(), None);
}

#[test]
fn architectural_state_ids_and_property_roundtrip() {
    assert_eq!(
        state_of(OAK_STAIRS),
        BlockState::stairs(
            BlockId::OakStairs,
            HorizontalFacing::North,
            VerticalHalf::Bottom,
            StairShape::Straight
        )
    );
    assert_eq!(
        state_of(COBBLESTONE_STAIRS),
        BlockState::stairs(
            BlockId::CobblestoneStairs,
            HorizontalFacing::North,
            VerticalHalf::Bottom,
            StairShape::Straight
        )
    );
    assert_eq!(
        state_of(OAK_SLAB),
        BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
    );
    assert_eq!(
        state_of(OAK_SLAB + 1),
        BlockState::slab(BlockId::OakSlab, SlabType::Top)
    );
    assert_eq!(
        state_of(OAK_SLAB + 2),
        BlockState::slab(BlockId::OakSlab, SlabType::Double)
    );
    assert_eq!(
        state_of(COBBLESTONE_SLAB),
        BlockState::slab(BlockId::CobblestoneSlab, SlabType::Bottom)
    );
    assert_eq!(state_of(OAK_FENCE), Some(BlockState::fence(Connect4::NONE)));
    assert_eq!(
        state_of(OAK_FENCE_GATE),
        Some(BlockState::fence_gate(
            HorizontalFacing::North,
            false,
            false
        ))
    );
    assert_eq!(
        state_of(OAK_TRAPDOOR),
        Some(BlockState::trapdoor(
            HorizontalFacing::North,
            VerticalHalf::Bottom,
            false
        ))
    );
    assert_eq!(
        state_of(LADDER),
        Some(BlockState::ladder(HorizontalFacing::North))
    );
    assert_eq!(
        state_of(COBBLESTONE_WALL),
        Some(BlockState::wall(
            true,
            WallSide::None,
            WallSide::None,
            WallSide::None,
            WallSide::None
        ))
    );
    assert_eq!(
        state_of(GLASS_PANE),
        Some(BlockState::glass_pane(Connect4::NONE))
    );
    assert_eq!(
        state_of(IRON_BARS),
        Some(BlockState::iron_bars(Connect4::NONE))
    );
    assert_eq!(
        state_of(WHITE_CARPET),
        Some(BlockState::default_of(BlockId::WhiteCarpet))
    );
    assert_eq!(
        BlockState::stairs(
            BlockId::Stone,
            HorizontalFacing::North,
            VerticalHalf::Bottom,
            StairShape::Straight
        ),
        None
    );
    assert_eq!(BlockState::slab(BlockId::Stone, SlabType::Bottom), None);
    assert_eq!(Connect4::from_mask(16), None);
    assert_eq!(Connect4::from_dirs(true, false, true, false).mask(), 5);
    for half in VerticalHalf::ALL {
        assert_eq!(VerticalHalf::from_name(half.name()), Some(half));
        assert_eq!(half.opposite().opposite(), half);
    }
    for shape in StairShape::ALL {
        assert_eq!(StairShape::from_name(shape.name()), Some(shape));
    }
    for slab in SlabType::ALL {
        assert_eq!(SlabType::from_name(slab.name()), Some(slab));
    }
    for side in WallSide::ALL {
        assert_eq!(WallSide::from_name(side.name()), Some(side));
    }
}

#[test]
fn waterloggable_partition_and_appended_state_layout() {
    let expected = [
        BlockId::Chest,
        BlockId::Leaves,
        BlockId::BirchLeaves,
        BlockId::SpruceLeaves,
        BlockId::JungleLeaves,
        BlockId::AcaciaLeaves,
        BlockId::OakStairs,
        BlockId::CobblestoneStairs,
        BlockId::OakSlab,
        BlockId::CobblestoneSlab,
        BlockId::OakFence,
        BlockId::OakTrapdoor,
        BlockId::Ladder,
        BlockId::CobblestoneWall,
        BlockId::GlassPane,
        BlockId::IronBars,
        BlockId::Lantern,
        BlockId::SoulLantern,
        BlockId::Campfire,
        BlockId::SoulCampfire,
        BlockId::OakSign,
        BlockId::OakWallSign,
        BlockId::PointedDripstone,
    ];
    let actual: Vec<BlockId> = BlockId::ALL
        .into_iter()
        .filter(|block| block.is_waterloggable())
        .collect();
    assert_eq!(actual.len(), 23);
    assert_eq!(
        actual.iter().copied().collect::<HashSet<_>>(),
        expected.into_iter().collect::<HashSet<_>>()
    );
    for non_waterloggable in [
        BlockId::OakFenceGate,
        BlockId::WhiteCarpet,
        BlockId::Door,
        BlockId::Bed,
        BlockId::Torch,
        BlockId::Water,
        BlockId::Lava,
        BlockId::Obsidian,
        BlockId::Basalt,
        BlockId::SoulSoil,
        BlockId::BlueIce,
        BlockId::Fire,
        BlockId::SoulFire,
        BlockId::Netherrack,
        BlockId::Tnt,
        BlockId::RedstoneTorch,
        BlockId::SeaLantern,
        BlockId::JackOLantern,
        BlockId::SoulTorch,
        BlockId::RedstoneLamp,
        BlockId::Shroomlight,
        BlockId::MagmaBlock,
        BlockId::CryingObsidian,
        BlockId::RedSand,
        BlockId::WhiteConcretePowder,
        BlockId::WhiteConcrete,
        BlockId::Anvil,
        BlockId::ChippedAnvil,
        BlockId::DamagedAnvil,
        BlockId::DragonEgg,
        BlockId::Stone,
    ] {
        assert!(!non_waterloggable.is_waterloggable());
        let dry = non_waterloggable.default_state();
        assert_eq!(dry.waterlogged(), None);
        assert!(!dry.is_waterlogged());
        assert!(!dry.can_waterlog());
        assert_eq!(dry.with_waterlogged(true), None);
        assert_eq!(dry.with_waterlogged(false), None);
        assert_eq!(dry.get(PropertyKey::Waterlogged), None);
        assert_eq!(
            dry.with(PropertyKey::Waterlogged, PropertyValue::Bool(true)),
            None
        );
    }

    assert_eq!(PropertyKey::Waterlogged.name(), "waterlogged");
    for id in 0..WATERLOGGED_FIRST {
        let state = state_of(id).expect("dry state");
        assert!(!state.is_waterlogged(), "dry id {id} must stay dry");
    }
    for id in WATERLOGGED_FIRST..WATERLOGGED_END {
        let state = state_of(id).expect("waterlogged state");
        assert!(state.is_waterlogged(), "id {id} must be waterlogged");
        assert!(state.block().is_waterloggable());
        let dry = state.with_waterlogged(false).expect("drain waterlogged");
        assert!(dry.id() < WATERLOGGED_FIRST);
        assert_eq!(dry.with_waterlogged(true), Some(state));
        assert_eq!(dry.with_waterlogged(true).unwrap().id(), id);
    }
    for id in WATERLOGGED_END..BLOCK_ID_MAX {
        let state = state_of(id).expect("post-waterlogged state");
        assert_eq!(
            state.is_waterlogged(),
            is_waterlogged_state_id(id),
            "waterlogged parity for id {id}"
        );
        if state.is_waterlogged() {
            assert!(state.block().is_waterloggable());
            let dry = state.with_waterlogged(false).expect("drain waterlogged");
            assert!(!dry.is_waterlogged());
            assert_eq!(dry.with_waterlogged(true), Some(state));
            assert_eq!(dry.with_waterlogged(true).unwrap().id(), id);
        }
    }

    let base_anchors = [
        (
            waterlog::CHEST_WATERLOGGED_BASE,
            BlockState::chest(HorizontalFacing::South, ChestType::Single)
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::LEAVES_WATERLOGGED_BASE,
            BlockState::wood_leaves(WoodSpecies::Oak, 1, false)
                .unwrap()
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::LEAVES_WATERLOGGED_BASE + 14,
            BlockState::wood_leaves(WoodSpecies::Birch, 1, false)
                .unwrap()
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::LEAVES_WATERLOGGED_BASE + 28,
            BlockState::wood_leaves(WoodSpecies::Spruce, 1, false)
                .unwrap()
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::LEAVES_WATERLOGGED_BASE + 42,
            BlockState::wood_leaves(WoodSpecies::Jungle, 1, false)
                .unwrap()
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::LEAVES_WATERLOGGED_BASE + 56,
            BlockState::wood_leaves(WoodSpecies::Acacia, 1, false)
                .unwrap()
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::OAK_STAIRS_WATERLOGGED_BASE,
            BlockState::default_of(BlockId::OakStairs)
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::COBBLESTONE_STAIRS_WATERLOGGED_BASE,
            BlockState::default_of(BlockId::CobblestoneStairs)
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::OAK_SLAB_WATERLOGGED_BASE,
            BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
                .unwrap()
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::OAK_SLAB_WATERLOGGED_BASE + 1,
            BlockState::slab(BlockId::OakSlab, SlabType::Top)
                .unwrap()
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::COBBLESTONE_SLAB_WATERLOGGED_BASE,
            BlockState::slab(BlockId::CobblestoneSlab, SlabType::Bottom)
                .unwrap()
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::OAK_FENCE_WATERLOGGED_BASE,
            BlockState::fence(Connect4::NONE)
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::OAK_TRAPDOOR_WATERLOGGED_BASE,
            BlockState::default_of(BlockId::OakTrapdoor)
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::LADDER_WATERLOGGED_BASE,
            BlockState::ladder(HorizontalFacing::North)
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::COBBLESTONE_WALL_WATERLOGGED_BASE,
            BlockState::default_of(BlockId::CobblestoneWall)
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::GLASS_PANE_WATERLOGGED_BASE,
            BlockState::glass_pane(Connect4::NONE)
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            waterlog::IRON_BARS_WATERLOGGED_BASE,
            BlockState::iron_bars(Connect4::NONE)
                .with_waterlogged(true)
                .unwrap(),
        ),
        (
            POINTED_DRIPSTONE_WATERLOGGED_FIRST,
            BlockState::pointed_dripstone(VerticalDirection::Up, DripstoneThickness::Tip, true),
        ),
    ];
    for (id, state) in base_anchors {
        assert_eq!(state_of(id), Some(state));
        assert_eq!(state.id(), id);
    }
}

#[test]
fn double_slab_rejects_waterlogging_and_mutators_preserve_waterlogged() {
    for block in [BlockId::OakSlab, BlockId::CobblestoneSlab] {
        let double = BlockState::slab(block, SlabType::Double).unwrap();
        assert_eq!(double.waterlogged(), Some(false));
        assert!(!double.is_waterlogged());
        assert!(!double.can_waterlog());
        assert_eq!(double.with_waterlogged(true), None);
        assert_eq!(double.with_waterlogged(false), Some(double));
        assert_eq!(
            double.get(PropertyKey::Waterlogged),
            Some(PropertyValue::Bool(false))
        );
        assert_eq!(
            double.with(PropertyKey::Waterlogged, PropertyValue::Bool(false)),
            Some(double)
        );
        assert_eq!(
            double.with(PropertyKey::Waterlogged, PropertyValue::Bool(true)),
            None
        );

        let wet_bottom = BlockState::slab(block, SlabType::Bottom)
            .unwrap()
            .with_waterlogged(true)
            .unwrap();
        assert!(wet_bottom.can_waterlog());
        let wet_top = wet_bottom.with_slab_type(SlabType::Top).unwrap();
        assert!(wet_top.is_waterlogged());
        let merged = wet_bottom.with_slab_type(SlabType::Double).unwrap();
        assert_eq!(merged, double);
        assert!(!merged.is_waterlogged());
    }

    let wet_chest = BlockState::chest(HorizontalFacing::North, ChestType::Single)
        .with_waterlogged(true)
        .unwrap();
    assert!(
        wet_chest
            .with_facing(HorizontalFacing::East)
            .unwrap()
            .is_waterlogged()
    );
    assert!(
        wet_chest
            .with_chest_type(ChestType::Left)
            .unwrap()
            .is_waterlogged()
    );

    for species in WoodSpecies::ALL {
        let wet_leaves = BlockState::wood_leaves(species, 2, false)
            .unwrap()
            .with_waterlogged(true)
            .unwrap();
        assert!(wet_leaves.with_leaf_distance(6).unwrap().is_waterlogged());
        assert_eq!(wet_leaves.with_leaf_distance(0), None);
        assert!(wet_leaves.with_persistent(true).unwrap().is_waterlogged());
    }

    let wet_stairs = BlockState::default_of(BlockId::OakStairs)
        .with_waterlogged(true)
        .unwrap();
    assert!(
        wet_stairs
            .with_facing(HorizontalFacing::South)
            .unwrap()
            .is_waterlogged()
    );
    assert!(
        wet_stairs
            .with_vertical_half(VerticalHalf::Top)
            .unwrap()
            .is_waterlogged()
    );
    assert!(
        wet_stairs
            .with_stair_shape(StairShape::InnerRight)
            .unwrap()
            .is_waterlogged()
    );

    for connect4_block in [BlockId::OakFence, BlockId::GlassPane, BlockId::IronBars] {
        let wet = BlockState::default_of(connect4_block)
            .with_waterlogged(true)
            .unwrap();
        assert!(
            wet.with_direction_connected(HorizontalFacing::North, true)
                .unwrap()
                .is_waterlogged()
        );
    }

    let wet_trapdoor = BlockState::default_of(BlockId::OakTrapdoor)
        .with_waterlogged(true)
        .unwrap();
    assert!(
        wet_trapdoor
            .with_facing(HorizontalFacing::West)
            .unwrap()
            .is_waterlogged()
    );
    assert!(
        wet_trapdoor
            .with_vertical_half(VerticalHalf::Top)
            .unwrap()
            .is_waterlogged()
    );
    assert!(wet_trapdoor.with_open(true).unwrap().is_waterlogged());

    let wet_ladder = BlockState::ladder(HorizontalFacing::North)
        .with_waterlogged(true)
        .unwrap();
    assert!(
        wet_ladder
            .with_facing(HorizontalFacing::South)
            .unwrap()
            .is_waterlogged()
    );

    let wet_wall = BlockState::default_of(BlockId::CobblestoneWall)
        .with_waterlogged(true)
        .unwrap();
    assert!(wet_wall.with_wall_up(false).unwrap().is_waterlogged());
    assert!(
        wet_wall
            .with_wall_side(HorizontalFacing::East, WallSide::Tall)
            .unwrap()
            .is_waterlogged()
    );

    let lit_signal = BlockState::campfire(HorizontalFacing::South, true, true, false);
    assert_eq!(
        lit_signal.flood_with_water(),
        Some(BlockState::campfire(
            HorizontalFacing::South,
            false,
            true,
            true
        ))
    );
    assert_eq!(
        BlockState::lantern(true, false).flood_with_water(),
        Some(BlockState::lantern(true, true))
    );
    assert_eq!(
        BlockState::soul_campfire(HorizontalFacing::South, true, true, false).flood_with_water(),
        Some(BlockState::soul_campfire(
            HorizontalFacing::South,
            false,
            true,
            true
        ))
    );
    assert_eq!(
        BlockState::soul_lantern(true, false).flood_with_water(),
        Some(BlockState::soul_lantern(true, true))
    );
    assert_eq!(
        BlockState::default_of(BlockId::Stone).flood_with_water(),
        None
    );
}

#[test]
fn survival_core_blocks_dye_colors_and_state_roundtrip() {
    assert_eq!(BlockId::COUNT, 171);
    assert_eq!(SANDSTONE, 1029);
    assert_eq!(LANTERN, 1039);
    assert_eq!(CAMPFIRE, 1043);
    assert_eq!(ORANGE_WOOL, 1075);
    assert_eq!(BLACK_WOOL, 1089);
    assert_eq!(ORANGE_BED, 1090);
    assert_eq!(BLACK_BED, 1202);
    assert_eq!(ANVIL, 1210);
    assert_eq!(CHIPPED_ANVIL, 1214);
    assert_eq!(DAMAGED_ANVIL, 1218);
    assert_eq!(BARREL, 1222);
    assert_eq!(COMPOSTER, 1234);
    assert_eq!(OAK_SIGN, 1243);
    assert_eq!(OAK_WALL_SIGN, 1275);
    assert_eq!(RED_SAND, 1283);
    assert_eq!(POINTED_DRIPSTONE, 1287);
    assert_eq!(FIRE_AGE_EXTRA_BASE, 1307);
    assert_eq!(SOUL_FIRE, 1322);
    assert_eq!(NETHERRACK, 1323);
    assert_eq!(TNT, 1324);
    assert_eq!(REDSTONE_TORCH, 1325);
    assert_eq!(SEA_LANTERN, 1335);
    assert_eq!(JACK_O_LANTERN, 1336);
    assert_eq!(SOUL_TORCH, 1340);
    assert_eq!(SOUL_LANTERN, 1345);
    assert_eq!(SOUL_CAMPFIRE, 1349);
    assert_eq!(REDSTONE_LAMP, 1381);
    assert_eq!(SHROOMLIGHT, 1383);
    assert_eq!(MAGMA_BLOCK, 1384);
    assert_eq!(CRYING_OBSIDIAN, 1385);
    assert_eq!(BLOCK_ID_MAX, 1386);

    for (id, block) in [
        (SANDSTONE, BlockId::Sandstone),
        (COAL_BLOCK, BlockId::CoalBlock),
        (COPPER_BLOCK, BlockId::CopperBlock),
        (GOLD_BLOCK, BlockId::GoldBlock),
        (REDSTONE_BLOCK, BlockId::RedstoneBlock),
        (LAPIS_BLOCK, BlockId::LapisBlock),
        (DIAMOND_BLOCK, BlockId::DiamondBlock),
        (GLOWSTONE, BlockId::Glowstone),
        (ENCHANTING_TABLE, BlockId::EnchantingTable),
        (BOOKSHELF, BlockId::Bookshelf),
        (LANTERN, BlockId::Lantern),
        (CAMPFIRE, BlockId::Campfire),
        (ANVIL, BlockId::Anvil),
        (CHIPPED_ANVIL, BlockId::ChippedAnvil),
        (DAMAGED_ANVIL, BlockId::DamagedAnvil),
        (BARREL, BlockId::Barrel),
        (COMPOSTER, BlockId::Composter),
        (OAK_SIGN, BlockId::OakSign),
        (OAK_WALL_SIGN, BlockId::OakWallSign),
    ] {
        assert_eq!(block.default_state_id(), id, "default id for {block:?}");
        assert_eq!(state_of(id), Some(block.default_state()));
    }

    assert_eq!(DyeColor::White.wool_block(), BlockId::WhiteWool);
    assert_eq!(DyeColor::White.bed_block(), BlockId::Bed);
    assert_eq!(DyeColor::White.wool_item(), crate::items::ITEM_WHITE_WOOL);
    assert_eq!(DyeColor::White.bed_item(), crate::items::ITEM_BED);
    assert_eq!(DyeColor::ALL.len(), 16);
    assert_eq!(DyeColor::NON_WHITE.len(), 15);
    for color in DyeColor::ALL {
        let wool = color.wool_block();
        let bed = color.bed_block();
        assert!(wool.is_wool());
        assert!(!wool.is_bed());
        assert!(bed.is_bed());
        assert!(!bed.is_wool());
        assert_eq!(wool.dye_color(), Some(color));
        assert_eq!(bed.dye_color(), Some(color));
        assert_eq!(DyeColor::from_wool_block(wool), Some(color));
        assert_eq!(DyeColor::from_bed_block(bed), Some(color));
        assert_eq!(DyeColor::from_wool_item(color.wool_item()), Some(color));
        assert_eq!(DyeColor::from_bed_item(color.bed_item()), Some(color));
        assert!(!color.display_name().is_empty());
        assert_ne!(color.rgb(), 0);
        let head = BlockState::bed_of(color, BedPart::Head, HorizontalFacing::East);
        assert_eq!(head.block(), bed);
        assert_eq!(
            head.with_facing(HorizontalFacing::North).unwrap().block(),
            bed
        );
        assert_eq!(
            head.with(PropertyKey::Part, PropertyValue::BedPart(BedPart::Foot))
                .unwrap()
                .block(),
            bed
        );
    }

    for facing in Facing6::ALL {
        assert_eq!(Facing6::from_name(facing.name()), Some(facing));
        assert_eq!(facing.opposite().opposite(), facing);
        let (dx, dy, dz) = facing.offset();
        let (ox, oy, oz) = facing.opposite().offset();
        assert_eq!((dx + ox, dy + oy, dz + oz), (0, 0, 0));
    }

    let wet_lantern = BlockState::lantern(true, true);
    assert_eq!(wet_lantern.hanging(), Some(true));
    assert_eq!(wet_lantern.waterlogged(), Some(true));
    assert_eq!(
        wet_lantern.with_hanging(false).unwrap().waterlogged(),
        Some(true)
    );

    let camp = BlockState::campfire(HorizontalFacing::West, false, true, true);
    assert_eq!(camp.facing(), Some(HorizontalFacing::West));
    assert_eq!(camp.lit(), Some(false));
    assert_eq!(camp.signal_fire(), Some(true));
    assert_eq!(camp.waterlogged(), Some(true));
    assert_eq!(camp.with_lit(true).unwrap().signal_fire(), Some(true));
    assert_eq!(
        camp.with_signal_fire(false).unwrap().waterlogged(),
        Some(true)
    );

    assert_eq!(
        BlockState::anvil(BlockId::Stone, HorizontalFacing::North),
        None
    );
    for anvil_block in [BlockId::Anvil, BlockId::ChippedAnvil, BlockId::DamagedAnvil] {
        assert!(anvil_block.is_anvil());
        let st = BlockState::anvil(anvil_block, HorizontalFacing::East).unwrap();
        assert_eq!(
            st.with_facing(HorizontalFacing::South).unwrap().block(),
            anvil_block
        );
    }

    let barrel = BlockState::barrel(Facing6::Up, true);
    assert_eq!(barrel.facing6(), Some(Facing6::Up));
    assert_eq!(barrel.open(), Some(true));
    assert_eq!(
        barrel.with_open(false).unwrap().facing6(),
        Some(Facing6::Up)
    );
    assert_eq!(
        barrel.with_facing6(Facing6::Down).unwrap().open(),
        Some(true)
    );

    assert_eq!(BlockState::composter(9), None);
    for level in 0..=8u8 {
        let c = BlockState::composter(level).unwrap();
        assert_eq!(c.composter_level(), Some(level));
        assert_eq!(c.id(), COMPOSTER + u16::from(level));
    }

    assert_eq!(BlockState::oak_sign(16, false), None);
    for rot in 0..=15u8 {
        let s = BlockState::oak_sign(rot, true).unwrap();
        assert_eq!(s.sign_rotation(), Some(rot));
        assert!(s.is_waterlogged());
    }
    let wall_sign = BlockState::oak_wall_sign(HorizontalFacing::South, true);
    assert_eq!(wall_sign.facing(), Some(HorizontalFacing::South));
    assert!(wall_sign.is_waterlogged());
}

#[test]
fn luminous_block_families_preserve_block_identity_and_state_layout() {
    for (id, block, count) in [
        (REDSTONE_TORCH, BlockId::RedstoneTorch, 10usize),
        (SEA_LANTERN, BlockId::SeaLantern, 1),
        (JACK_O_LANTERN, BlockId::JackOLantern, 4),
        (SOUL_TORCH, BlockId::SoulTorch, 5),
        (SOUL_LANTERN, BlockId::SoulLantern, 4),
        (SOUL_CAMPFIRE, BlockId::SoulCampfire, 32),
        (REDSTONE_LAMP, BlockId::RedstoneLamp, 2),
        (SHROOMLIGHT, BlockId::Shroomlight, 1),
        (MAGMA_BLOCK, BlockId::MagmaBlock, 1),
        (CRYING_OBSIDIAN, BlockId::CryingObsidian, 1),
    ] {
        assert_eq!(block.default_state_id(), id, "default id for {block:?}");
        assert_eq!(block.state_count(), count, "state count for {block:?}");
        assert_eq!(state_of(id), Some(block.default_state()));
    }

    for (mi, mount) in TorchMount::ALL.into_iter().enumerate() {
        let lit_rt = BlockState::redstone_torch(mount, true);
        let unlit_rt = BlockState::redstone_torch(mount, false);
        assert_eq!(lit_rt.id(), REDSTONE_TORCH + mi as u16);
        assert_eq!(unlit_rt.id(), REDSTONE_TORCH + 5 + mi as u16);
        assert_eq!(lit_rt.with_lit(false), Some(unlit_rt));
        assert_eq!(
            lit_rt.with(
                PropertyKey::Mount,
                PropertyValue::TorchMount(TorchMount::WallPosX)
            ),
            Some(BlockState::redstone_torch(TorchMount::WallPosX, true))
        );

        let st = BlockState::soul_torch(mount);
        assert_eq!(st.id(), SOUL_TORCH + mi as u16);
        assert_eq!(
            st.with(
                PropertyKey::Mount,
                PropertyValue::TorchMount(TorchMount::WallNegZ)
            ),
            Some(BlockState::soul_torch(TorchMount::WallNegZ))
        );
    }

    for (fi, facing) in [
        HorizontalFacing::North,
        HorizontalFacing::East,
        HorizontalFacing::South,
        HorizontalFacing::West,
    ]
    .into_iter()
    .enumerate()
    {
        let jack = BlockState::jack_o_lantern(facing);
        assert_eq!(jack.id(), JACK_O_LANTERN + fi as u16);
        assert_eq!(
            jack.with_facing(HorizontalFacing::South),
            Some(BlockState::jack_o_lantern(HorizontalFacing::South))
        );
    }

    let sl = BlockState::soul_lantern(false, false);
    assert_eq!(
        sl.with_hanging(true),
        Some(BlockState::soul_lantern(true, false))
    );
    assert_eq!(
        sl.with_waterlogged(true),
        Some(BlockState::soul_lantern(false, true))
    );
    assert_eq!(BlockState::soul_lantern(true, true).id(), SOUL_LANTERN + 3);

    let sc = BlockState::soul_campfire(HorizontalFacing::North, true, false, false);
    assert_eq!(
        sc.with_facing(HorizontalFacing::East),
        Some(BlockState::soul_campfire(
            HorizontalFacing::East,
            true,
            false,
            false
        ))
    );
    assert_eq!(
        sc.with_lit(false),
        Some(BlockState::soul_campfire(
            HorizontalFacing::North,
            false,
            false,
            false
        ))
    );
    assert_eq!(
        sc.with_signal_fire(true),
        Some(BlockState::soul_campfire(
            HorizontalFacing::North,
            true,
            true,
            false
        ))
    );
    assert_eq!(
        sc.with_waterlogged(true),
        Some(BlockState::soul_campfire(
            HorizontalFacing::North,
            true,
            false,
            true
        ))
    );

    let lamp_off = BlockState::redstone_lamp(false);
    let lamp_on = BlockState::redstone_lamp(true);
    assert_eq!(lamp_off.id(), REDSTONE_LAMP);
    assert_eq!(lamp_on.id(), REDSTONE_LAMP + 1);
    assert_eq!(lamp_off.with_lit(true), Some(lamp_on));
    assert_eq!(lamp_on.with_lit(false), Some(lamp_off));

    for item in [
        crate::items::ITEM_REDSTONE_TORCH,
        crate::items::ITEM_SEA_LANTERN,
        crate::items::ITEM_JACK_O_LANTERN,
        crate::items::ITEM_SOUL_TORCH,
        crate::items::ITEM_SOUL_LANTERN,
        crate::items::ITEM_SOUL_CAMPFIRE,
        crate::items::ITEM_REDSTONE_LAMP,
        crate::items::ITEM_SHROOMLIGHT,
        crate::items::ITEM_MAGMA_BLOCK,
        crate::items::ITEM_CRYING_OBSIDIAN,
    ] {
        assert_eq!(crate::items::item_stack_limit(item), Some(64));
    }
    assert_eq!(crate::items::ITEM_ID_MAX, 205);
    assert_eq!(
        crate::items::item_stack_limit(crate::items::ITEM_ID_MAX),
        None
    );
}
