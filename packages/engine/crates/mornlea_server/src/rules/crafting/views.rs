use super::*;

/// Reads one unified view slot: grid `0..8` direct, pack `9..44` offset by
/// the grid length (`craftingViewSlot` in
/// `packages/server/sim/entity/crafting.go`).
pub(crate) fn view_slot(record: &InventoryRecord, slot: usize) -> ItemStack {
    if slot < CRAFTING_GRID_SLOTS {
        record.crafting[slot]
    } else {
        record.slots[slot - CRAFT_VIEW_PACK_FIRST]
    }
}
/// Writes one unified view slot (`setCraftingViewSlot` in
/// `packages/server/sim/entity/crafting.go`); the caller keeps the grid cell
/// inside the effective size.
pub(crate) fn set_view_slot(record: &mut InventoryRecord, slot: usize, stack: ItemStack) {
    if slot < CRAFTING_GRID_SLOTS {
        record.crafting[slot] = stack;
    } else {
        record.slots[slot - CRAFT_VIEW_PACK_FIRST] = stack;
    }
}
/// Credits one source stack into the pack, the exact `Inventory.AddStack`
/// row (`packages/shared/core/inventory.go`): hotbar merge, hotbar empty,
/// backpack merge, backpack empty, each in ascending slot order. An
/// empty-slot landing inherits the source durability, and the unabsorbed
/// remainder keeps the source form.
pub(crate) fn add_stack(
    slots: &[ItemStack; INVENTORY_SLOTS],
    source: ItemStack,
) -> ([ItemStack; INVENTORY_SLOTS], ItemStack) {
    let Some(limit) = domain::item_stack_limit(source.item) else {
        return (*slots, source);
    };
    if source.item == ITEM_NONE || source.count == 0 {
        return (*slots, source);
    }
    let mut next = *slots;
    let mut remaining = source.count;
    for (merge, first, last) in [(true, 0, 8), (false, 0, 8), (true, 9, 35), (false, 9, 35)] {
        for index in first..=last {
            if remaining == 0 {
                return (next, ItemStack::default());
            }
            let held = next[index];
            if merge {
                if held.item != source.item || held.count >= limit {
                    continue;
                }
            } else if held.item != ITEM_NONE {
                continue;
            }
            let base = if merge { held.count } else { 0 };
            let moved = (limit - base).min(remaining);
            next[index] = ItemStack {
                item: source.item,
                count: base + moved,
                durability: if merge {
                    held.durability
                } else {
                    source.durability
                },
            };
            remaining -= moved;
        }
    }
    (
        next,
        ItemStack {
            item: source.item,
            count: remaining,
            durability: source.durability,
        },
    )
}
/// Bench repack invariant, the exact `canRepackCrafting` row
/// (`packages/server/sim/entity/crafting.go`): every nonempty grid cell must
/// still credit fully into the pack through the pickup order.
pub(crate) fn can_repack(slots: &[ItemStack; 36], grid: &[ItemStack; CRAFTING_GRID_SLOTS]) -> bool {
    let mut staged = *slots;
    for stack in grid.iter() {
        if stack.item == ITEM_NONE {
            continue;
        }
        let (next, leftover) = add_stack(&staged, *stack);
        if leftover.count != 0 {
            return false;
        }
        staged = next;
    }
    true
}
/// Whole-stack move between two unified view slots, the exact
/// `applyMoveCraftingStack` row (`packages/server/sim/entity/crafting.go`):
/// an empty target inherits the source item and durability truncated to the
/// amount, a same-item target merges up to the stack cap with the remainder
/// kept at the source, and an unlike target refuses because a grid move
/// never swaps. The repack rehearsal runs over the moved copy, so a move
/// that would strand grid content refuses whole.
pub(super) fn move_view_stack(
    record: &mut InventoryRecord,
    from: usize,
    to: usize,
    amount: u8,
) -> bool {
    let source = view_slot(record, from);
    let target = view_slot(record, to);
    let Some((next_source, next_target)) = stack_transfer::partial(source, target, amount) else {
        return false;
    };
    set_view_slot(record, from, next_source);
    set_view_slot(record, to, next_target);
    if !record
        .slots
        .iter()
        .chain(record.crafting.iter())
        .all(ItemStack::is_valid)
    {
        return false;
    }
    can_repack(&record.slots, &record.crafting)
}
/// Stages the whole-record inventory patch when a settlement changed the
/// view. The patch is the single atomic staging arm: every slot and grid
/// cell of the settlement moves together or not at all.
pub(super) fn stage_patch(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    before: InventoryRecord,
    after: InventoryRecord,
) -> Result<(), ServerError> {
    if after == before {
        return Ok(());
    }
    // Semantic rehearsal has already succeeded; patch identity and staging
    // failures are trusted ownership failures, never client refusals.
    let patch =
        InventoryPatch::try_new(actor, before, after).map_err(|_| ServerError::Internal {
            invariant: "crafting patch",
        })?;
    ctx.stage(RuleEffect::Inventory(patch))
        .map_err(|_| ServerError::Internal {
            invariant: "crafting staging",
        })
}
/// The applied report of one settled player command.
pub(super) fn applied_report() -> PhaseReport {
    PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    }
}
/// Computes a quick move on a private copy using Go's first-fitting grid
/// cell or four-phase pickup order. Repack refusal discards the whole copy;
/// it never searches a later target after a fitting cell fails rehearsal.
pub(super) fn quick_move_view(record: &mut InventoryRecord, from: usize) -> bool {
    let source = view_slot(record, from);
    if source.item == ITEM_NONE {
        return false;
    }
    if from < CRAFTING_GRID_SLOTS {
        let (slots, leftover) = add_stack(&record.slots, source);
        if leftover.count == source.count {
            return false;
        }
        record.slots = slots;
        set_view_slot(record, from, leftover);
    } else {
        let Some(limit) = domain::item_stack_limit(source.item) else {
            return false;
        };
        let extent = usize::from(grid_extent(record.crafting_size));
        let Some(to) = (0..extent * extent).find(|&slot| {
            let target = record.crafting[slot];
            target.item == ITEM_NONE || (target.item == source.item && target.count < limit)
        }) else {
            return false;
        };
        let mut target = record.crafting[to];
        if target.item == ITEM_NONE {
            target = source;
            target.count = 0;
        }
        let moved = source.count.min(limit - target.count);
        target.count += moved;
        let leftover = if moved == source.count {
            ItemStack::default()
        } else {
            ItemStack {
                item: source.item,
                count: source.count - moved,
                durability: source.durability,
            }
        };
        set_view_slot(record, from, leftover);
        record.crafting[to] = target;
    }
    record.slots.iter().all(ItemStack::is_valid) && can_repack(&record.slots, &record.crafting)
}
