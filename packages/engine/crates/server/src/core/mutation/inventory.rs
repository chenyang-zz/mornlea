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

/// Credits one stack into the unified inventory, the exact
/// `core.Inventory.AddStack` phase order (`packages/shared/core/inventory.go`):
/// hotbar merge, hotbar empty, backpack merge, backpack empty, each phase in
/// ascending slot order with per-item stack-limit splitting. Returns the
/// next slots and any remainder that did not fit.
fn credit_stack(
    mut slots: [ItemStack; INVENTORY_SLOTS],
    source: ItemStack,
) -> ([ItemStack; INVENTORY_SLOTS], ItemStack) {
    if source.item == ITEM_NONE || !source.is_valid() {
        return (slots, source);
    }
    let Some(limit) = domain::item_stack_limit(source.item) else {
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
                break;
            }
            if merge {
                if current.item != source.item || current.count >= limit {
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
        if remaining == 0 {
            return (slots, ItemStack::default());
        }
    }
    (
        slots,
        ItemStack {
            item: source.item,
            count: remaining,
            durability: source.durability,
        },
    )
}

/// Credits a whole output batch into a copy of one inventory; any stack that
/// does not fully fit refuses the whole batch with nothing applied, the
/// all-or-nothing staging of `CompanionMineContainerStaging`
/// (`packages/server/sim/entity/mining.go`).
pub(super) fn credit_batch(
    inventory: &InventoryRecord,
    stacks: &[ItemStack],
) -> Option<InventoryRecord> {
    let mut slots = inventory.slots;
    for stack in stacks {
        let (next, leftover) = credit_stack(slots, *stack);
        if leftover.item != ITEM_NONE || leftover.count != 0 {
            return None;
        }
        slots = next;
    }
    let mut after = *inventory;
    after.slots = slots;
    Some(after)
}

/// Wears the selected hotbar tool by one on a completed mine, the
/// single Go predicate `consumeMiningToolDurability` ->
/// `consumeToolDurability` -> `consumeToolDurabilityAt`
/// (`packages/server/sim/entity/mining.go`). The exemptions come first and
/// live here, not in a downstream provider, because a provider cannot remove
/// wear from an already-resolved transaction: a crop mined with an intact
/// hoe (`hoeHarvestDurabilityExempt`, `core.IsCrop` plus `core.TillingTool`,
/// `packages/shared/core/farming.go`), wild grass or a sapling of any held
/// item, and an intact sword on any block (`IsIntactSword`,
/// `packages/shared/core/item.go`). After the exemptions, only a single-copy
/// durable item wears: durability above one decrements, and durability one
/// becomes the registered broken form.
pub(super) fn wear_selected_tool(
    inventory: &InventoryRecord,
    mined_block: u16,
) -> Option<InventoryRecord> {
    let index = usize::from(inventory.selected.get());
    let stack = inventory.slots[index];
    let exempt = (is_crop(mined_block) && tilling_tool(stack.item))
        || is_wild_grass(mined_block)
        || is_sapling(mined_block)
        || is_intact_sword(stack.item);
    if exempt || stack.count != 1 || domain::durability_max(stack.item).is_none() {
        return None;
    }
    let mut after = *inventory;
    if stack.durability > 1 {
        after.slots[index] = ItemStack {
            item: stack.item,
            count: 1,
            durability: stack.durability - 1,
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

/// Reports whether an item is one of the two intact hoes (`core.TillingTool`,
/// `packages/shared/core/farming.go`); the broken forms are excluded there.
fn tilling_tool(item: u16) -> bool {
    matches!(item, 30 | 31)
}

/// Reports whether an item is an intact sword (`core.IsIntactSword`,
/// `packages/shared/core/item.go`).
fn is_intact_sword(item: u16) -> bool {
    matches!(item, 47..=49)
}
