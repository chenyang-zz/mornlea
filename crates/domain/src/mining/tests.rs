use super::*;
use crate::blocks::{
    ACACIA_LEAVES, ACACIA_LOG, ACACIA_PLANKS, ACACIA_SAPLING, AIR, ANVIL, BARRIER, BASALT, BEDROCK,
    BIRCH_LEAVES, BIRCH_LOG, BIRCH_PLANKS, BIRCH_SAPLING, BLOCK_ID_MAX, BLUE_ICE, BROWN_MUSHROOM,
    BlockId, BlockState, CACTUS, CHIPPED_ANVIL, COAL_BLOCK, COAL_ORE, COBBLED_DEEPSLATE,
    COBBLESTONE, COPPER_BLOCK, COPPER_ORE, CRYING_OBSIDIAN, DAMAGED_ANVIL, DANDELION, DEEPSLATE,
    DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE,
    DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_BLOCK, DIAMOND_ORE,
    DRAGON_EGG, ENCHANTING_TABLE, FERN, FIRE, FURNACE, GOLD_BLOCK, GOLD_ORE, IRON_BLOCK, IRON_ORE,
    JACK_O_LANTERN, JUNGLE_LEAVES, JUNGLE_LOG, JUNGLE_PLANKS, JUNGLE_SAPLING, LAPIS_BLOCK,
    LAPIS_ORE, LARGE_FERN_LOWER, LARGE_FERN_UPPER, LAVA_FALLING, LAVA_LEVEL_7, LAVA_SOURCE, LEAVES,
    LILY_OF_THE_VALLEY, MAGMA_BLOCK, MELON, NETHERRACK, OBSIDIAN, POINTED_DRIPSTONE, PUMPKIN,
    RED_MUSHROOM, RED_SAND, REDSTONE_BLOCK, REDSTONE_LAMP, REDSTONE_ORE, REDSTONE_TORCH, SANDSTONE,
    SAPLING, SEA_LANTERN, SHORT_GRASS, SHROOMLIGHT, SNOW_BLOCK, SNOW_LAYER_1, SOUL_CAMPFIRE,
    SOUL_FIRE, SOUL_LANTERN, SOUL_SOIL, SOUL_TORCH, SPRUCE_LEAVES, SPRUCE_LOG, SPRUCE_PLANKS,
    SPRUCE_SAPLING, STONE, STONE_BRICK, SUGAR_CANE, TALL_GRASS_LOWER, TALL_GRASS_UPPER, TNT,
    WATER_SOURCE, WHITE_CONCRETE, WHITE_CONCRETE_POWDER, WHITE_WOOL, WoodSpecies, state_of,
};
use crate::items::{
    ITEM_BROKEN_BOW, ITEM_BROKEN_DIAMOND_AXE, ITEM_BROKEN_DIAMOND_HOE, ITEM_BROKEN_DIAMOND_PICKAXE,
    ITEM_BROKEN_DIAMOND_SHOVEL, ITEM_BROKEN_DIAMOND_SWORD, ITEM_BROKEN_GOLDEN_AXE,
    ITEM_BROKEN_GOLDEN_HOE, ITEM_BROKEN_GOLDEN_PICKAXE, ITEM_BROKEN_GOLDEN_SHOVEL,
    ITEM_BROKEN_GOLDEN_SWORD, ITEM_BROKEN_IRON_AXE, ITEM_BROKEN_IRON_HOE, ITEM_BROKEN_IRON_PICKAXE,
    ITEM_BROKEN_IRON_SHOVEL, ITEM_BROKEN_IRON_SWORD, ITEM_BROKEN_SHEARS, ITEM_BROKEN_STONE_AXE,
    ITEM_BROKEN_STONE_HOE, ITEM_BROKEN_STONE_PICKAXE, ITEM_BROKEN_STONE_SHOVEL,
    ITEM_BROKEN_STONE_SWORD, ITEM_BROKEN_WOODEN_AXE, ITEM_BROKEN_WOODEN_HOE,
    ITEM_BROKEN_WOODEN_PICKAXE, ITEM_BROKEN_WOODEN_SHOVEL, ITEM_BROKEN_WOODEN_SWORD,
    ITEM_DIAMOND_AXE, ITEM_DIAMOND_HOE, ITEM_DIAMOND_PICKAXE, ITEM_DIAMOND_SHOVEL,
    ITEM_DIAMOND_SWORD, ITEM_GOLDEN_AXE, ITEM_GOLDEN_PICKAXE, ITEM_GOLDEN_SHOVEL,
    ITEM_GOLDEN_SWORD, ITEM_ID_MAX, ITEM_IRON_AXE, ITEM_IRON_HOE, ITEM_IRON_PICKAXE,
    ITEM_IRON_SHOVEL, ITEM_IRON_SWORD, ITEM_NONE, ITEM_SHEARS, ITEM_STONE_AXE, ITEM_STONE_HOE,
    ITEM_STONE_PICKAXE, ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_WOODEN_AXE, ITEM_WOODEN_PICKAXE,
    ITEM_WOODEN_SHOVEL, ITEM_WOODEN_SWORD, broken_item_form,
};
use crate::locations::BlockPos;
use crate::values::HotbarSlot;

fn ticks_to_break(block: u16, held: u16, eye_in_water: bool, on_ground: bool) -> (u32, bool) {
    let slot = HotbarSlot::new(0).unwrap();
    let target = BlockPos::new(1, 64, 1);
    let mut swing = None;
    for _ in 0..1000 {
        match step_mining(
            swing,
            0,
            MiningStepInput {
                active: true,
                target: Some((target, block)),
                tool_slot: slot,
                tool_item: held,
                on_ground,
                eye_in_water,
                mode: MiningMode::Survival,
            },
        ) {
            MiningStepOutcome::InProgress(next) => swing = Some(next),
            MiningStepOutcome::Completed { swing, .. } => return (swing.ticks, swing.harvestable),
            MiningStepOutcome::Idle { .. } => panic!("block {block} became idle"),
        }
    }
    panic!("block {block} did not break within 1000 ticks")
}

