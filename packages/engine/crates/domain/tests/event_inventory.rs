use domain::{
    ChestState, ChestStateParts, ChunkPos, ContainerClosed, ContainerKind, ContainerRef,
    CraftingSize, CraftingState, CraftingStateParts, DomainError, FurnaceState, FurnaceStateParts,
    HotbarSlot, InventoryState, InventoryStateParts, ItemStack, is_smelting_product,
    smelting_output,
};

const HOTBAR_SLOTS: usize = 9;

const BACKPACK_SLOTS: usize = 27;

const CRAFTING_GRID_SLOTS: usize = 9;

fn empty_inventory() -> InventoryStateParts {
    InventoryStateParts {
        selected: HotbarSlot::new(8).expect("the last hotbar slot is selectable"),
        hotbar: [ItemStack::EMPTY; HOTBAR_SLOTS],
        backpack: [ItemStack::EMPTY; BACKPACK_SLOTS],
        armor: [ItemStack::EMPTY; domain::items::ARMOR_SLOTS],
        carried: ItemStack::EMPTY,
    }
}

fn furnace_ref() -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(2, -3), ContainerKind::Furnace, 31, 9)
        .expect("slot 31 and a nonzero generation are a legal furnace reference")
}

fn chest_ref() -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(-4, 5), ContainerKind::Chest, 15, 4)
        .expect("slot 15 and a nonzero generation are a legal chest reference")
}

fn seed_furnace() -> FurnaceStateParts {
    FurnaceStateParts {
        container: furnace_ref(),
        input: ItemStack::try_new(6, 1, 0).expect("raw iron is a registered smelting input"),
        fuel: ItemStack::try_new(5, 1, 0).expect("coal is the registered furnace fuel"),
        output: ItemStack::try_new(7, 1, 0).expect("an iron ingot is a registered product"),
        progress_ticks: 199,
        burn_ticks: 1600,
        burn_total: 1600,
    }
}

fn empty_crafting(size: CraftingSize) -> CraftingStateParts {
    CraftingStateParts {
        size,
        slots: [ItemStack::EMPTY; CRAFTING_GRID_SLOTS],
        output: ItemStack::EMPTY,
    }
}

#[test]
fn event_inventory_state_all_empty_with_selected_eight_is_admitted() {
    let state = InventoryState::try_new(empty_inventory()).unwrap();

    assert_eq!(state.selected().get(), 8);
    assert_eq!(state.hotbar().len(), HOTBAR_SLOTS);
    assert_eq!(state.backpack().len(), BACKPACK_SLOTS);
    assert!(
        state
            .hotbar()
            .iter()
            .all(|stack| *stack == ItemStack::EMPTY)
    );
    assert!(
        state
            .backpack()
            .iter()
            .all(|stack| *stack == ItemStack::EMPTY)
    );
}

#[test]
fn event_inventory_state_keeps_the_selected_slot_and_every_stack() {
    let mut parts = empty_inventory();
    parts.selected = HotbarSlot::new(0).expect("the first hotbar slot is selectable");
    parts.hotbar[0] = ItemStack::try_new(1, 64, 0).expect("a full stone stack is valid");
    parts.hotbar[8] = ItemStack::try_new(5, 1, 0).expect("coal is valid");
    parts.backpack[26] = ItemStack::try_new(7, 1, 0).expect("an iron ingot is valid");

    let state = InventoryState::try_new(parts).unwrap();

    assert_eq!(state.selected().get(), 0);
    assert_eq!(state.hotbar()[0], ItemStack::try_new(1, 64, 0).unwrap());
    assert_eq!(state.hotbar()[8], ItemStack::try_new(5, 1, 0).unwrap());
    assert_eq!(state.backpack()[26], ItemStack::try_new(7, 1, 0).unwrap());
    assert_eq!(state.backpack()[0], ItemStack::EMPTY);
}

