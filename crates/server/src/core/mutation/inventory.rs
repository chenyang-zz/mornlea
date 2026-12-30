use super::*;

pub(super) fn consume_hotbar_one(
    inventory: &InventoryRecord,
    slot: usize,
) -> Option<InventoryRecord> {
    let stack = &inventory.slots[slot];
    if stack.item == ITEM_NONE || stack.count == 0 {
        return None;
    }
    let mut after = inventory.clone();
    after.slots[slot] = if stack.count == 1 {
        ItemStack::EMPTY
    } else {
        ItemStack {
            count: stack.count - 1,
            ..stack.clone()
        }
    };
    Some(after)
}

pub(super) fn consume_first_item(
    inventory: &InventoryRecord,
    item: u16,
) -> Option<InventoryRecord> {
    for slot in 0..INVENTORY_SLOTS {
        let stack = &inventory.slots[slot];
        if stack.item != item || stack.count == 0 {
            continue;
        }
        let mut after = inventory.clone();
        after.slots[slot] = if stack.count == 1 {
            ItemStack::EMPTY
        } else {
            ItemStack {
                count: stack.count - 1,
                ..stack.clone()
            }
        };
        return Some(after);
    }
    None
}

pub(super) fn credit_batch(
    inventory: &InventoryRecord,
    stacks: &[ItemStack],
) -> Option<InventoryRecord> {
    let mut slots = inventory.slots.clone();
    for stack in stacks {
        let (next, leftover) =
            crate::rules::menu::transfer::insert_into_inventory(slots, stack.clone());
        if leftover.item != ITEM_NONE || leftover.count != 0 {
            return None;
        }
        slots = next;
    }
    let mut after = inventory.clone();
    after.slots = slots;
    Some(after)
}

pub(super) fn wear_selected_tool(
    inventory: &InventoryRecord,
    mined_block: u16,
) -> Option<InventoryRecord> {
    let index = usize::from(inventory.selected.get());
    let stack = &inventory.slots[index];
    let wear = domain::mining::mining_tool_wear(mined_block, stack.item);
    if wear == 0 || stack.count != 1 || domain::durability_max(stack.item).is_none() {
        return None;
    }
    let mut after = inventory.clone();
    if stack.durability > wear {
        after.slots[index] = ItemStack {
            durability: stack.durability - wear,
            ..stack.clone()
        };
        return Some(after);
    }
    let broken = item_broken_form(stack.item)?;
    after.slots[index] = ItemStack::plain(broken, 1, 0);
    Some(after)
}