#[test]
fn stone_and_cobblestone_require_pickaxe_matching_horizon() {
    let cases = [
        (STONE, ITEM_NONE, 150, 151, false),
        (STONE, ITEM_WOODEN_PICKAXE, 23, 23, true),
        (STONE, ITEM_STONE_PICKAXE, 12, 12, true),
        (STONE, ITEM_IRON_PICKAXE, 8, 8, true),
        (STONE, ITEM_DIAMOND_PICKAXE, 6, 6, true),
        (STONE, ITEM_GOLDEN_PICKAXE, 4, 4, true),
        (COBBLESTONE, ITEM_NONE, 200, 201, false),
        (COBBLESTONE, ITEM_WOODEN_PICKAXE, 30, 30, true),
        (COBBLESTONE, ITEM_STONE_PICKAXE, 15, 15, true),
        (COBBLESTONE, ITEM_IRON_PICKAXE, 10, 10, true),
        (COBBLESTONE, ITEM_DIAMOND_PICKAXE, 8, 8, true),
        (COBBLESTONE, ITEM_GOLDEN_PICKAXE, 5, 5, true),
    ];
    for (block, held, formula_ticks, loop_ticks, expected_harvest) in cases {
        let spec = block_mining_spec(block);
        let harvestable = has_correct_tool_for_drops(block, held);
        let delta = destroy_progress(
            spec.hardness,
            harvestable,
            destroy_speed(tool_speed(block, held), false, true),
        );
        assert_eq!(
            ((1.0_f32 / delta).ceil() as u32, harvestable),
            (formula_ticks, expected_harvest),
            "formula mismatch block {block} held {held}"
        );
        assert_eq!(
            ticks_to_break(block, held, false, true),
            (loop_ticks, expected_harvest),
            "loop mismatch block {block} held {held}"
        );
    }
}

