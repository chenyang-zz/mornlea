use super::*;

/// Consumes one item from the named hotbar slot (`core.Hotbar.Consume`,
/// `packages/shared/core/item.go`): the slot must hold a positive count and
/// the emptied slot becomes the canonical empty stack.
pub(super) fn consume_hotbar_one(
    inventory: &InventoryRecord,
    slot: usize,
) -> Option<InventoryRecord> {
    let stack = inventory.slots[slot];
    if stack.item == ITEM_NONE || stack.count == 0 {
        return None;
    }
    let mut after = *inventory;
    after.slots[slot] = if stack.count == 1 {
        ItemStack::default()
    } else {
        ItemStack {
            item: stack.item,
            count: stack.count - 1,
            durability: stack.durability,
        }
    };
    Some(after)
}

/// Consumes one item from the first matching stack anywhere in the unified
/// 36-slot inventory (`consumeFirstInventoryItem`,
/// `packages/server/sim/entity/companion_placement.go`).
pub(super) fn consume_first_item(
    inventory: &InventoryRecord,
    item: u16,
) -> Option<InventoryRecord> {
    for slot in 0..INVENTORY_SLOTS {
        let stack = inventory.slots[slot];
        if stack.item != item || stack.count == 0 {
            continue;
        }
        let mut after = *inventory;
        after.slots[slot] = if stack.count == 1 {
            ItemStack::default()
        } else {
            ItemStack {
                item,
                count: stack.count - 1,
                durability: stack.durability,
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
    let mut slots = inventory.slots;
    for stack in stacks {
        let (next, leftover) = crate::rules::menu::transfer::insert_into_inventory(slots, *stack);
        if leftover.item != ITEM_NONE || leftover.count != 0 {
            return None;
        }
        slots = next;
    }
    let mut after = *inventory;
    after.slots = slots;
    Some(after)
}

pub(super) fn wear_selected_tool(
    inventory: &InventoryRecord,
    mined_block: u16,
) -> Option<InventoryRecord> {
    let index = usize::from(inventory.selected.get());
    let stack = inventory.slots[index];
    let wear = domain::mining::mining_tool_wear(mined_block, stack.item);
    if wear == 0 || stack.count != 1 || domain::durability_max(stack.item).is_none() {
        return None;
    }
    let mut after = *inventory;
    if stack.durability > wear {
        after.slots[index] = ItemStack {
            item: stack.item,
            count: 1,
            durability: stack.durability - wear,
        };
        return Some(after);
    }
    let broken = item_broken_form(stack.item)?;
    after.slots[index] = ItemStack {
        item: broken,
        count: 1,
        durability: 0,
    };
    Some(after)
}
