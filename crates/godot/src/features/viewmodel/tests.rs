use domain::items::{
    ITEM_ACACIA_LEAVES, ITEM_ACACIA_LOG, ITEM_ACACIA_PLANKS, ITEM_ACACIA_SAPLING, ITEM_ALLIUM,
    ITEM_ANVIL, ITEM_APPLE, ITEM_AZURE_BLUET, ITEM_BARREL, ITEM_BASALT, ITEM_BIRCH_LEAVES,
    ITEM_BIRCH_LOG, ITEM_BIRCH_PLANKS, ITEM_BIRCH_SAPLING, ITEM_BLACK_BED, ITEM_BLACK_WOOL,
    ITEM_BLUE_ICE, ITEM_BLUE_ORCHID, ITEM_BOOK, ITEM_BOOKSHELF, ITEM_BREAD, ITEM_BROWN_MUSHROOM,
    ITEM_CACTUS, ITEM_CAMPFIRE, ITEM_CHIPPED_ANVIL, ITEM_COAL_BLOCK, ITEM_COMPOSTER,
    ITEM_CORNFLOWER, ITEM_CRYING_OBSIDIAN, ITEM_DAMAGED_ANVIL, ITEM_DANDELION, ITEM_DIAMOND_BLOCK,
    ITEM_DRAGON_EGG, ITEM_ENCHANTING_TABLE, ITEM_FERN, ITEM_FLINT_AND_STEEL, ITEM_GLOWSTONE,
    ITEM_GLOWSTONE_DUST, ITEM_GUNPOWDER, ITEM_ID_MAX, ITEM_IRON_NUGGET, ITEM_IRON_SWORD,
    ITEM_JACK_O_LANTERN, ITEM_JUNGLE_LEAVES, ITEM_JUNGLE_LOG, ITEM_JUNGLE_PLANKS,
    ITEM_JUNGLE_SAPLING, ITEM_LANTERN, ITEM_LAVA_BUCKET, ITEM_LEATHER, ITEM_LILY_OF_THE_VALLEY,
    ITEM_MAGMA_BLOCK, ITEM_MELON, ITEM_MELON_SLICE, ITEM_NETHERRACK, ITEM_NONE, ITEM_OAK_SIGN,
    ITEM_OBSIDIAN, ITEM_ORANGE_BED, ITEM_ORANGE_WOOL, ITEM_OXEYE_DAISY, ITEM_PAPER,
    ITEM_POINTED_DRIPSTONE, ITEM_POPPY, ITEM_PUMPKIN, ITEM_RED_MUSHROOM, ITEM_RED_SAND,
    ITEM_REDSTONE_LAMP, ITEM_REDSTONE_TORCH, ITEM_SANDSTONE, ITEM_SEA_LANTERN, ITEM_SHROOMLIGHT,
    ITEM_SOUL_CAMPFIRE, ITEM_SOUL_LANTERN, ITEM_SOUL_SOIL, ITEM_SOUL_TORCH, ITEM_SPRUCE_LEAVES,
    ITEM_SPRUCE_LOG, ITEM_SPRUCE_PLANKS, ITEM_SPRUCE_SAPLING, ITEM_STONE, ITEM_STONE_PICKAXE,
    ITEM_SUGAR_CANE, ITEM_TNT, ITEM_WHITE_CONCRETE, ITEM_WHITE_CONCRETE_POWDER,
};

use super::visuals::{HeldItemShape, item_visual};
use super::{SWING_DURATION_SECONDS, VIEWMODEL_BASE_POS, ViewmodelState};

#[test]
fn viewmodel_hides_in_third_person_empty_hand_unadmitted_or_ui_blocked() {
    let mut vm = ViewmodelState::default();
    assert!(!vm.pose(true, true, false).visible);

    vm.observe_held(0, ITEM_STONE);
    vm.step(0.08, false, false);
    vm.step(0.08, false, false);
    let shown = vm.pose(true, true, false);
    assert!(shown.visible);
    assert_eq!(shown.position, VIEWMODEL_BASE_POS);

    assert!(!vm.pose(true, false, false).visible);
    assert!(!vm.pose(false, true, false).visible);
    assert!(!vm.pose(true, true, true).visible);

    vm.observe_held(1, ITEM_NONE);
    assert!(!vm.pose(true, true, false).visible);
}

#[test]
fn equip_raise_drops_on_slot_change_and_rises_to_rest_pose() {
    let mut vm = ViewmodelState::default();
    vm.observe_held(0, ITEM_STONE);
    assert_eq!(vm.equip_height(), 0.0);

    let lowered = vm.pose(true, true, false);
    assert!((lowered.position[1] - (VIEWMODEL_BASE_POS[1] - 0.6)).abs() < 1e-5);

    vm.step(0.05, false, false);
    let mid = vm.pose(true, true, false);
    assert!(mid.position[1] > lowered.position[1]);
    assert!(mid.position[1] < VIEWMODEL_BASE_POS[1]);

    vm.step(0.10, false, false);
    vm.step(0.10, false, false);
    let settled = vm.pose(true, true, false);
    assert_eq!(settled.position, VIEWMODEL_BASE_POS);

    vm.observe_held(1, ITEM_STONE);
    assert_eq!(vm.equip_height(), 0.0);
}

