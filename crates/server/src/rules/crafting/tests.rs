use super::*;
use crate::contracts::InventoryRecord;
use domain::CraftingSize;
use domain::items::ITEM_WHITE_WOOL;

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        components: None,
        item,
        count,
        durability: 0,
    }
}

#[test]
fn repack_all_credits_nine_cells_and_restores_personal() {
    let mut before = InventoryRecord::empty();
    before.crafting_size = CraftingSize::Workbench;
    before.slots[0] = stack(35, 60);
    before.crafting[0] = stack(35, 10);
    before.crafting[4] = stack(37, 5);
    before.crafting[8] = stack(35, 1);
    let after = repack_all(before).expect("roomy pack must absorb the grid");
    assert_eq!(after.crafting_size, CraftingSize::Personal);
    assert_eq!(after.crafting, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);
    assert_eq!(after.slots[0], stack(35, 64));
    assert_eq!(after.slots[1], stack(35, 7));
    assert_eq!(after.slots[2], stack(37, 5));
}

#[test]
fn repack_all_refuses_whole_when_pack_is_full() {
    let mut before = InventoryRecord::empty();
    before.crafting_size = CraftingSize::Workbench;
    before.slots = std::array::from_fn(|_| stack(1, 64));
    before.crafting[3] = stack(1, 1);
    assert!(repack_all(before).is_none());
}

