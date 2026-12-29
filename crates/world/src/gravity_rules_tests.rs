use domain::blocks::{
    AIR, ANVIL, BLOCK_ID_MAX, BlockId, BlockState, CHEST, CHIPPED_ANVIL, DAMAGED_ANVIL, DANDELION,
    DRAGON_EGG, FERN, FIRE, GRAVEL, HorizontalFacing, LARGE_FERN_LOWER, LARGE_FERN_UPPER,
    LAVA_FALLING, LAVA_SOURCE, OAK_SLAB, POINTED_DRIPSTONE, RED_SAND, SAND, SHORT_GRASS,
    SNOW_LAYER_1, SNOW_LAYER_2, SNOW_LAYER_3, SNOW_LAYER_4, STONE, SlabType, TALL_GRASS_LOWER,
    TALL_GRASS_UPPER, TORCH_STANDING, WATER_FALLING, WATER_SOURCE, WHEAT_FIRST, WHITE_CARPET,
    WHITE_CONCRETE, WHITE_CONCRETE_POWDER, state_of,
};

use super::*;

#[test]
fn gravity_kind_predicate_delay_and_damage_partition_blocks() {
    assert_eq!(gravity_kind(SAND), Some(GravityKind::Plain));
    assert_eq!(gravity_kind(RED_SAND), Some(GravityKind::Plain));
    assert_eq!(gravity_kind(GRAVEL), Some(GravityKind::Plain));
    assert_eq!(
        gravity_kind(WHITE_CONCRETE_POWDER),
        Some(GravityKind::ConcretePowder {
            solid: BlockId::WhiteConcrete
        })
    );
    assert_eq!(
        gravity_kind(ANVIL),
        Some(GravityKind::Anvil {
            wear_next: Some(BlockId::ChippedAnvil)
        })
    );
    assert_eq!(
        gravity_kind(CHIPPED_ANVIL),
        Some(GravityKind::Anvil {
            wear_next: Some(BlockId::DamagedAnvil)
        })
    );
    assert_eq!(
        gravity_kind(DAMAGED_ANVIL),
        Some(GravityKind::Anvil { wear_next: None })
    );
    assert_eq!(gravity_kind(DRAGON_EGG), Some(GravityKind::DragonEgg));
    assert_eq!(
        gravity_kind(POINTED_DRIPSTONE),
        Some(GravityKind::PointedDripstone)
    );
    assert_eq!(gravity_kind(STONE), None);
    assert_eq!(gravity_kind(WHITE_CONCRETE), None);
    assert_eq!(gravity_kind(BLOCK_ID_MAX), None);

    for id in 0..=BLOCK_ID_MAX {
        let block = state_of(id).map(BlockState::block);
        let expected_gravity = matches!(
            block,
            Some(
                BlockId::Sand
                    | BlockId::RedSand
                    | BlockId::Gravel
                    | BlockId::WhiteConcretePowder
                    | BlockId::Anvil
                    | BlockId::ChippedAnvil
                    | BlockId::DamagedAnvil
                    | BlockId::DragonEgg
            )
        );
        assert_eq!(is_gravity_block(id), expected_gravity, "gravity id {id}");
        let expected_delay = match block {
            Some(BlockId::DragonEgg) => Some(5),
            _ if expected_gravity => Some(2),
            _ => None,
        };
        assert_eq!(gravity_fall_delay(id), expected_delay, "delay id {id}");
        let expected_hurt = match block {
            Some(BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil) => Some(2.0),
            _ => None,
        };
        assert_eq!(falling_hurt_per_distance(id), expected_hurt, "hurt id {id}");
        let expected_solid = if block == Some(BlockId::WhiteConcretePowder) {
            Some(WHITE_CONCRETE)
        } else {
            None
        };
        assert_eq!(concrete_solid_block(id), expected_solid, "solid id {id}");
    }
}

#[test]
fn free_and_replaceable_match_horizon_falling_set() {
    for free in [
        AIR,
        FIRE,
        WATER_SOURCE,
        WATER_FALLING,
        LAVA_SOURCE,
        LAVA_FALLING,
        SHORT_GRASS,
        FERN,
        TALL_GRASS_LOWER,
        TALL_GRASS_UPPER,
        LARGE_FERN_LOWER,
        LARGE_FERN_UPPER,
        SNOW_LAYER_1,
    ] {
        assert!(is_free_for_falling(free), "should be free {free}");
        assert!(can_falling_replace(free), "should be replaceable {free}");
    }

    let wl_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wl_dripstone =
        BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Tip, true).id();
    for blocking in [
        TORCH_STANDING,
        OAK_SLAB,
        wl_slab,
        WHITE_CARPET,
        DANDELION,
        WHEAT_FIRST,
        SNOW_LAYER_2,
        SNOW_LAYER_3,
        SNOW_LAYER_4,
        CHEST,
        STONE,
        POINTED_DRIPSTONE,
        wl_dripstone,
        BLOCK_ID_MAX,
    ] {
        assert!(!is_free_for_falling(blocking), "should block {blocking}");
        assert!(
            !can_falling_replace(blocking),
            "should not replace {blocking}"
        );
    }
}

#[test]
fn concrete_water_solidifier_respects_sturdy_faces() {
    assert!(is_water_solidifier(WATER_SOURCE, SupportFace::Up));
    assert!(is_water_solidifier(WATER_FALLING, SupportFace::North));
    assert!(!is_water_solidifier(AIR, SupportFace::Up));
    assert!(!is_water_solidifier(LAVA_SOURCE, SupportFace::Up));
    assert!(!is_water_solidifier(STONE, SupportFace::Up));

    let wl_bottom_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    assert!(!is_water_solidifier(wl_bottom_slab, SupportFace::Down));
    assert!(is_water_solidifier(wl_bottom_slab, SupportFace::Up));
    assert!(is_water_solidifier(wl_bottom_slab, SupportFace::North));

    let wl_dripstone =
        BlockState::pointed_dripstone(VerticalDirection::Up, DripstoneThickness::Tip, true).id();
    for face in SupportFace::ALL {
        assert!(is_water_solidifier(wl_dripstone, face));
    }
}

