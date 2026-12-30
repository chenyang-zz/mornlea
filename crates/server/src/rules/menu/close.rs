use domain::CraftingSize;
use domain::items::ITEM_NONE;
use storage::ItemStack;

use super::transfer::insert_into_inventory;
use crate::core::contracts::InventoryRecord;

pub(crate) fn clear_inventory_on_close(
    mut inventory: InventoryRecord,
    clear_crafting: bool,
) -> (InventoryRecord, Vec<ItemStack>) {
    let mut drops = Vec::new();
    if inventory.carried.item != ITEM_NONE && inventory.carried.count > 0 {
        let carried = std::mem::take(&mut inventory.carried);
        let (slots, leftover) = insert_into_inventory(inventory.slots, carried);
        inventory.slots = slots;
        if leftover.item != ITEM_NONE && leftover.count > 0 {
            drops.push(leftover);
        }
    }
    if clear_crafting {
        for cell in &mut inventory.crafting {
            let taken = std::mem::take(cell);
            if taken.item == ITEM_NONE || taken.count == 0 {
                continue;
            }
            let (slots, leftover) = insert_into_inventory(inventory.slots, taken);
            inventory.slots = slots;
            if leftover.item != ITEM_NONE && leftover.count > 0 {
                drops.push(leftover);
            }
        }
        inventory.crafting_size = CraftingSize::Personal;
    }
    (inventory, drops)
}

pub(crate) fn clear_inventory_with_crafting(
    inventory: InventoryRecord,
) -> (InventoryRecord, Vec<ItemStack>) {
    clear_inventory_on_close(inventory, true)
}