#[test]
fn horizon_ground_tick_counts_and_harvest_rules() {
    let cases = [
        (STONE, ITEM_STONE_PICKAXE, 12, 12, true),
        (STONE, ITEM_IRON_PICKAXE, 8, 8, true),
        (COBBLESTONE, ITEM_STONE_PICKAXE, 15, 15, true),
        (COBBLESTONE, ITEM_IRON_PICKAXE, 10, 10, true),
        (7, ITEM_NONE, 300, 301, false),
        (7, ITEM_STONE_PICKAXE, 23, 23, true),
        (9, ITEM_NONE, 350, 350, false),
        (9, ITEM_STONE_PICKAXE, 27, 27, true),
        (3, ITEM_NONE, 15, 15, true),
        (4, ITEM_NONE, 18, 18, true),
        (17, ITEM_NONE, 60, 61, true),
        (11, ITEM_NONE, 75, 76, true),
        (45, ITEM_NONE, 75, 76, true),
        (10, ITEM_STONE_PICKAXE, 38, 38, true),
        (10, ITEM_IRON_PICKAXE, 25, 25, true),
        (10, ITEM_NONE, 500, 501, false),
        (8, ITEM_NONE, 300, 301, false),
        (8, ITEM_STONE_PICKAXE, 23, 23, true),
        (8, ITEM_IRON_PICKAXE, 15, 15, true),
        (85, ITEM_NONE, 10, 10, false),
        (85, ITEM_STONE_SHOVEL, 1, 1, true),
        (85, ITEM_IRON_SHOVEL, 1, 1, true),
        (86, ITEM_STONE_SHOVEL, 1, 1, true),
        (87, ITEM_STONE_SHOVEL, 1, 1, true),
        (88, ITEM_STONE_SHOVEL, 1, 1, true),
        (25, ITEM_NONE, 20, 20, false),
        (25, ITEM_STONE_SHOVEL, 2, 2, true),
        (25, ITEM_IRON_SHOVEL, 1, 1, true),
        (22, ITEM_NONE, 24, 24, true),
        (22, ITEM_SHEARS, 5, 5, true),
        (20, ITEM_NONE, 9, 9, true),
        (19, ITEM_NONE, 6, 6, true),
        (19, ITEM_WOODEN_SWORD, 4, 4, true),
        (19, ITEM_STONE_HOE, 2, 2, true),
        (19, ITEM_IRON_HOE, 1, 1, true),
        (71, ITEM_NONE, 1, 1, true),
        (75, ITEM_NONE, 1, 1, true),
        (76, ITEM_NONE, 6, 6, true),
        (62, ITEM_NONE, 90, 90, true),
        (DEEPSLATE, ITEM_NONE, 300, 301, false),
        (DEEPSLATE, ITEM_STONE_PICKAXE, 23, 23, true),
        (DEEPSLATE, ITEM_IRON_PICKAXE, 15, 15, true),
        (COBBLED_DEEPSLATE, ITEM_NONE, 350, 350, false),
        (COBBLED_DEEPSLATE, ITEM_STONE_PICKAXE, 27, 27, true),
        (COBBLED_DEEPSLATE, ITEM_IRON_PICKAXE, 18, 18, true),
        (COPPER_ORE, ITEM_NONE, 300, 301, false),
        (COPPER_ORE, ITEM_STONE_PICKAXE, 23, 23, true),
        (LAPIS_ORE, ITEM_STONE_PICKAXE, 23, 23, true),
        (GOLD_ORE, ITEM_STONE_PICKAXE, 75, 76, false),
        (GOLD_ORE, ITEM_IRON_PICKAXE, 15, 15, true),
        (REDSTONE_ORE, ITEM_STONE_PICKAXE, 75, 76, false),
        (REDSTONE_ORE, ITEM_IRON_PICKAXE, 15, 15, true),
        (DIAMOND_ORE, ITEM_STONE_PICKAXE, 75, 76, false),
        (DIAMOND_ORE, ITEM_IRON_PICKAXE, 15, 15, true),
        (DEEPSLATE_COAL_ORE, ITEM_NONE, 450, 450, false),
        (DEEPSLATE_COAL_ORE, ITEM_STONE_PICKAXE, 34, 34, true),
        (DEEPSLATE_IRON_ORE, ITEM_STONE_PICKAXE, 34, 34, true),
        (DEEPSLATE_COPPER_ORE, ITEM_STONE_PICKAXE, 34, 34, true),
        (DEEPSLATE_LAPIS_ORE, ITEM_STONE_PICKAXE, 34, 34, true),
        (DEEPSLATE_GOLD_ORE, ITEM_STONE_PICKAXE, 113, 113, false),
        (DEEPSLATE_GOLD_ORE, ITEM_IRON_PICKAXE, 23, 23, true),
        (DEEPSLATE_REDSTONE_ORE, ITEM_STONE_PICKAXE, 113, 113, false),
        (DEEPSLATE_REDSTONE_ORE, ITEM_IRON_PICKAXE, 23, 23, true),
        (DEEPSLATE_DIAMOND_ORE, ITEM_STONE_PICKAXE, 113, 113, false),
        (DEEPSLATE_DIAMOND_ORE, ITEM_IRON_PICKAXE, 23, 23, true),
        (BIRCH_LOG, ITEM_NONE, 60, 61, true),
        (SPRUCE_LOG, ITEM_NONE, 60, 61, true),
        (JUNGLE_LOG, ITEM_NONE, 60, 61, true),
        (ACACIA_LOG, ITEM_NONE, 60, 61, true),
        (BIRCH_PLANKS, ITEM_NONE, 60, 61, true),
        (SPRUCE_PLANKS, ITEM_NONE, 60, 61, true),
        (JUNGLE_PLANKS, ITEM_NONE, 60, 61, true),
        (ACACIA_PLANKS, ITEM_NONE, 60, 61, true),
        (BIRCH_LEAVES, ITEM_NONE, 6, 6, true),
        (BIRCH_LEAVES, ITEM_WOODEN_SWORD, 4, 4, true),
        (SPRUCE_LEAVES, ITEM_STONE_HOE, 2, 2, true),
        (JUNGLE_LEAVES, ITEM_IRON_HOE, 1, 1, true),
        (ACACIA_LEAVES, ITEM_NONE, 6, 6, true),
        (BIRCH_SAPLING, ITEM_NONE, 1, 1, true),
        (SPRUCE_SAPLING, ITEM_NONE, 1, 1, true),
        (JUNGLE_SAPLING, ITEM_NONE, 1, 1, true),
        (ACACIA_SAPLING, ITEM_NONE, 1, 1, true),
        (DANDELION, ITEM_NONE, 1, 1, true),
        (LILY_OF_THE_VALLEY, ITEM_NONE, 1, 1, true),
        (FERN, ITEM_NONE, 1, 1, true),
        (TALL_GRASS_LOWER, ITEM_NONE, 1, 1, true),
        (TALL_GRASS_UPPER, ITEM_NONE, 1, 1, true),
        (LARGE_FERN_LOWER, ITEM_NONE, 1, 1, true),
        (LARGE_FERN_UPPER, ITEM_NONE, 1, 1, true),
        (SUGAR_CANE, ITEM_NONE, 1, 1, true),
        (CACTUS, ITEM_NONE, 12, 13, true),
        (BROWN_MUSHROOM, ITEM_NONE, 1, 1, true),
        (RED_MUSHROOM, ITEM_NONE, 1, 1, true),
        (PUMPKIN, ITEM_NONE, 30, 30, true),
        (MELON, ITEM_NONE, 30, 30, true),
        (OBSIDIAN, ITEM_IRON_PICKAXE, 834, 834, false),
        (OBSIDIAN, crate::items::ITEM_DIAMOND_PICKAXE, 188, 188, true),
        (BASALT, ITEM_NONE, 125, 125, false),
        (BASALT, ITEM_STONE_PICKAXE, 10, 10, true),
        (SOUL_SOIL, ITEM_NONE, 15, 15, true),
        (SOUL_SOIL, ITEM_STONE_SHOVEL, 4, 4, true),
        (BLUE_ICE, ITEM_IRON_PICKAXE, 15, 15, true),
        (FIRE, ITEM_NONE, 1, 1, true),
        (SOUL_FIRE, ITEM_NONE, 1, 1, true),
        (NETHERRACK, ITEM_NONE, 40, 41, false),
        (NETHERRACK, ITEM_STONE_PICKAXE, 3, 3, true),
        (NETHERRACK, ITEM_IRON_PICKAXE, 2, 2, true),
        (TNT, ITEM_NONE, 1, 1, true),
        (RED_SAND, ITEM_NONE, 15, 15, true),
        (RED_SAND, ITEM_STONE_SHOVEL, 4, 4, true),
        (WHITE_CONCRETE_POWDER, ITEM_NONE, 15, 15, true),
        (WHITE_CONCRETE_POWDER, ITEM_STONE_SHOVEL, 4, 4, true),
        (WHITE_CONCRETE, ITEM_NONE, 180, 180, false),
        (WHITE_CONCRETE, ITEM_STONE_PICKAXE, 14, 14, true),
        (ANVIL, ITEM_NONE, 500, 501, false),
        (ANVIL, ITEM_STONE_PICKAXE, 38, 38, true),
        (CHIPPED_ANVIL, ITEM_STONE_PICKAXE, 38, 38, true),
        (DAMAGED_ANVIL, ITEM_IRON_PICKAXE, 25, 25, true),
        (DRAGON_EGG, ITEM_NONE, 90, 90, true),
        (POINTED_DRIPSTONE, ITEM_NONE, 45, 45, true),
        (POINTED_DRIPSTONE, ITEM_STONE_PICKAXE, 12, 12, true),
        (REDSTONE_TORCH, ITEM_NONE, 1, 1, true),
        (SOUL_TORCH, ITEM_NONE, 1, 1, true),
        (SEA_LANTERN, ITEM_NONE, 9, 9, true),
        (REDSTONE_LAMP, ITEM_NONE, 9, 9, true),
        (JACK_O_LANTERN, ITEM_NONE, 30, 30, true),
        (SOUL_LANTERN, ITEM_NONE, 350, 350, false),
        (SOUL_LANTERN, ITEM_STONE_PICKAXE, 27, 27, true),
        (SOUL_CAMPFIRE, ITEM_NONE, 60, 61, true),
        (SHROOMLIGHT, ITEM_NONE, 30, 30, true),
        (SHROOMLIGHT, ITEM_STONE_HOE, 8, 8, true),
        (SHROOMLIGHT, ITEM_IRON_HOE, 5, 5, true),
        (MAGMA_BLOCK, ITEM_NONE, 50, 51, false),
        (MAGMA_BLOCK, ITEM_STONE_PICKAXE, 4, 4, true),
        (CRYING_OBSIDIAN, ITEM_IRON_PICKAXE, 834, 834, false),
        (
            CRYING_OBSIDIAN,
            crate::items::ITEM_DIAMOND_PICKAXE,
            188,
            188,
            true,
        ),
    ];
    for (block, held, formula_ticks, loop_ticks, expected_harvest) in cases {
        let spec = block_mining_spec(block);
        let harvestable = has_correct_tool_for_drops(block, held);
        let delta = destroy_progress(
            spec.hardness,
            harvestable,
            destroy_speed(tool_speed(block, held), false, true),
        );
        assert_eq!(
            ((1.0_f32 / delta).ceil() as u32, harvestable),
            (formula_ticks, expected_harvest),
            "formula mismatch block {block} held {held}"
        );
        assert_eq!(
            ticks_to_break(block, held, false, true),
            (loop_ticks, expected_harvest),
            "f32 loop mismatch block {block} held {held}"
        );
    }
    for unbreakable in [
        0,
        1,
        5,
        27,
        34,
        LAVA_SOURCE,
        LAVA_FALLING,
        LAVA_LEVEL_7,
        BLOCK_ID_MAX,
    ] {
        assert!(block_mining_spec(unbreakable).hardness < 0.0);
        assert!(!has_correct_tool_for_drops(unbreakable, ITEM_NONE));
        assert!(!has_correct_tool_for_drops(unbreakable, ITEM_IRON_PICKAXE));
    }
    assert!(!has_correct_tool_for_drops(OBSIDIAN, ITEM_STONE_PICKAXE));
    assert!(!has_correct_tool_for_drops(OBSIDIAN, ITEM_IRON_PICKAXE));
    assert!(has_correct_tool_for_drops(
        OBSIDIAN,
        crate::items::ITEM_DIAMOND_PICKAXE
    ));
    assert!(!has_correct_tool_for_drops(
        CRYING_OBSIDIAN,
        ITEM_STONE_PICKAXE
    ));
    assert!(!has_correct_tool_for_drops(
        CRYING_OBSIDIAN,
        ITEM_IRON_PICKAXE
    ));
    assert!(has_correct_tool_for_drops(
        CRYING_OBSIDIAN,
        crate::items::ITEM_DIAMOND_PICKAXE
    ));
    assert_eq!(
        tool_speed(crate::blocks::STONE, crate::items::ITEM_GOLDEN_PICKAXE),
        12.0
    );
    assert!(!has_correct_tool_for_drops(
        crate::blocks::IRON_ORE,
        crate::items::ITEM_GOLDEN_PICKAXE
    ));
    for (axe, expected_speed) in [
        (crate::items::ITEM_WOODEN_AXE, 2.0),
        (crate::items::ITEM_STONE_AXE, 4.0),
        (crate::items::ITEM_IRON_AXE, 6.0),
        (crate::items::ITEM_GOLDEN_AXE, 12.0),
        (crate::items::ITEM_DIAMOND_AXE, 8.0),
    ] {
        assert_eq!(tool_speed(crate::blocks::OAK_LOG, axe), expected_speed);
        assert_eq!(tool_speed(crate::blocks::OAK_PLANKS, axe), expected_speed);
        assert_eq!(tool_speed(crate::blocks::CHEST, axe), expected_speed);
        assert_eq!(tool_speed(crate::blocks::WORKBENCH, axe), expected_speed);
    }
    assert!(!block_mining_spec(BLUE_ICE).drops_without_silk_touch);
    assert!(!block_mining_spec(FIRE).drops_without_silk_touch);
    assert!(!block_mining_spec(SOUL_FIRE).drops_without_silk_touch);
    assert_eq!(mining_tool_wear(FIRE, ITEM_IRON_PICKAXE), 0);
    assert_eq!(mining_tool_wear(SOUL_FIRE, ITEM_IRON_PICKAXE), 0);
    assert_eq!(mining_tool_wear(TNT, ITEM_IRON_PICKAXE), 0);
    assert!(block_mining_spec(TNT).drops_without_silk_touch);
    assert!(is_fluid(LAVA_SOURCE));
    for id in LAVA_FALLING..=LAVA_LEVEL_7 {
        assert!(is_fluid(id));
    }
    assert!(!is_fluid(BLOCK_ID_MAX));
    for age in 0..=15u8 {
        assert!(is_fire(BlockState::fire(age).unwrap().id()));
    }
    assert!(is_fire(SOUL_FIRE));
    assert!(!is_fire(NETHERRACK));
    assert!(!is_fire(LAVA_SOURCE));
    assert!(!is_fire(BLOCK_ID_MAX));
}

