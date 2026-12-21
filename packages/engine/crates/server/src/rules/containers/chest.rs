use super::*;

/// Reads one unified chest cell: `0..35` is the pack, `36..62` the chest.
pub(super) fn chest_slot(
    slots: &[ItemStack; INVENTORY_SLOTS],
    cells: &[ItemStack; CHEST_SLOTS],
    slot: usize,
) -> Option<ItemStack> {
    if slot < INVENTORY_SLOTS {
        return Some(slots[slot]);
    }
    cells.get(slot - CHEST_FIRST).copied()
}
/// Writes one unified chest cell. Chest cells accept any already-valid stack;
/// the chest carries no item constraint beyond validity, mirroring
/// `setChestViewSlot`.
pub(super) fn set_chest_slot(
    slots: &mut [ItemStack; INVENTORY_SLOTS],
    cells: &mut [ItemStack; CHEST_SLOTS],
    slot: usize,
    stack: ItemStack,
) -> bool {
    if !stack.is_valid() {
        return false;
    }
    if slot < INVENTORY_SLOTS {
        slots[slot] = stack;
        return true;
    }
    let Some(cell) = cells.get_mut(slot - CHEST_FIRST) else {
        return false;
    };
    *cell = stack;
    true
}
/// One whole-stack chest transfer over value copies, the exact
/// `moveChestStack` row. Pack-internal ends reuse the inventory primitive;
/// cross-region ends merge through the shared whole-move merge.
pub(super) fn move_chest_whole(
    inventory: &InventoryRecord,
    cells: &[ItemStack; CHEST_SLOTS],
    from: usize,
    to: usize,
) -> Option<(InventoryRecord, [ItemStack; CHEST_SLOTS])> {
    if from >= CHEST_VIEW_SLOTS || to >= CHEST_VIEW_SLOTS || from == to {
        return None;
    }
    let mut next_inventory = *inventory;
    if from < INVENTORY_SLOTS && to < INVENTORY_SLOTS {
        if !stack_transfer::move_whole(&mut next_inventory.slots, from, to) {
            return None;
        }
        return Some((next_inventory, *cells));
    }
    let source = chest_slot(&next_inventory.slots, cells, from)?;
    if source.item == ITEM_NONE {
        return None;
    }
    let target = chest_slot(&next_inventory.slots, cells, to)?;
    let (next_source, next_target) = stack_transfer::whole(source, target)?;
    let mut next_cells = *cells;
    if !set_chest_slot(
        &mut next_inventory.slots,
        &mut next_cells,
        from,
        next_source,
    ) {
        return None;
    }
    if !set_chest_slot(&mut next_inventory.slots, &mut next_cells, to, next_target) {
        return None;
    }
    Some((next_inventory, next_cells))
}
/// One partial chest transfer over value copies, the exact
/// `moveChestStackAmount` row: same routing as the whole variant with the
/// amount derived from the settlement-time source and the partial merge that
/// never swaps.
pub(super) fn move_chest_amount(
    inventory: &InventoryRecord,
    cells: &[ItemStack; CHEST_SLOTS],
    from: usize,
    to: usize,
    single: bool,
) -> Option<(InventoryRecord, [ItemStack; CHEST_SLOTS])> {
    if from >= CHEST_VIEW_SLOTS || to >= CHEST_VIEW_SLOTS || from == to {
        return None;
    }
    let mut next_inventory = *inventory;
    if from < INVENTORY_SLOTS && to < INVENTORY_SLOTS {
        let amount = stack_transfer::split_amount(next_inventory.slots[from], single)?;
        if !stack_transfer::move_amount(&mut next_inventory.slots, from, to, amount) {
            return None;
        }
        return Some((next_inventory, *cells));
    }
    let source = chest_slot(&next_inventory.slots, cells, from)?;
    let amount = stack_transfer::split_amount(source, single)?;
    let target = chest_slot(&next_inventory.slots, cells, to)?;
    let (next_source, next_target) = stack_transfer::partial(source, target, amount)?;
    let mut next_cells = *cells;
    if !set_chest_slot(
        &mut next_inventory.slots,
        &mut next_cells,
        from,
        next_source,
    ) {
        return None;
    }
    if !set_chest_slot(&mut next_inventory.slots, &mut next_cells, to, next_target) {
        return None;
    }
    Some((next_inventory, next_cells))
}
/// One chest quick move over value copies, the exact `quickMoveChestStack`
/// row: a chest source credits through the pickup order with the remainder
/// kept at the source cell, and a pack source lands in the first fitting
/// chest cell in ascending order with the remainder kept at the pack slot.
/// Zero absorption refuses the whole request.
pub(super) fn quick_chest(
    inventory: &InventoryRecord,
    cells: &[ItemStack; CHEST_SLOTS],
    from: usize,
) -> Option<(InventoryRecord, [ItemStack; CHEST_SLOTS])> {
    if from >= CHEST_VIEW_SLOTS {
        return None;
    }
    if from >= CHEST_FIRST {
        let source = chest_slot(&inventory.slots, cells, from)?;
        if source.item == ITEM_NONE {
            return None;
        }
        let (slots, leftover) = crafting::add_stack(&inventory.slots, source);
        if leftover.count == source.count {
            return None;
        }
        let mut next_inventory = *inventory;
        next_inventory.slots = slots;
        let mut next_cells = *cells;
        if !set_chest_slot(&mut next_inventory.slots, &mut next_cells, from, leftover) {
            return None;
        }
        return Some((next_inventory, next_cells));
    }
    let source = inventory.slots[from];
    if source.item == ITEM_NONE {
        return None;
    }
    for index in 0..CHEST_SLOTS {
        let (landed, leftover) = match merge_into(source, cells[index]) {
            Some(fit) => fit,
            None => continue,
        };
        let mut next_inventory = *inventory;
        if !leftover.is_valid() {
            return None;
        }
        next_inventory.slots[from] = leftover;
        let mut next_cells = *cells;
        if !landed.is_valid() {
            return None;
        }
        next_cells[index] = landed;
        return Some((next_inventory, next_cells));
    }
    None
}