#[test]
fn swing_animation_arcs_on_primary_and_repeats_while_mining() {
    let mut vm = ViewmodelState::default();
    vm.observe_held(0, ITEM_STONE_PICKAXE);
    vm.step(0.08, false, false);
    vm.step(0.08, false, false);
    let rest = vm.pose(true, true, false);

    vm.trigger_swing();
    vm.step(SWING_DURATION_SECONDS * 0.25, false, false);
    let mid = vm.pose(true, true, false);
    assert!(mid.position[0] < rest.position[0]);
    assert!(mid.rotation[0] < rest.rotation[0]);

    for _ in 0..5 {
        vm.step(0.08, false, false);
    }
    assert_eq!(vm.swing_progress(), 0.0);
    assert_eq!(vm.pose(true, true, false).position, VIEWMODEL_BASE_POS);

    vm.step(0.05, true, false);
    assert!(vm.swing_progress() > 0.0);
    for _ in 0..5 {
        vm.step(0.08, true, false);
    }
    assert!(vm.swing_progress() > 0.0);
}

#[test]
fn eating_bob_pulls_food_inward_oscillates_and_resets_on_release() {
    let mut vm = ViewmodelState::default();
    vm.observe_held(0, ITEM_BREAD);
    vm.step(0.08, false, false);
    vm.step(0.08, false, false);
    let rest = vm.pose(true, true, false);

    vm.step(0.05, false, true);
    let eat_a = vm.pose(true, true, false);
    vm.step(0.08, false, true);
    let eat_b = vm.pose(true, true, false);

    assert!(eat_a.position[0] < rest.position[0]);
    assert!(eat_b.position[0] < rest.position[0]);
    assert!((eat_a.position[1] - eat_b.position[1]).abs() > 1e-3);

    vm.step(0.05, false, false);
    assert_eq!(vm.pose(true, true, false).position, VIEWMODEL_BASE_POS);

    vm.observe_held(1, domain::items::ITEM_SHIELD);
    vm.step(0.2, false, false);
    let shield_idle = vm.pose(true, true, false);
    vm.step(0.05, false, true);
    let shield_a = vm.pose(true, true, false);
    vm.step(0.08, false, true);
    let shield_b = vm.pose(true, true, false);
    assert!(shield_a.position[0] < shield_idle.position[0]);
    assert!(shield_a.position[1] > shield_idle.position[1]);
    assert_eq!(shield_a.position, shield_b.position);
    assert_eq!(shield_a.rotation, shield_b.rotation);
}

