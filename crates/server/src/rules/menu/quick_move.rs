use domain::items::{ITEM_NONE, armor_slot_for_item, is_furnace_fuel, smelting_output};
use storage::ItemStack;

use super::{MenuKind, MenuSession, tidy_stack};

impl MenuSession {
    pub(crate) fn quick_move_once(&mut self, slot: usize) -> Option<ItemStack> {
        let mut stack = self.get(slot);
        if stack.item == ITEM_NONE || stack.count == 0 {
            return None;
        }
        let clicked = stack.clone();
        let is_craft_result = self.role(slot).is_some_and(|role| role.is_result());
        let moved = match self.kind {
            MenuKind::Chest => {
                if slot < 27 {
                    self.insert_into_range(&mut stack, 27, 63, true)
                } else {
                    self.insert_into_range(&mut stack, 0, 27, false)
                }
            }
            MenuKind::Furnace => match slot {
                2 => self.insert_into_range(&mut stack, 3, 39, true),
                0 | 1 => self.insert_into_range(&mut stack, 3, 39, false),
                _ if smelting_output(stack.item).is_some() => {
                    self.insert_into_range(&mut stack, 0, 1, false)
                }
                _ if is_furnace_fuel(stack.item) => self.insert_into_range(&mut stack, 1, 2, false),
                3..=29 => self.insert_into_range(&mut stack, 30, 39, false),
                _ => self.insert_into_range(&mut stack, 3, 30, false),
            },
            MenuKind::Workbench => match slot {
                0 => self.quick_move_craft_result(10, 46),
                1..=9 => self.insert_into_range(&mut stack, 10, 46, false),
                10..=36 => {
                    self.insert_into_range(&mut stack, 1, 10, false)
                        || self.insert_into_range(&mut stack, 37, 46, false)
                }
                _ => {
                    self.insert_into_range(&mut stack, 1, 10, false)
                        || self.insert_into_range(&mut stack, 10, 37, false)
                }
            },
            MenuKind::Inventory => match slot {
                0 => self.quick_move_craft_result(9, 45),
                1..=8 => self.insert_into_range(&mut stack, 9, 45, false),
                9..=44 => {
                    let armor_target = armor_slot_for_item(clicked.item).map(|(idx, _)| 5 + idx);
                    if let Some(target) = armor_target
                        && self.get(target).item == ITEM_NONE
                    {
                        self.insert_into_range(&mut stack, target, target + 1, false)
                    } else if slot < 36 {
                        self.insert_into_range(&mut stack, 36, 45, false)
                    } else {
                        self.insert_into_range(&mut stack, 9, 36, false)
                    }
                }
                _ => false,
            },
        };
        if is_craft_result {
            return moved.then_some(clicked);
        }
        if !moved || stack.count == clicked.count {
            return None;
        }
        self.set(slot, tidy_stack(stack));
        Some(clicked)
    }

    fn quick_move_craft_result(&mut self, start: usize, end: usize) -> bool {
        let Some(output) = self.current_craft_output() else {
            return false;
        };
        let saved_inventory = self.inventory.clone();
        let mut remaining = output;
        let moved = self.insert_into_range(&mut remaining, start, end, true);
        if !moved || remaining.count != 0 {
            self.inventory = saved_inventory;
            return false;
        }
        self.consume_craft_once().is_some()
    }
}
