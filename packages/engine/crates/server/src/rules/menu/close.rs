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
        let (slots, leftover) = insert_into_inventory(inventory.slots, inventory.carried);
        inventory.slots = slots;
        inventory.carried = ItemStack::default();
        if leftover.item != ITEM_NONE && leftover.count > 0 {
            drops.push(leftover);
        }
    }
    if clear_crafting {
        for cell in &mut inventory.crafting {
            if cell.item == ITEM_NONE || cell.count == 0 {
                *cell = ItemStack::default();
                continue;
            }
            let (slots, leftover) = insert_into_inventory(inventory.slots, *cell);
            inventory.slots = slots;
            *cell = ItemStack::default();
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