#[test]
fn repack_all_empty_grid_only_resets_size() {
    let mut before = InventoryRecord::empty();
    before.crafting_size = CraftingSize::Workbench;
    before.slots[9] = stack(35, 3);
    let after = repack_all(before).expect("empty grid always repacks");
    assert_eq!(after.crafting_size, CraftingSize::Personal);
    assert_eq!(after.slots[9], stack(35, 3));
}
fn patch_authority() -> crate::state::AuthorityState {
    crate::state::AuthorityState::try_new(
        crate::contracts::ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

#[test]
fn crafting_patch_stale_preimage_remains_hard() {
    let mut authority = patch_authority();
    let mut context = TickContext::harness(&mut authority, crate::contracts::TickBudget::full());
    let actor = ActorKey::Player(SessionKey::from_raw(1).unwrap());
    let before = InventoryRecord::empty();
    let current = before
        .clone()
        .with_selected(domain::HotbarSlot::new(2).unwrap());
    let after = before
        .clone()
        .with_selected(domain::HotbarSlot::new(1).unwrap());
    context.preload_inventory(actor, current.clone());
    assert_eq!(
        stage_patch(&mut context, actor, before.clone(), after.clone()),
        Err(ServerError::Internal {
            invariant: "crafting staging"
        })
    );
    assert_eq!(context.read().inventory(actor), Some(&current));
    assert!(context.events().is_empty());
}

#[test]
fn crafting_patch_non_owner_remains_hard() {
    let mut authority = patch_authority();
    let mut context = TickContext::harness(&mut authority, crate::contracts::TickBudget::full());
    let actor = ActorKey::Hostile(domain::HostileId::try_new(1).unwrap());
    let before = InventoryRecord::empty();
    let after = before
        .clone()
        .with_selected(domain::HotbarSlot::new(1).unwrap());
    assert_eq!(
        stage_patch(&mut context, actor, before, after),
        Err(ServerError::Internal {
            invariant: "crafting patch"
        })
    );
    assert!(context.events().is_empty());
}
#[test]
fn bench_stale_compound_remains_hard() {
    let mut authority = patch_authority();
    let mut context = TickContext::harness(&mut authority, crate::contracts::TickBudget::full());
    let session = SessionKey::from_raw(1).unwrap();
    let actor = ActorKey::Player(session);
    let before = InventoryRecord::empty();
    let current = before
        .clone()
        .with_selected(domain::HotbarSlot::new(2).unwrap());
    let after = before
        .clone()
        .with_selected(domain::HotbarSlot::new(1).unwrap());
    context.preload_inventory(actor, current.clone());
    let result = stage_bench_effects(
        &mut context,
        vec![
            RuleEffect::Inventory(InventoryPatch::try_new(actor, before, after).unwrap()),
            RuleEffect::Viewer {
                session,
                view: None,
            },
        ],
    );
    assert_eq!(
        result,
        Err(ServerError::Internal {
            invariant: "bench staging"
        })
    );
    assert_eq!(context.read().inventory(actor), Some(&current));
    assert!(context.read().viewer(session).is_none());
    assert!(context.events().is_empty());
}

#[test]
fn survival_recipes_cover_bonemeal_iron_unpack_and_stone_variants() {
    let mut grid = [ItemStack::EMPTY; CRAFTING_GRID_SLOTS];
    grid[0] = stack(ITEM_BONE, 1);
    assert_eq!(
        match_grid_any(2, &grid).map(|m| m.output()),
        Some(stack(ITEM_BONE_MEAL, 3))
    );

    grid[0] = stack(ITEM_IRON_BLOCK, 1);
    assert_eq!(
        match_grid_any(2, &grid).map(|m| m.output()),
        Some(stack(ITEM_IRON_INGOT, 9))
    );

    let stone_pick = [
        stack(ITEM_STONE, 1),
        stack(ITEM_STONE, 1),
        stack(ITEM_STONE, 1),
        ItemStack::default(),
        stack(ITEM_STICK, 1),
        ItemStack::default(),
        ItemStack::default(),
        stack(ITEM_STICK, 1),
        ItemStack::default(),
    ];
    assert_eq!(
        match_grid_any(3, &stone_pick).map(|m| m.output()),
        Some(ItemStack {
            components: None,
            item: ITEM_STONE_PICKAXE,
            count: 1,
            durability: 131,
        })
    );

    let stone_hoe_mirrored = [
        stack(ITEM_STONE, 1),
        stack(ITEM_STONE, 1),
        ItemStack::default(),
        stack(ITEM_STICK, 1),
        ItemStack::default(),
        ItemStack::default(),
        stack(ITEM_STICK, 1),
        ItemStack::default(),
        ItemStack::default(),
    ];
    assert_eq!(
        match_grid_any(3, &stone_hoe_mirrored).map(|m| m.output()),
        Some(ItemStack {
            components: None,
            item: ITEM_STONE_HOE,
            count: 1,
            durability: 131,
        })
    );

    let stone_sword = [
        stack(ITEM_STONE, 1),
        ItemStack::default(),
        ItemStack::default(),
        stack(ITEM_STONE, 1),
        ItemStack::default(),
        ItemStack::default(),
        stack(ITEM_STICK, 1),
        ItemStack::default(),
        ItemStack::default(),
    ];
    assert_eq!(
        match_grid_any(3, &stone_sword).map(|m| m.output()),
        Some(ItemStack {
            components: None,
            item: ITEM_STONE_SWORD,
            count: 1,
            durability: 131,
        })
    );

    let stone_furnace = [
        stack(ITEM_STONE, 1),
        stack(ITEM_STONE, 1),
        stack(ITEM_STONE, 1),
        stack(ITEM_STONE, 1),
        ItemStack::default(),
        stack(ITEM_STONE, 1),
        stack(ITEM_STONE, 1),
        stack(ITEM_STONE, 1),
        stack(ITEM_STONE, 1),
    ];
    assert_eq!(
        match_grid_any(3, &stone_furnace).map(|m| m.output()),
        Some(stack(ITEM_FURNACE, 1))
    );
}

#[test]
fn wool_bed_crafts_in_adjacent_workbench_rows_and_rejects_personal_grid() {
    let top_rows = [
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_OAK_PLANKS, 1),
        stack(ITEM_OAK_PLANKS, 1),
        stack(ITEM_OAK_PLANKS, 1),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
    ];
    let (consumed_top, output_top) =
        consume_grid_any(3, &top_rows).expect("rows 0-1 wool over planks crafts a bed");
    assert_eq!(output_top, stack(ITEM_BED, 1));
    assert_eq!(consumed_top, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);

    let bottom_rows = [
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_OAK_PLANKS, 1),
        stack(ITEM_OAK_PLANKS, 1),
        stack(ITEM_OAK_PLANKS, 1),
    ];
    let (consumed_bottom, output_bottom) =
        consume_grid_any(3, &bottom_rows).expect("rows 1-2 wool over planks crafts a bed");
    assert_eq!(output_bottom, stack(ITEM_BED, 1));
    assert_eq!(consumed_bottom, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);

    let personal_grid = [
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_OAK_PLANKS, 1),
        stack(ITEM_OAK_PLANKS, 1),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
    ];
    assert!(match_grid_any(2, &personal_grid).is_none());
    assert!(match_grid_any(2, &top_rows).is_none());

    let wheat_bed = [
        stack(ITEM_WHEAT, 1),
        stack(ITEM_WHEAT, 1),
        stack(ITEM_WHEAT, 1),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
        stack(ITEM_OAK_PLANKS, 1),
        stack(ITEM_OAK_PLANKS, 1),
        stack(ITEM_OAK_PLANKS, 1),
    ];
    assert_eq!(
        match_grid_any(3, &wheat_bed).map(|m| m.output()),
        Some(stack(ITEM_BED, 1))
    );
}

