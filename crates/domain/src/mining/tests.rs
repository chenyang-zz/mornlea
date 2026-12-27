use super::*;
use crate::blocks::{
    BLOCK_ID_MAX, BlockId, COBBLED_DEEPSLATE, COBBLESTONE, COPPER_ORE, DEEPSLATE,
    DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE,
    DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, GOLD_ORE,
    LAPIS_ORE, LAVA_SOURCE, REDSTONE_ORE, STONE, state_of,
};
use crate::items::*;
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
fn starter_stone_and_cobblestone_allow_bare_hand_harvest() {
    for (block, formula_ticks, loop_ticks) in [(STONE, 45, 45), (COBBLESTONE, 60, 61)] {
        let spec = block_mining_spec(block);
        let harvestable = has_correct_tool_for_drops(block, ITEM_NONE);
        let delta = destroy_progress(
            spec.hardness,
            harvestable,
            destroy_speed(tool_speed(block, ITEM_NONE), false, true),
        );
        assert_eq!(
            ((1.0_f32 / delta).ceil() as u32, harvestable),
            (formula_ticks, true)
        );
        assert_eq!(
            ticks_to_break(block, ITEM_NONE, false, true),
            (loop_ticks, true)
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
    for unbreakable in [0, 1, 5, 27, 34, LAVA_SOURCE, BLOCK_ID_MAX] {
        assert!(block_mining_spec(unbreakable).hardness < 0.0);
        assert!(!has_correct_tool_for_drops(unbreakable, ITEM_NONE));
        assert!(!has_correct_tool_for_drops(unbreakable, ITEM_IRON_PICKAXE));
    }
    assert!(is_fluid(LAVA_SOURCE));
    assert!(!is_fluid(BLOCK_ID_MAX));
}

#[test]
fn extended_block_states_inherit_block_id_mining_specs_and_predicates() {
    for id in 105..BLOCK_ID_MAX {
        let state = state_of(id).expect("extended state id must be registered");
        let block = state.block();
        assert_eq!(
            block_mining_spec(id),
            block_mining_spec(block.default_state_id()),
            "mining spec drift for extended state {id} ({block:?})"
        );
        assert_eq!(is_oak_log(id), block == BlockId::OakLog);
        assert_eq!(is_furnace(id), block == BlockId::Furnace);
        assert_eq!(is_chest(id), block == BlockId::Chest);
        assert_eq!(is_leaves(id), block == BlockId::Leaves);
        assert_eq!(is_door(id), block == BlockId::Door);
    }
    assert!(!is_oak_log(BLOCK_ID_MAX));
    assert!(!is_furnace(BLOCK_ID_MAX));
    assert!(!is_chest(BLOCK_ID_MAX));
    assert!(!is_leaves(BLOCK_ID_MAX));
    assert!(!is_door(BLOCK_ID_MAX));
}

#[test]
fn broken_tools_match_bare_hand_speed_drop_and_wear() {
    let broken_items = [
        ITEM_BROKEN_STONE_PICKAXE,
        ITEM_BROKEN_IRON_PICKAXE,
        ITEM_BROKEN_STONE_HOE,
        ITEM_BROKEN_IRON_HOE,
        ITEM_BROKEN_WOODEN_SWORD,
        ITEM_BROKEN_STONE_SWORD,
        ITEM_BROKEN_IRON_SWORD,
        ITEM_BROKEN_BOW,
        ITEM_BROKEN_STONE_SHOVEL,
        ITEM_BROKEN_IRON_SHOVEL,
        ITEM_BROKEN_SHEARS,
    ];
    for item in broken_items {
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
            },
        ),
        MiningStepOutcome::Idle { destroy_delay: 0 }
    );
}
