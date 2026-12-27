use std::collections::HashSet;

use super::*;

const ALL_KEYS: [PropertyKey; 15] = [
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
        (LAVA_SOURCE, BlockId::LavaSource),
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
    assert_eq!(BLOCK_ID_MAX, 161);
    assert_eq!(all_states().len(), 161);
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
    assert_eq!(BlockState::water(8), None);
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
    let key_names: HashSet<_> = ALL_KEYS.into_iter().map(PropertyKey::name).collect();
    assert_eq!(key_names.len(), ALL_KEYS.len());
}