#[test]
fn anvil_wear_and_placement_facing_match_horizon() {
    for facing in HorizontalFacing::ALL {
        let intact = BlockState::anvil(BlockId::Anvil, facing).unwrap().id();
        let chipped = BlockState::anvil(BlockId::ChippedAnvil, facing)
            .unwrap()
            .id();
        let damaged = BlockState::anvil(BlockId::DamagedAnvil, facing)
            .unwrap()
            .id();
        assert_eq!(wear_anvil_state(intact), Some(chipped));
        assert_eq!(wear_anvil_state(chipped), Some(damaged));
        assert_eq!(wear_anvil_state(damaged), None);
    }
    assert_eq!(wear_anvil_state(STONE), None);
    assert_eq!(wear_anvil_state(BLOCK_ID_MAX), None);

    assert_eq!(
        anvil_placement_facing(HorizontalFacing::North),
        HorizontalFacing::East
    );
    assert_eq!(
        anvil_placement_facing(HorizontalFacing::East),
        HorizontalFacing::South
    );
    assert_eq!(
        anvil_placement_facing(HorizontalFacing::South),
        HorizontalFacing::West
    );
    assert_eq!(
        anvil_placement_facing(HorizontalFacing::West),
        HorizontalFacing::North
    );
}

#[test]
fn pointed_dripstone_survival_and_thickness_match_horizon() {
    let up_tip =
        BlockState::pointed_dripstone(VerticalDirection::Up, DripstoneThickness::Tip, false).id();
    let up_tip_wet =
        BlockState::pointed_dripstone(VerticalDirection::Up, DripstoneThickness::Tip, true).id();
    let up_merge =
        BlockState::pointed_dripstone(VerticalDirection::Up, DripstoneThickness::TipMerge, false)
            .id();
    let up_frustum =
        BlockState::pointed_dripstone(VerticalDirection::Up, DripstoneThickness::Frustum, false)
            .id();
    let down_tip =
        BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Tip, false).id();
    let down_frustum =
        BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Frustum, false)
            .id();
    let down_middle =
        BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Middle, false)
            .id();

    let bottom_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let top_slab = BlockState::slab(BlockId::OakSlab, SlabType::Top)
        .unwrap()
        .id();

    assert!(pointed_dripstone_can_survive(VerticalDirection::Up, STONE));
    assert!(pointed_dripstone_can_survive(
        VerticalDirection::Up,
        top_slab
    ));
    assert!(!pointed_dripstone_can_survive(
        VerticalDirection::Up,
        bottom_slab
    ));
    assert!(pointed_dripstone_can_survive(VerticalDirection::Up, up_tip));
    assert!(pointed_dripstone_can_survive(
        VerticalDirection::Up,
        up_tip_wet
    ));
    assert!(!pointed_dripstone_can_survive(
        VerticalDirection::Up,
        down_tip
    ));
    assert!(!pointed_dripstone_can_survive(VerticalDirection::Up, AIR));

    assert!(pointed_dripstone_can_survive(
        VerticalDirection::Down,
        STONE
    ));
    assert!(pointed_dripstone_can_survive(
        VerticalDirection::Down,
        bottom_slab
    ));
    assert!(!pointed_dripstone_can_survive(
        VerticalDirection::Down,
        top_slab
    ));
    assert!(pointed_dripstone_can_survive(
        VerticalDirection::Down,
        down_tip
    ));
    assert!(!pointed_dripstone_can_survive(
        VerticalDirection::Down,
        up_tip
    ));
    assert!(!pointed_dripstone_can_survive(
        VerticalDirection::Down,
        BLOCK_ID_MAX
    ));

    // Four-block stalactite column: Tip -> Frustum -> Middle -> Base.
    assert_eq!(
        pointed_dripstone_thickness(VerticalDirection::Down, AIR, down_frustum, true),
        DripstoneThickness::Tip
    );
    assert_eq!(
        pointed_dripstone_thickness(VerticalDirection::Down, down_tip, down_middle, true),
        DripstoneThickness::Frustum
    );
    assert_eq!(
        pointed_dripstone_thickness(VerticalDirection::Down, down_frustum, down_middle, true),
        DripstoneThickness::Middle
    );
    assert_eq!(
        pointed_dripstone_thickness(VerticalDirection::Down, down_middle, STONE, true),
        DripstoneThickness::Base
    );
    assert_eq!(
        pointed_dripstone_thickness(VerticalDirection::Down, down_frustum, STONE, true),
        DripstoneThickness::Base
    );

    // Opposing tip merge behavior.
    assert_eq!(
        pointed_dripstone_thickness(VerticalDirection::Down, up_tip, STONE, true),
        DripstoneThickness::TipMerge
    );
    assert_eq!(
        pointed_dripstone_thickness(VerticalDirection::Down, up_tip, STONE, false),
        DripstoneThickness::Tip
    );
    assert_eq!(
        pointed_dripstone_thickness(VerticalDirection::Down, up_merge, STONE, false),
        DripstoneThickness::TipMerge
    );
    assert_eq!(
        pointed_dripstone_thickness(VerticalDirection::Up, up_merge, STONE, true),
        DripstoneThickness::Frustum
    );
    assert_eq!(
        pointed_dripstone_thickness(VerticalDirection::Up, up_frustum, STONE, true),
        DripstoneThickness::Base
    );
}