#[test]
fn extended_block_states_inherit_block_id_mining_specs_and_predicates() {
    for id in 0..BLOCK_ID_MAX {
        let state = state_of(id).expect("state id must be registered");
        let block = state.block();
        assert_eq!(
            block_mining_spec(id),
            block_mining_spec(block.default_state_id()),
            "mining spec drift for state {id} ({block:?})"
        );
        assert_eq!(is_oak_log(id), block == BlockId::OakLog);
        assert_eq!(is_log(id), block.is_log());
        assert_eq!(is_furnace(id), block == BlockId::Furnace);
        assert_eq!(is_chest(id), block == BlockId::Chest);
        assert_eq!(is_leaves(id), block.is_leaves());
        assert_eq!(is_sapling(id), block.is_sapling());
        assert_eq!(is_flower(id), block.is_flower());
        assert_eq!(is_double_plant(id), block.is_double_plant());
        assert_eq!(is_mushroom(id), block.is_mushroom());
        assert_eq!(is_sugar_cane(id), block == BlockId::SugarCane);
        assert_eq!(is_cactus(id), block == BlockId::Cactus);
        assert_eq!(
            is_wild_grass(id),
            matches!(
                block,
                BlockId::ShortGrass | BlockId::Fern | BlockId::TallGrass | BlockId::LargeFern
            )
        );
        assert_eq!(
            is_plant(id),
            is_crop(id)
                || is_wild_grass(id)
                || is_sapling(id)
                || is_flower(id)
                || is_mushroom(id)
                || is_sugar_cane(id)
        );
        assert_eq!(is_door(id), block == BlockId::Door);
        assert_eq!(
            is_fire(id),
            matches!(block, BlockId::Fire | BlockId::SoulFire)
        );
        assert_eq!(
            is_fluid(id),
            matches!(block, BlockId::Water | BlockId::Lava)
        );
    }
    for id in 0..BLOCK_ID_MAX {
        let state = state_of(id).expect("registered state");
        if !state.is_waterlogged() {
            continue;
        }
        let dry_id = state.with_waterlogged(false).unwrap().id();
        assert!(!is_fluid(id), "waterlogged state {id} is not a pure fluid");
        assert_eq!(block_mining_spec(id), block_mining_spec(dry_id));
        assert_eq!(
            has_correct_tool_for_drops(id, ITEM_IRON_PICKAXE),
            has_correct_tool_for_drops(dry_id, ITEM_IRON_PICKAXE)
        );
        assert_eq!(
            tool_speed(id, ITEM_IRON_PICKAXE).to_bits(),
            tool_speed(dry_id, ITEM_IRON_PICKAXE).to_bits()
        );
    }
    assert!(is_storage_container(crate::blocks::CHEST));
    assert!(is_storage_container(crate::blocks::BARREL));
    assert!(!is_chest(crate::blocks::BARREL));
    assert!(is_barrel(crate::blocks::BARREL));
    assert!(is_torch(TORCH_STANDING));
    assert!(is_torch(REDSTONE_TORCH));
    assert!(is_torch(SOUL_TORCH));
    assert!(is_campfire(crate::blocks::CAMPFIRE));
    assert!(is_campfire(SOUL_CAMPFIRE));
    assert!(is_composter(crate::blocks::COMPOSTER));
    assert!(is_lantern(crate::blocks::LANTERN));
    assert!(is_lantern(SOUL_LANTERN));
    assert!(is_anvil(crate::blocks::ANVIL));
    assert!(is_anvil(crate::blocks::CHIPPED_ANVIL));
    assert!(is_anvil(crate::blocks::DAMAGED_ANVIL));
    assert!(is_sign(crate::blocks::OAK_SIGN));
    assert!(is_sign(crate::blocks::OAK_WALL_SIGN));
    for color in crate::blocks::DyeColor::ALL {
        assert!(is_wool(color.wool_block().default_state_id()));
        assert!(is_bed(color.bed_block().default_state_id()));
    }
    assert!(!has_correct_tool_for_drops(
        crate::blocks::DIAMOND_BLOCK,
        ITEM_STONE_PICKAXE
    ));
    assert!(has_correct_tool_for_drops(
        crate::blocks::DIAMOND_BLOCK,
        ITEM_IRON_PICKAXE
    ));
    assert!(has_correct_tool_for_drops(
        crate::blocks::COPPER_BLOCK,
        ITEM_STONE_PICKAXE
    ));
    assert!(has_correct_tool_for_drops(
        crate::blocks::GLOWSTONE,
        ITEM_NONE
    ));
    assert_eq!(
        tool_speed(crate::blocks::RED_WOOL, crate::items::ITEM_SHEARS),
        5.0
    );
    let wet_chest_id = BlockId::Chest
        .default_state()
        .with_waterlogged(true)
        .unwrap()
        .id();
    assert!(is_chest(wet_chest_id));
    assert!(!is_fluid(wet_chest_id));
    assert!(!is_plant(CACTUS));
    assert!(!is_plant(PUMPKIN));
    assert!(!is_plant(MELON));
    assert!(!is_oak_log(BLOCK_ID_MAX));
    assert!(!is_log(BLOCK_ID_MAX));
    assert!(!is_furnace(BLOCK_ID_MAX));
    assert!(!is_chest(BLOCK_ID_MAX));
    assert!(!is_leaves(BLOCK_ID_MAX));
    assert!(!is_sapling(BLOCK_ID_MAX));
    assert!(!is_flower(BLOCK_ID_MAX));
    assert!(!is_double_plant(BLOCK_ID_MAX));
    assert!(!is_mushroom(BLOCK_ID_MAX));
    assert!(!is_sugar_cane(BLOCK_ID_MAX));
    assert!(!is_cactus(BLOCK_ID_MAX));
    assert!(!is_plant(BLOCK_ID_MAX));
    assert!(!is_door(BLOCK_ID_MAX));
}