#[test]
fn bow_crafts_in_standard_and_mirrored_workbench_grid_and_rejects_personal_grid() {
    let expected_bow = ItemStack {
        components: None,
        item: ITEM_BOW,
        count: 1,
        durability: 384,
    };

    let standard = [
        ItemStack::default(),
        stack(ITEM_STICK, 1),
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_STICK, 1),
        ItemStack::default(),
        stack(ITEM_WHITE_WOOL, 1),
        ItemStack::default(),
        stack(ITEM_STICK, 1),
        stack(ITEM_WHITE_WOOL, 1),
    ];
    let (consumed_standard, output_standard) =
        consume_grid_any(3, &standard).expect("standard 3x3 arc crafts a bow");
    assert_eq!(output_standard, expected_bow);
    assert_eq!(consumed_standard, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);

    let mirrored = [
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_STICK, 1),
        ItemStack::default(),
        stack(ITEM_WHITE_WOOL, 1),
        ItemStack::default(),
        stack(ITEM_STICK, 1),
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_STICK, 1),
        ItemStack::default(),
    ];
    let (consumed_mirrored, output_mirrored) =
        consume_grid_any(3, &mirrored).expect("mirrored 3x3 arc crafts a bow");
    assert_eq!(output_mirrored, expected_bow);
    assert_eq!(consumed_mirrored, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);

    let personal_grid = [
        stack(ITEM_STICK, 1),
        stack(ITEM_WHITE_WOOL, 1),
        stack(ITEM_STICK, 1),
        stack(ITEM_WHITE_WOOL, 1),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
    ];
    assert!(match_grid_any(2, &personal_grid).is_none());
    assert!(match_grid_any(2, &standard).is_none());
    assert!(match_grid_any(2, &mirrored).is_none());
}

#[test]
fn shovels_and_shears_craft_in_expected_grids() {
    let shovels = [
        (ITEM_COBBLESTONE, ITEM_STONE_SHOVEL, 131),
        (ITEM_STONE, ITEM_STONE_SHOVEL, 131),
        (ITEM_IRON_INGOT, ITEM_IRON_SHOVEL, 250),
    ];
    for (head, item, durability) in shovels {
        let grid = [
            stack(head, 1),
            ItemStack::default(),
            ItemStack::default(),
            stack(ITEM_STICK, 1),
            ItemStack::default(),
            ItemStack::default(),
            stack(ITEM_STICK, 1),
            ItemStack::default(),
            ItemStack::default(),
        ];
        assert!(match_grid_any(2, &grid).is_none());
        let (consumed, output) = consume_grid_any(3, &grid).expect("1x3 shovel crafts in 3x3");
        assert_eq!(
            output,
            ItemStack {
                components: None,
                item,
                count: 1,
                durability,
            }
        );
        assert_eq!(consumed, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);
    }

    let expected_shears = ItemStack {
        components: None,
        item: ITEM_SHEARS,
        count: 1,
        durability: 238,
    };
    let shears_patterns = [
        [
            ItemStack::default(),
            stack(ITEM_IRON_INGOT, 1),
            stack(ITEM_IRON_INGOT, 1),
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
        ],
        [
            stack(ITEM_IRON_INGOT, 1),
            ItemStack::default(),
            ItemStack::default(),
            stack(ITEM_IRON_INGOT, 1),
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
        ],
    ];
    for (idx, pattern) in shears_patterns.into_iter().enumerate() {
        let (consumed_2x2, output_2x2) =
            consume_grid_any(2, &pattern).expect("shears diagonal crafts in 2x2");
        assert_eq!(output_2x2, expected_shears, "pattern {idx} in 2x2");
        assert_eq!(consumed_2x2, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);

        let workbench_grid = [
            pattern[0].clone(),
            pattern[1].clone(),
            ItemStack::EMPTY,
            pattern[2].clone(),
            pattern[3].clone(),
            ItemStack::EMPTY,
            ItemStack::EMPTY,
            ItemStack::EMPTY,
            ItemStack::EMPTY,
        ];
        let (consumed_3x3, output_3x3) =
            consume_grid_any(3, &workbench_grid).expect("shears diagonal crafts in 3x3");
        assert_eq!(output_3x3, expected_shears, "pattern {idx} in 3x3");
        assert_eq!(consumed_3x3, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);
    }
}

#[test]
fn arrow_crafts_from_flint_stick_feather_in_workbench_and_rejects_gravel_recipe() {
    use domain::items::ITEM_GRAVEL;

    let flint_arrow = [
        stack(ITEM_FLINT, 1),
        ItemStack::default(),
        ItemStack::default(),
        stack(ITEM_STICK, 1),
        ItemStack::default(),
        ItemStack::default(),
        stack(ITEM_FEATHER, 1),
        ItemStack::default(),
        ItemStack::default(),
    ];
    let (consumed, output) =
        consume_grid_any(3, &flint_arrow).expect("flint + stick + feather crafts 4 arrows");
    assert_eq!(output, stack(ITEM_ARROW, 4));
    assert_eq!(consumed, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);
    assert!(
        match_grid_any(2, &flint_arrow).is_none(),
        "1x3 arrow recipe requires workbench"
    );

    let legacy_gravel_arrow = [
        stack(ITEM_GRAVEL, 1),
        ItemStack::default(),
        ItemStack::default(),
        stack(ITEM_STICK, 1),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
    ];
    assert!(
        match_grid_any(3, &legacy_gravel_arrow).is_none(),
        "legacy gravel+stick arrow recipe is removed"
    );
    assert!(match_grid_any(2, &legacy_gravel_arrow).is_none());
}