#[test]
fn event_inventory_crafting_personal_grid_rejects_residue_beyond_its_own_slots() {
    for slot in [4, 8] {
        let mut parts = empty_crafting(CraftingSize::Personal);
        parts.slots[slot] = ItemStack::try_new(1, 1, 0).expect("a stone stack is valid");
        assert_eq!(
            CraftingState::try_new(parts),
            Err(DomainError::InvalidCraftingResidue),
            "personal slot {slot} is beyond the 2x2 grid"
        );
    }

    let mut parts = empty_crafting(CraftingSize::Personal);
    parts.slots[3] = ItemStack::try_new(1, 1, 0).expect("a stone stack is valid");
    parts.output = ItemStack::try_new(7, 1, 0).expect("an iron ingot is valid");
    let state =
        CraftingState::try_new(parts).expect("a personal grid inside its own slots is admitted");
    assert_eq!(state.size(), CraftingSize::Personal);
    assert_eq!(state.slots()[3], ItemStack::try_new(1, 1, 0).unwrap());
    assert_eq!(state.output(), ItemStack::try_new(7, 1, 0).unwrap());
}

#[test]
fn event_inventory_crafting_workbench_allows_slot_eight() {
    let mut parts = empty_crafting(CraftingSize::Workbench);
    parts.slots[8] = ItemStack::try_new(1, 1, 0).expect("a stone stack is valid");

    let state = CraftingState::try_new(parts).expect("a workbench grid fills every slot");

    assert_eq!(state.size(), CraftingSize::Workbench);
    assert_eq!(state.slots().len(), CRAFTING_GRID_SLOTS);
    assert_eq!(state.slots()[8], ItemStack::try_new(1, 1, 0).unwrap());
}

#[test]
fn event_inventory_furnace_seed_is_admitted_and_keeps_every_field() {
    let state = FurnaceState::try_new(seed_furnace()).expect("the seed furnace is publishable");

    assert_eq!(state.container(), furnace_ref());
    assert_eq!(state.input(), ItemStack::try_new(6, 1, 0).unwrap());
    assert_eq!(state.fuel(), ItemStack::try_new(5, 1, 0).unwrap());
    assert_eq!(state.output(), ItemStack::try_new(7, 1, 0).unwrap());
    assert_eq!(state.progress_ticks(), 199);
    assert_eq!(state.burn_ticks(), 1600);

    let mut idle = seed_furnace();
    idle.input = ItemStack::EMPTY;
    idle.fuel = ItemStack::EMPTY;
    idle.output = ItemStack::EMPTY;
    idle.progress_ticks = 0;
    idle.burn_ticks = 0;
    idle.burn_total = 0;
    assert!(FurnaceState::try_new(idle).is_ok());
}

#[test]
fn event_inventory_furnace_accepts_every_smelting_input() {
    for input in [6u16, 18, 27, 53, 16, 1] {
        let mut parts = seed_furnace();
        parts.input = ItemStack::try_new(input, 1, 0).expect("a registered item");
        assert!(
            FurnaceState::try_new(parts).is_ok(),
            "furnace input {input} must be admitted"
        );
    }
}

#[test]
fn event_inventory_furnace_accepts_every_smelting_product() {
    for output in [1u16, 7, 17, 23, 24, 54] {
        let mut parts = seed_furnace();
        parts.output = ItemStack::try_new(output, 1, 0).expect("a registered smelting product");
        assert!(
            FurnaceState::try_new(parts).is_ok(),
            "smelting product {output} must be admitted"
        );
    }
    assert!(smelting_output(6) == Some(7));
    assert!(smelting_output(16) == Some(1));
    assert!(smelting_output(1) == Some(17));
    assert!(is_smelting_product(54));
}

#[test]
fn event_inventory_furnace_rejects_a_fuel_that_is_not_in_fuel_table() {
    let mut parts = seed_furnace();
    parts.fuel = ItemStack::try_new(1, 1, 0).expect("a stone stack is valid");
    assert_eq!(
        FurnaceState::try_new(parts),
        Err(DomainError::InvalidFurnaceSlot),
        "stone is a registered item but not a furnace fuel"
    );
}

#[test]
fn event_inventory_furnace_accepts_any_valid_input_stack() {
    let mut parts = seed_furnace();
    parts.input = ItemStack::try_new(2, 1, 0).expect("a dirt stack is valid");
    assert!(FurnaceState::try_new(parts).is_ok());
}

#[test]
fn event_inventory_furnace_rejects_an_output_that_is_not_a_product() {
    let mut parts = seed_furnace();
    parts.output = ItemStack::try_new(2, 1, 0).expect("a dirt stack is valid");
    assert_eq!(
        FurnaceState::try_new(parts),
        Err(DomainError::InvalidFurnaceSlot),
        "dirt is a registered item but not a smelting product"
    );
}