#[test]
fn broken_tools_match_bare_hand_speed_drop_and_wear() {
    let broken_items = [
        ITEM_BROKEN_WOODEN_SWORD,
        ITEM_BROKEN_WOODEN_PICKAXE,
        ITEM_BROKEN_WOODEN_SHOVEL,
        ITEM_BROKEN_WOODEN_AXE,
        ITEM_BROKEN_WOODEN_HOE,
        ITEM_BROKEN_STONE_SWORD,
        ITEM_BROKEN_STONE_PICKAXE,
        ITEM_BROKEN_STONE_SHOVEL,
        ITEM_BROKEN_STONE_AXE,
        ITEM_BROKEN_STONE_HOE,
        ITEM_BROKEN_IRON_SWORD,
        ITEM_BROKEN_IRON_PICKAXE,
        ITEM_BROKEN_IRON_SHOVEL,
        ITEM_BROKEN_IRON_AXE,
        ITEM_BROKEN_IRON_HOE,
        ITEM_BROKEN_GOLDEN_SWORD,
        ITEM_BROKEN_GOLDEN_PICKAXE,
        ITEM_BROKEN_GOLDEN_SHOVEL,
        ITEM_BROKEN_GOLDEN_AXE,
        ITEM_BROKEN_GOLDEN_HOE,
        ITEM_BROKEN_DIAMOND_SWORD,
        ITEM_BROKEN_DIAMOND_PICKAXE,
        ITEM_BROKEN_DIAMOND_SHOVEL,
        ITEM_BROKEN_DIAMOND_AXE,
        ITEM_BROKEN_DIAMOND_HOE,
        ITEM_BROKEN_BOW,
        ITEM_BROKEN_SHEARS,
    ];
    let mut sorted_broken = broken_items;
    sorted_broken.sort_unstable();
    let catalog_broken: Vec<u16> = (0..ITEM_ID_MAX).filter_map(broken_item_form).collect();
    assert_eq!(broken_items.len(), 27);
    assert_eq!(catalog_broken.as_slice(), sorted_broken.as_slice());
    for item in broken_items {
        assert!(
            can_destroy_block_in_creative(item),
            "broken item {item} must destroy blocks in creative"
        );
        for block in 0..BLOCK_ID_MAX {
            assert_eq!(
                tool_speed(block, item).to_bits(),
                tool_speed(block, ITEM_NONE).to_bits(),
                "speed mismatch for broken {item} on {block}"
            );
            assert_eq!(
                has_correct_tool_for_drops(block, item),
                has_correct_tool_for_drops(block, ITEM_NONE),
                "harvest mismatch for broken {item} on {block}"
            );
            assert_eq!(mining_tool_wear(block, item), 0);
        }
    }
}