#[test]
fn anvil_and_white_concrete_powder_recipes_craft_in_workbench() {
    use domain::items::{ITEM_ANVIL, ITEM_GRAVEL, ITEM_SAND, ITEM_WHITE_CONCRETE_POWDER};

    let anvil_grid = [
        stack(ITEM_IRON_BLOCK, 1),
        stack(ITEM_IRON_BLOCK, 1),
        stack(ITEM_IRON_BLOCK, 1),
        ItemStack::default(),
        stack(ITEM_IRON_INGOT, 1),
        ItemStack::default(),
        stack(ITEM_IRON_INGOT, 1),
        stack(ITEM_IRON_INGOT, 1),
        stack(ITEM_IRON_INGOT, 1),
    ];
    assert!(match_grid_any(2, &anvil_grid).is_none());
    let (consumed_anvil, out_anvil) =
        consume_grid_any(3, &anvil_grid).expect("3 iron blocks + 4 iron ingots craft 1 anvil");
    assert_eq!(out_anvil, stack(ITEM_ANVIL, 1));
    assert_eq!(consumed_anvil, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);

    let powder_canonical = [
        stack(ITEM_BONE_MEAL, 1),
        stack(ITEM_SAND, 1),
        stack(ITEM_SAND, 1),
        stack(ITEM_SAND, 1),
        stack(ITEM_SAND, 1),
        stack(ITEM_GRAVEL, 1),
        stack(ITEM_GRAVEL, 1),
        stack(ITEM_GRAVEL, 1),
        stack(ITEM_GRAVEL, 1),
    ];
    assert!(match_grid_any(2, &powder_canonical).is_none());
    let (consumed_powder, out_powder) =
        consume_grid_any(3, &powder_canonical).expect("1 bone meal + 4 sand + 4 gravel");
    assert_eq!(out_powder, stack(ITEM_WHITE_CONCRETE_POWDER, 8));
    assert_eq!(consumed_powder, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);

    let powder_reordered = [
        stack(ITEM_GRAVEL, 2),
        stack(ITEM_SAND, 1),
        stack(ITEM_GRAVEL, 1),
        stack(ITEM_SAND, 1),
        stack(ITEM_BONE_MEAL, 1),
        stack(ITEM_SAND, 1),
        stack(ITEM_GRAVEL, 1),
        stack(ITEM_SAND, 1),
        stack(ITEM_GRAVEL, 1),
    ];
    let (consumed_reordered, out_reordered) = consume_grid_any(3, &powder_reordered)
        .expect("shapeless concrete powder works in any order");
    assert_eq!(out_reordered, stack(ITEM_WHITE_CONCRETE_POWDER, 8));
    assert_eq!(consumed_reordered[0], stack(ITEM_GRAVEL, 1));
    assert_eq!(consumed_reordered[4], ItemStack::default());
}

#[test]
fn tnt_crafts_from_gunpowder_and_sand_or_red_sand_in_workbench() {
    use domain::items::{ITEM_GUNPOWDER, ITEM_RED_SAND, ITEM_SAND, ITEM_TNT};

    for sands in [
        [ITEM_SAND; 4],
        [ITEM_RED_SAND; 4],
        [ITEM_SAND, ITEM_RED_SAND, ITEM_RED_SAND, ITEM_SAND],
    ] {
        let grid = [
            stack(ITEM_GUNPOWDER, 1),
            stack(sands[0], 1),
            stack(ITEM_GUNPOWDER, 1),
            stack(sands[1], 1),
            stack(ITEM_GUNPOWDER, 1),
            stack(sands[2], 1),
            stack(ITEM_GUNPOWDER, 1),
            stack(sands[3], 1),
            stack(ITEM_GUNPOWDER, 1),
        ];
        assert!(match_grid_any(2, &grid).is_none());
        let (consumed, output) = consume_grid_any(3, &grid).expect("tnt recipe crafts in 3x3");
        assert_eq!(output, stack(ITEM_TNT, 1));
        assert_eq!(consumed, [ItemStack::EMPTY; CRAFTING_GRID_SLOTS]);
    }
}