#[test]
fn visual_catalog_covers_every_registered_item_id() {
    let atlas = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../godot/assets/generated/atlas.rgba8"
    ));
    let layer_count = atlas.len() / crate::bridge::ATLAS_LAYER_BYTES;

    assert!(item_visual(ITEM_NONE).is_none());
    assert!(item_visual(ITEM_ID_MAX).is_none());
    assert_eq!(item_visual(ITEM_STONE).unwrap().shape, HeldItemShape::Block);
    assert_eq!(
        item_visual(ITEM_IRON_SWORD).unwrap().shape,
        HeldItemShape::Tool
    );
    assert_eq!(
        item_visual(ITEM_BREAD).unwrap().shape,
        HeldItemShape::FlatItem
    );

    for item in [
        ITEM_BIRCH_LOG,
        ITEM_SPRUCE_LOG,
        ITEM_JUNGLE_LOG,
        ITEM_ACACIA_LOG,
        ITEM_BIRCH_PLANKS,
        ITEM_SPRUCE_PLANKS,
        ITEM_JUNGLE_PLANKS,
        ITEM_ACACIA_PLANKS,
        ITEM_BIRCH_LEAVES,
        ITEM_SPRUCE_LEAVES,
        ITEM_JUNGLE_LEAVES,
        ITEM_ACACIA_LEAVES,
        ITEM_CACTUS,
        ITEM_PUMPKIN,
        ITEM_MELON,
        ITEM_OBSIDIAN,
        ITEM_BASALT,
        ITEM_SOUL_SOIL,
        ITEM_BLUE_ICE,
        ITEM_SANDSTONE,
        ITEM_COAL_BLOCK,
        ITEM_DIAMOND_BLOCK,
        ITEM_GLOWSTONE,
        ITEM_ORANGE_WOOL,
        ITEM_BLACK_WOOL,
        ITEM_ANVIL,
        ITEM_CHIPPED_ANVIL,
        ITEM_DAMAGED_ANVIL,
        ITEM_ENCHANTING_TABLE,
        ITEM_BOOKSHELF,
        ITEM_BARREL,
        ITEM_COMPOSTER,
        ITEM_RED_SAND,
        ITEM_WHITE_CONCRETE_POWDER,
        ITEM_WHITE_CONCRETE,
        ITEM_DRAGON_EGG,
        ITEM_NETHERRACK,
        ITEM_TNT,
        ITEM_SEA_LANTERN,
        ITEM_JACK_O_LANTERN,
        ITEM_SOUL_LANTERN,
        ITEM_SOUL_CAMPFIRE,
        ITEM_REDSTONE_LAMP,
        ITEM_SHROOMLIGHT,
        ITEM_MAGMA_BLOCK,
        ITEM_CRYING_OBSIDIAN,
    ] {
        assert_eq!(
            item_visual(item).unwrap().shape,
            HeldItemShape::Block,
            "expected Block shape for item {item}"
        );
    }

    for item in [
        ITEM_BIRCH_SAPLING,
        ITEM_SPRUCE_SAPLING,
        ITEM_JUNGLE_SAPLING,
        ITEM_ACACIA_SAPLING,
        ITEM_DANDELION,
        ITEM_POPPY,
        ITEM_BLUE_ORCHID,
        ITEM_ALLIUM,
        ITEM_AZURE_BLUET,
        ITEM_OXEYE_DAISY,
        ITEM_CORNFLOWER,
        ITEM_LILY_OF_THE_VALLEY,
        ITEM_FERN,
        ITEM_SUGAR_CANE,
        ITEM_BROWN_MUSHROOM,
        ITEM_RED_MUSHROOM,
        ITEM_MELON_SLICE,
        ITEM_LAVA_BUCKET,
        ITEM_IRON_NUGGET,
        ITEM_LANTERN,
        ITEM_CAMPFIRE,
        ITEM_GLOWSTONE_DUST,
        ITEM_ORANGE_BED,
        ITEM_BLACK_BED,
        ITEM_PAPER,
        ITEM_LEATHER,
        ITEM_BOOK,
        ITEM_OAK_SIGN,
        ITEM_POINTED_DRIPSTONE,
        ITEM_APPLE,
        ITEM_GUNPOWDER,
    ] {
        assert_eq!(
            item_visual(item).unwrap().shape,
            HeldItemShape::FlatItem,
            "expected FlatItem shape for item {item}"
        );
    }

    assert_eq!(item_visual(ITEM_APPLE).unwrap().atlas_layer, 451);
    assert_eq!(
        item_visual(ITEM_FLINT_AND_STEEL).unwrap().shape,
        HeldItemShape::Tool
    );
    assert_eq!(item_visual(ITEM_FLINT_AND_STEEL).unwrap().atlas_layer, 454);
    assert_eq!(item_visual(ITEM_NETHERRACK).unwrap().atlas_layer, 453);
    assert_eq!(item_visual(ITEM_TNT).unwrap().atlas_layer, 455);
    assert_eq!(item_visual(ITEM_GUNPOWDER).unwrap().atlas_layer, 458);
    assert_eq!(
        item_visual(ITEM_REDSTONE_TORCH).unwrap().shape,
        HeldItemShape::Tool
    );
    assert_eq!(item_visual(ITEM_REDSTONE_TORCH).unwrap().atlas_layer, 459);
    assert_eq!(item_visual(ITEM_SEA_LANTERN).unwrap().atlas_layer, 461);
    assert_eq!(item_visual(ITEM_JACK_O_LANTERN).unwrap().atlas_layer, 462);
    assert_eq!(
        item_visual(ITEM_SOUL_TORCH).unwrap().shape,
        HeldItemShape::Tool
    );
    assert_eq!(item_visual(ITEM_SOUL_TORCH).unwrap().atlas_layer, 463);
    assert_eq!(item_visual(ITEM_SOUL_LANTERN).unwrap().atlas_layer, 464);
    assert_eq!(item_visual(ITEM_SOUL_CAMPFIRE).unwrap().atlas_layer, 465);
    assert_eq!(item_visual(ITEM_REDSTONE_LAMP).unwrap().atlas_layer, 466);
    assert_eq!(item_visual(ITEM_SHROOMLIGHT).unwrap().atlas_layer, 468);
    assert_eq!(item_visual(ITEM_MAGMA_BLOCK).unwrap().atlas_layer, 469);
    assert_eq!(item_visual(ITEM_CRYING_OBSIDIAN).unwrap().atlas_layer, 470);

    for id in 1..ITEM_ID_MAX {
        let vis = item_visual(id).unwrap_or_else(|| panic!("missing visual for item {id}"));
        assert!(
            vis.atlas_layer < layer_count,
            "visual for item {id} references out-of-bounds layer {} (atlas has {layer_count})",
            vis.atlas_layer
        );
    }
}