#[test]
fn water_and_airborne_modifiers_preserve_progress_and_match_factor() {
    let slot = HotbarSlot::new(0).unwrap();
    let target = BlockPos::new(1, 64, 1);
    let ground = destroy_progress(1.5, true, destroy_speed(4.0, false, true));
    let water = destroy_progress(1.5, true, destroy_speed(4.0, true, true));
    let air = destroy_progress(1.5, true, destroy_speed(4.0, false, false));
    let both = destroy_progress(1.5, true, destroy_speed(4.0, true, false));
    assert_eq!(water.to_bits(), ((4.0_f32 * 0.2) / 1.5 / 30.0).to_bits());
    assert_eq!(air.to_bits(), ((4.0_f32 / 5.0) / 1.5 / 30.0).to_bits());
    assert_eq!(
        both.to_bits(),
        (((4.0_f32 * 0.2) / 5.0) / 1.5 / 30.0).to_bits()
    );

    let first = match step_mining(
        None,
        0,
        MiningStepInput {
            active: true,
            target: Some((target, 2)),
            tool_slot: slot,
            tool_item: ITEM_STONE_PICKAXE,
            on_ground: true,
            eye_in_water: false,
            mode: MiningMode::Survival,
        },
    ) {
        MiningStepOutcome::InProgress(swing) => swing,
        other => panic!("expected in progress, got {other:?}"),
    };
    let second = match step_mining(
        Some(first),
        0,
        MiningStepInput {
            active: true,
            target: Some((target, 2)),
            tool_slot: slot,
            tool_item: ITEM_STONE_PICKAXE,
            on_ground: false,
            eye_in_water: true,
            mode: MiningMode::Survival,
        },
    ) {
        MiningStepOutcome::InProgress(swing) => swing,
        other => panic!("expected in progress, got {other:?}"),
    };
    assert_eq!(second.progress.to_bits(), (ground + both).to_bits());
    assert_eq!(second.ticks, 2);
}

#[test]
fn slot_switch_resets_and_delay_and_wear_follow_horizon() {
    let slot0 = HotbarSlot::new(0).unwrap();
    let slot1 = HotbarSlot::new(1).unwrap();
    let target = BlockPos::new(1, 64, 1);
    let first = match step_mining(
        None,
        0,
        MiningStepInput {
            active: true,
            target: Some((target, 2)),
            tool_slot: slot0,
            tool_item: ITEM_STONE_PICKAXE,
            on_ground: true,
            eye_in_water: false,
            mode: MiningMode::Survival,
        },
    ) {
        MiningStepOutcome::InProgress(swing) => swing,
        other => panic!("expected in progress, got {other:?}"),
    };
    let switched = match step_mining(
        Some(first),
        0,
        MiningStepInput {
            active: true,
            target: Some((target, 2)),
            tool_slot: slot1,
            tool_item: ITEM_STONE_PICKAXE,
            on_ground: true,
            eye_in_water: false,
            mode: MiningMode::Survival,
        },
    ) {
        MiningStepOutcome::InProgress(swing) => swing,
        other => panic!("expected in progress, got {other:?}"),
    };
    assert_eq!(switched.ticks, 1);

    let instant = step_mining(
        None,
        0,
        MiningStepInput {
            active: true,
            target: Some((target, 71)),
            tool_slot: slot0,
            tool_item: ITEM_STONE_PICKAXE,
            on_ground: true,
            eye_in_water: false,
            mode: MiningMode::Survival,
        },
    );
    assert!(matches!(
        instant,
        MiningStepOutcome::Completed {
            next_destroy_delay: 0,
            ..
        }
    ));
    assert_eq!(mining_tool_wear(71, ITEM_STONE_PICKAXE), 0);
    assert_eq!(mining_tool_wear(37, ITEM_STONE_HOE), 0);
    assert_eq!(mining_tool_wear(85, ITEM_STONE_PICKAXE), 1);
    assert_eq!(mining_tool_wear(3, ITEM_WOODEN_SWORD), 2);
    assert_eq!(mining_tool_wear(19, ITEM_IRON_HOE), 1);

    assert_eq!(
        step_mining(
            None,
            5,
            MiningStepInput {
                active: true,
                target: Some((target, 2)),
                tool_slot: slot0,
                tool_item: ITEM_STONE_PICKAXE,
                on_ground: true,
                eye_in_water: false,
                mode: MiningMode::Survival,
            },
        ),
        MiningStepOutcome::Idle { destroy_delay: 4 }
    );
    assert_eq!(
        step_mining(
            None,
            5,
            MiningStepInput {
                active: false,
                target: Some((target, 2)),
                tool_slot: slot0,
                tool_item: ITEM_STONE_PICKAXE,
                on_ground: true,
                eye_in_water: false,
                mode: MiningMode::Survival,
            },
        ),
        MiningStepOutcome::Idle { destroy_delay: 0 }
    );
}

