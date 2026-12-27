use domain::items::{HOTBAR_SLOTS, INVENTORY_SLOTS, ITEM_NONE, item_stack_limit};
use storage::ItemStack;

use super::{MenuSession, same_stack_kind, split_stack};

impl MenuSession {
    pub(crate) fn insert_into_range(
        &mut self,
        source: &mut ItemStack,
        start: usize,
        end: usize,
        backwards: bool,
    ) -> bool {
        if source.item == ITEM_NONE || source.count == 0 || start >= end {
            return false;
        }
        let mut changed = false;
        let stackable = item_stack_limit(source.item).unwrap_or(0) > 1;
        if stackable {
            let count = end - start;
            for offset in 0..count {
                if source.count == 0 {
                    break;
                }
                let dest = if backwards {
                    end - 1 - offset
                } else {
                    start + offset
                };
                if !self.may_place(dest, *source) {
                    continue;
                }
                let target = self.get(dest);
                if !same_stack_kind(target, *source) {
                    continue;
                }
                let max = self.slot_max(dest, target);
                if target.count >= max {
                    continue;
                }
                let moved = (max - target.count).min(source.count);
                source.count -= moved;
                self.set(
                    dest,
                    ItemStack {
                        item: target.item,
                        count: target.count + moved,
                        durability: target.durability,
                    },
                );
                changed = true;
            }
        }
        if source.count > 0 {
            let count = end - start;
            for offset in 0..count {
                let dest = if backwards {
                    end - 1 - offset
                } else {
                    start + offset
                };
                if self.get(dest).item != ITEM_NONE {
                    continue;
                }
                if !self.may_place(dest, *source) {
                    continue;
                }
                let max = self.slot_max(dest, *source);
                if max == 0 {
                    continue;
                }
                let moved = source.count.min(max);
                let placed = split_stack(source, moved);
                self.set(dest, placed);
                changed = true;
                if source.count == 0 {
                    break;
                }
            }
        }
        if source.count == 0 {
            *source = ItemStack::default();
        }
        changed
    }
}

pub(crate) fn insert_into_inventory(
    mut slots: [ItemStack; INVENTORY_SLOTS],
    source: ItemStack,
) -> ([ItemStack; INVENTORY_SLOTS], ItemStack) {
    if source.item == ITEM_NONE || source.count == 0 {
        return (slots, ItemStack::default());
    }
    let Some(limit) = item_stack_limit(source.item) else {
        return (slots, source);
    };
    let mut remaining = source.count;
    for (first, last, merge) in [
        (0usize, HOTBAR_SLOTS, true),
        (0, HOTBAR_SLOTS, false),
        (HOTBAR_SLOTS, INVENTORY_SLOTS, true),
        (HOTBAR_SLOTS, INVENTORY_SLOTS, false),
    ] {
        for current in slots.iter_mut().take(last).skip(first) {
            if remaining == 0 {
                return (slots, ItemStack::default());
            }
            if merge {
                if !same_stack_kind(*current, source) || current.count >= limit {
                    continue;
                }
            } else if current.item != ITEM_NONE {
                continue;
            }
            let base = if merge { current.count } else { 0 };
            let moved = (limit - base).min(remaining);
            *current = ItemStack {
                item: source.item,
                count: base + moved,
                durability: source.durability,
            };
            remaining -= moved;
        }
    }
    if remaining == 0 {
        (slots, ItemStack::default())
    } else {
        (
            slots,
            ItemStack {
                item: source.item,
                count: remaining,
                durability: source.durability,
            },
        )
    }
}