#[test]
fn event_inventory_furnace_progress_stays_below_the_requirement() {
    let admitted = |progress| {
        let mut parts = seed_furnace();
        parts.progress_ticks = progress;
        FurnaceState::try_new(parts)
    };

    assert!(admitted(199).is_ok());
    assert_eq!(admitted(200), Err(DomainError::InvalidFurnaceTimers));
}

#[test]
fn event_inventory_furnace_burn_stays_at_or_below_the_maximum() {
    let admitted = |burn| {
        let mut parts = seed_furnace();
        parts.burn_ticks = burn;
        FurnaceState::try_new(parts)
    };

    assert!(admitted(1600).is_ok());
    assert_eq!(admitted(1601), Err(DomainError::InvalidFurnaceTimers));
}

#[test]
fn event_inventory_furnace_rejects_a_chest_reference() {
    let mut parts = seed_furnace();
    parts.container = chest_ref();
    assert_eq!(
        FurnaceState::try_new(parts),
        Err(DomainError::InvalidContainerKind),
        "a furnace publication needs a furnace reference"
    );
}

#[test]
fn event_inventory_chest_seed_is_admitted_and_keeps_every_item() {
    let mut parts = ChestStateParts {
        container: chest_ref(),
        items: [ItemStack::EMPTY; 27],
    };
    parts.items[26] = ItemStack::try_new(1, 64, 0).expect("a full stone stack is valid");

    let state = ChestState::try_new(parts).expect("the seed chest is publishable");

    assert_eq!(state.container(), chest_ref());
    assert_eq!(state.items().len(), 27);
    assert_eq!(state.items()[26], ItemStack::try_new(1, 64, 0).unwrap());
    assert_eq!(state.items()[0], ItemStack::EMPTY);
}

#[test]
fn event_inventory_chest_rejects_a_furnace_reference() {
    let parts = ChestStateParts {
        container: furnace_ref(),
        items: [ItemStack::EMPTY; 27],
    };
    assert_eq!(
        ChestState::try_new(parts),
        Err(DomainError::InvalidContainerKind),
        "a chest publication needs a chest reference"
    );
}

#[test]
fn event_inventory_container_closed_accepts_both_kinds() {
    let furnace = ContainerClosed::new(furnace_ref());
    let chest = ContainerClosed::new(chest_ref());

    assert_eq!(furnace.container(), furnace_ref());
    assert_eq!(furnace.container().kind(), ContainerKind::Furnace);
    assert_eq!(chest.container(), chest_ref());
    assert_eq!(chest.container().kind(), ContainerKind::Chest);
}

#[test]
fn event_inventory_records_carry_expected_fields() {
    let inventory = format!("{:?}", InventoryState::try_new(empty_inventory()).unwrap());
    for published in ["selected", "hotbar", "backpack", "armor", "carried"] {
        assert!(
            inventory.contains(published),
            "inventory state must carry {published}"
        );
    }
    let crafting = format!(
        "{:?}",
        CraftingState::try_new(empty_crafting(CraftingSize::Personal)).unwrap()
    );
    for published in ["size", "slots", "output"] {
        assert!(
            crafting.contains(published),
            "crafting state must carry {published}"
        );
    }
    let furnace = format!("{:?}", FurnaceState::try_new(seed_furnace()).unwrap());
    for published in [
        "container",
        "input",
        "fuel",
        "output",
        "progress_ticks",
        "burn_ticks",
        "burn_total",
    ] {
        assert!(
            furnace.contains(published),
            "furnace state must carry {published}"
        );
    }
    let chest = format!(
        "{:?}",
        ChestState::try_new(ChestStateParts {
            container: chest_ref(),
            items: [ItemStack::EMPTY; 27],
        })
        .unwrap()
    );
    for published in ["container", "items"] {
        assert!(
            chest.contains(published),
            "chest state must carry {published}"
        );
    }
    let closed = format!("{:?}", ContainerClosed::new(chest_ref()));
    assert!(closed.contains("container"), "closure must carry container");

    for rendered in [&crafting, &furnace, &chest, &closed] {
        assert!(
            !rendered.contains("armor"),
            "non-inventory records carry no armor field"
        );
    }
}