#[test]
fn axe_speed_table_covers_all_axe_mineable_blocks() {
    let expected = [
        BlockId::Chest,
        BlockId::OakLog,
        BlockId::OakPlanks,
        BlockId::Workbench,
        BlockId::Door,
        BlockId::BirchLog,
        BlockId::SpruceLog,
        BlockId::JungleLog,
        BlockId::AcaciaLog,
        BlockId::BirchPlanks,
        BlockId::SprucePlanks,
        BlockId::JunglePlanks,
        BlockId::AcaciaPlanks,
        BlockId::Pumpkin,
        BlockId::Melon,
        BlockId::OakStairs,
        BlockId::OakSlab,
        BlockId::OakFence,
        BlockId::OakFenceGate,
        BlockId::OakTrapdoor,
        BlockId::Ladder,
        BlockId::Bookshelf,
        BlockId::Campfire,
        BlockId::Barrel,
        BlockId::Composter,
        BlockId::OakSign,
        BlockId::OakWallSign,
        BlockId::JackOLantern,
        BlockId::SoulCampfire,
    ];
    let actual: Vec<BlockId> = BlockId::ALL
        .into_iter()
        .filter(|id| block_mining_spec(id.default_state_id()).preferred_tool == ToolKind::Axe)
        .collect();
    assert_eq!(actual.len(), 29);
    assert_eq!(actual.as_slice(), expected.as_slice());

    let axes = [
        (ITEM_WOODEN_AXE, 2.0_f32),
        (ITEM_STONE_AXE, 4.0_f32),
        (ITEM_IRON_AXE, 6.0_f32),
        (ITEM_DIAMOND_AXE, 8.0_f32),
        (ITEM_GOLDEN_AXE, 12.0_f32),
    ];
    for block_id in expected {
        let block = block_id.default_state_id();
        assert_eq!(tool_speed(block, ITEM_NONE), 1.0);
        for (axe, speed) in axes {
            assert_eq!(
                tool_speed(block, axe),
                speed,
                "axe {axe} speed mismatch on {block_id:?}"
            );
        }
    }
}

#[test]
fn pumpkin_jack_o_lantern_and_melon_get_sword_speedup_and_wear() {
    let swords = [
        ITEM_WOODEN_SWORD,
        ITEM_STONE_SWORD,
        ITEM_IRON_SWORD,
        ITEM_GOLDEN_SWORD,
        ITEM_DIAMOND_SWORD,
    ];
    for block in [PUMPKIN, JACK_O_LANTERN, MELON] {
        for sword in swords {
            assert_eq!(tool_speed(block, sword), 1.5);
            assert_eq!(ticks_to_break(block, sword, false, true), (20, true));
            assert_eq!(mining_tool_wear(block, sword), 2);
        }
    }
}

#[test]
fn shears_instant_break_all_leaves_and_apply_horizon_wear() {
    let slot = HotbarSlot::new(0).unwrap();
    let target = BlockPos::new(1, 64, 1);
    for species in WoodSpecies::ALL {
        let leaves = species.leaves_block().default_state_id();
        assert_eq!(tool_speed(leaves, ITEM_SHEARS), 15.0);
        assert_eq!(mining_tool_wear(leaves, ITEM_SHEARS), 1);
        let outcome = step_mining(
            None,
            0,
            MiningStepInput {
                active: true,
                target: Some((target, leaves)),
                tool_slot: slot,
                tool_item: ITEM_SHEARS,
                on_ground: true,
                eye_in_water: false,
                mode: MiningMode::Survival,
            },
        );
        match outcome {
            MiningStepOutcome::Completed {
                swing,
                next_destroy_delay,
            } => {
                assert_eq!(swing.ticks, 1);
                assert!(swing.harvestable);
                assert_eq!(next_destroy_delay, 0);
            }
            other => panic!("expected 1-tick shear completion on {species:?}, got {other:?}"),
        }
    }

    for worn in [
        SHORT_GRASS,
        FERN,
        TALL_GRASS_LOWER,
        LARGE_FERN_LOWER,
        LEAVES,
        WHITE_WOOL,
        SAPLING,
    ] {
        assert_eq!(
            mining_tool_wear(worn, ITEM_SHEARS),
            1,
            "expected shears wear 1 on block {worn}"
        );
    }
    for unworn in [
        FIRE,
        SOUL_FIRE,
        AIR,
        BEDROCK,
        BARRIER,
        WATER_SOURCE,
        LAVA_SOURCE,
    ] {
        assert_eq!(
            mining_tool_wear(unworn, ITEM_SHEARS),
            0,
            "expected shears wear 0 on block {unworn}"
        );
    }
}

