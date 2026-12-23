use super::support::{placement_overlaps_player, placement_shape};
use super::*;

// The human registry produces only the default south door form; every
// other local door shape is checked at this private geometry seam.
#[test]
fn source_door_edges_and_zero_box_families() {
    let south = [[0.0, 0.0, 0.8125], [1.0, 1.0, 1.0]];
    let east = [[0.8125, 0.0, 0.0], [1.0, 1.0, 1.0]];
    let west = [[0.0, 0.0, 0.0], [0.1875, 1.0, 1.0]];
    let north = [[0.0, 0.0, 0.0], [1.0, 1.0, 0.1875]];
    for (form, expected) in [
        (62, south),
        (63, east),
        (64, west),
        (65, south),
        (66, north),
        (67, west),
        (68, east),
        (69, north),
    ] {
        assert_eq!(placement_shape(form), Some(expected));
    }
    for form in [
        0, 27, 28, 29, 30, 31, 32, 33, 34, 37, 44, 46, 53, 54, 61, 70, 71, 72, 73, 74, 75, 84, 85,
        86, 87, 88, 89,
    ] {
        assert_eq!(placement_shape(form), None);
        assert!(!placement_overlaps_player(
            form,
            BlockPos::new(0, 64, 0),
            [0.5, 64.0, 0.5]
        ));
    }
    assert_eq!(placement_shape(3), Some([[0.0; 3], [1.0; 3]]));
}

// No human item places farmland, so its short height is proved through
// the same private source shape and overlap helpers used by admission.
#[test]
fn farmland_short_shape_and_strict_contact() {
    let target = BlockPos::new(0, 64, 0);
    for form in [35, 36] {
        assert_eq!(placement_shape(form), Some([[0.0; 3], [1.0, 0.9375, 1.0]]));
        assert!(placement_overlaps_player(form, target, [0.5, 64.875, 0.5]));
        assert!(!placement_overlaps_player(
            form,
            target,
            [0.5, 64.9375, 0.5]
        ));
        assert!(!placement_overlaps_player(form, target, [0.5, 65.0, 0.5]));
    }
}

#[test]
fn companion_placeable_and_plan_mineable_registries_stay_aligned() {
    use domain::blocks::{
        AIR, BARRIER, BED_FOOT_SOUTH, BEDROCK, DIRT, DOOR_LOWER_SOUTH_CLOSED, FARMLAND_DRY, GLASS,
        GRASS, LEAVES, SAPLING, SHORT_GRASS, SNOW_LAYER_1, STONE, TORCH_STANDING, WATER_SOURCE,
        WHEAT_FIRST,
    };

    for spec in PlanBlock::ALL {
        assert_eq!(PlanBlock::from_name(spec.name), Some(spec.block));
        assert_eq!(PlanBlock::from_block_id(spec.block_id), Some(spec.block));
        assert_eq!(companion_placeable_block(spec.block_id), Some(spec.item_id));
    }
    for rejected in [
        AIR,
        DOOR_LOWER_SOUTH_CLOSED,
        BED_FOOT_SOUTH,
        SAPLING,
        TORCH_STANDING,
        FARMLAND_DRY,
        WHEAT_FIRST,
        WATER_SOURCE,
    ] {
        assert_eq!(
            companion_placeable_block(rejected),
            None,
            "block {rejected}"
        );
    }
    for unmineable in [
        AIR,
        BARRIER,
        BEDROCK,
        LEAVES,
        GLASS,
        WATER_SOURCE,
        FARMLAND_DRY,
        WHEAT_FIRST,
        TORCH_STANDING,
        SHORT_GRASS,
        SNOW_LAYER_1,
    ] {
        assert!(!plan_mineable_block(unmineable), "block {unmineable}");
    }
    for mineable in [STONE, DIRT, GRASS, CHEST_BLOCK, FURNACE_BLOCK] {
        assert!(plan_mineable_block(mineable), "block {mineable}");
    }
}