#[test]
fn material_tier_gating_matrix_matches_horizon() {
    let pickaxes = [
        ITEM_NONE,
        ITEM_WOODEN_PICKAXE,
        ITEM_GOLDEN_PICKAXE,
        ITEM_STONE_PICKAXE,
        ITEM_IRON_PICKAXE,
        ITEM_DIAMOND_PICKAXE,
    ];
    let pickaxe_rows: &[(&[u16], [bool; 6])] = &[
        (
            &[
                STONE,
                COBBLESTONE,
                COAL_ORE,
                FURNACE,
                NETHERRACK,
                REDSTONE_BLOCK,
                STONE_BRICK,
                DEEPSLATE,
                SANDSTONE,
                COAL_BLOCK,
                ENCHANTING_TABLE,
                ANVIL,
                MAGMA_BLOCK,
            ],
            [false, true, true, true, true, true],
        ),
        (
            &[
                IRON_ORE,
                IRON_BLOCK,
                COPPER_ORE,
                COPPER_BLOCK,
                LAPIS_ORE,
                LAPIS_BLOCK,
                DEEPSLATE_IRON_ORE,
                DEEPSLATE_COPPER_ORE,
                DEEPSLATE_LAPIS_ORE,
            ],
            [false, false, false, true, true, true],
        ),
        (
            &[
                GOLD_ORE,
                GOLD_BLOCK,
                REDSTONE_ORE,
                DIAMOND_ORE,
                DIAMOND_BLOCK,
                DEEPSLATE_GOLD_ORE,
                DEEPSLATE_REDSTONE_ORE,
                DEEPSLATE_DIAMOND_ORE,
            ],
            [false, false, false, false, true, true],
        ),
        (
            &[OBSIDIAN, CRYING_OBSIDIAN],
            [false, false, false, false, false, true],
        ),
    ];
    for (blocks, expected) in pickaxe_rows {
        for &block in *blocks {
            assert_eq!(tool_speed(block, ITEM_GOLDEN_PICKAXE), 12.0);
            for (tool, expect) in pickaxes.into_iter().zip(*expected) {
                assert_eq!(
                    has_correct_tool_for_drops(block, tool),
                    expect,
                    "tier gating mismatch block {block} tool {tool}"
                );
            }
        }
    }

    for wrong_tool in [
        ITEM_DIAMOND_SHOVEL,
        ITEM_DIAMOND_AXE,
        ITEM_DIAMOND_HOE,
        ITEM_SHEARS,
        ITEM_DIAMOND_SWORD,
    ] {
        assert!(!has_correct_tool_for_drops(STONE, wrong_tool));
    }

    let shovels = [
        (ITEM_WOODEN_SHOVEL, 2.0_f32),
        (ITEM_GOLDEN_SHOVEL, 12.0_f32),
        (ITEM_STONE_SHOVEL, 4.0_f32),
        (ITEM_IRON_SHOVEL, 6.0_f32),
        (ITEM_DIAMOND_SHOVEL, 8.0_f32),
    ];
    for block in [SNOW_BLOCK, SNOW_LAYER_1] {
        assert!(!has_correct_tool_for_drops(block, ITEM_NONE));
        assert!(!has_correct_tool_for_drops(block, ITEM_DIAMOND_PICKAXE));
        for (shovel, speed) in shovels {
            assert!(has_correct_tool_for_drops(block, shovel));
            assert_eq!(tool_speed(block, shovel), speed);
        }
    }
}

#[test]
fn creative_mode_instant_breaks_and_enforces_sword_veto() {
    let slot = HotbarSlot::new(0).unwrap();
    let target = BlockPos::new(2, 64, 3);
    for block in [STONE, OBSIDIAN, BEDROCK, BARRIER, TORCH_STANDING] {
        for (on_ground, eye_in_water) in [(true, false), (false, true)] {
            let outcome = step_mining(
                None,
                0,
                MiningStepInput {
                    active: true,
                    target: Some((target, block)),
                    tool_slot: slot,
                    tool_item: ITEM_NONE,
                    on_ground,
                    eye_in_water,
                    mode: MiningMode::Creative,
                },
            );
            assert_eq!(
                outcome,
                MiningStepOutcome::Completed {
                    swing: MiningSwing {
                        key: MiningKey {
                            target,
                            block,
                            tool_slot: slot,
                            tool_item: ITEM_NONE,
                        },
                        progress: 1.0,
                        last_delta: 1.0,
                        harvestable: false,
                        ticks: 1,
                    },
                    next_destroy_delay: MINING_DESTROY_DELAY,
                }
            );
        }
        assert!(is_creative_breakable(block));
        assert!(can_mine_block(block, ITEM_NONE, MiningMode::Creative));
    }

    for unbreakable in [AIR, WATER_SOURCE, LAVA_SOURCE, BLOCK_ID_MAX] {
        assert!(!is_creative_breakable(unbreakable));
        assert!(!can_mine_block(
            unbreakable,
            ITEM_NONE,
            MiningMode::Creative
        ));
        assert!(!can_mine_block(
            unbreakable,
            ITEM_NONE,
            MiningMode::Survival
        ));
        assert_eq!(
            step_mining(
                None,
                0,
                MiningStepInput {
                    active: true,
                    target: Some((target, unbreakable)),
                    tool_slot: slot,
                    tool_item: ITEM_NONE,
                    on_ground: true,
                    eye_in_water: false,
                    mode: MiningMode::Creative,
                },
            ),
            MiningStepOutcome::Idle { destroy_delay: 0 }
        );
    }

    for sword in [
        ITEM_WOODEN_SWORD,
        ITEM_STONE_SWORD,
        ITEM_IRON_SWORD,
        ITEM_GOLDEN_SWORD,
        ITEM_DIAMOND_SWORD,
    ] {
        assert!(!can_destroy_block_in_creative(sword));
        assert!(!can_destroy_block(sword, MiningMode::Creative));
        assert!(can_destroy_block(sword, MiningMode::Survival));
        assert!(!can_mine_block(STONE, sword, MiningMode::Creative));
        assert!(can_mine_block(STONE, sword, MiningMode::Survival));
        assert!(!can_mine_block(BEDROCK, sword, MiningMode::Survival));
        assert_eq!(
            step_mining(
                None,
                0,
                MiningStepInput {
                    active: true,
                    target: Some((target, STONE)),
                    tool_slot: slot,
                    tool_item: sword,
                    on_ground: true,
                    eye_in_water: false,
                    mode: MiningMode::Creative,
                },
            ),
            MiningStepOutcome::Idle { destroy_delay: 0 }
        );
    }

    for broken_sword in [
        ITEM_BROKEN_WOODEN_SWORD,
        ITEM_BROKEN_STONE_SWORD,
        ITEM_BROKEN_IRON_SWORD,
        ITEM_BROKEN_GOLDEN_SWORD,
        ITEM_BROKEN_DIAMOND_SWORD,
    ] {
        assert!(can_destroy_block_in_creative(broken_sword));
        assert!(can_mine_block(BEDROCK, broken_sword, MiningMode::Creative));
        assert!(!can_mine_block(BEDROCK, broken_sword, MiningMode::Survival));
        assert!(matches!(
            step_mining(
                None,
                0,
                MiningStepInput {
                    active: true,
                    target: Some((target, BEDROCK)),
                    tool_slot: slot,
                    tool_item: broken_sword,
                    on_ground: true,
                    eye_in_water: false,
                    mode: MiningMode::Creative,
                },
            ),
            MiningStepOutcome::Completed {
                next_destroy_delay: MINING_DESTROY_DELAY,
                ..
            }
        ));
    }
}

#[test]
fn apple_composts_at_65_percent() {
    assert_eq!(compost_chance_percent(crate::items::ITEM_APPLE), Some(65));
}
