use super::*;

/// The furnace working set: the three material cells plus the burn and smelt
/// counters the material writes preserve.
#[derive(Clone, Copy, Debug)]
pub(super) struct FurnaceView {
    pub(super) input: ItemStack,
    pub(super) fuel_slot: ItemStack,
    pub(super) output: ItemStack,
    pub(super) fuel: u32,
    pub(super) progress: u32,
}
/// Reads one unified furnace cell: `0..35` is the pack, then input, fuel and
/// output.
pub(super) fn furnace_slot(
    slots: &[ItemStack; INVENTORY_SLOTS],
    view: &FurnaceView,
    slot: usize,
) -> Option<ItemStack> {
    match slot {
        FURNACE_INPUT => Some(view.input),
        FURNACE_FUEL => Some(view.fuel_slot),
        FURNACE_OUTPUT => Some(view.output),
        _ => slots.get(slot).copied(),
    }
}
/// Writes one unified furnace cell with the material constraints, the exact
/// `setFurnaceViewSlot` row (`packages/server/sim/entity/furnace.go`): the
/// input takes only registered smelting inputs and resets the smelt progress
/// whenever the written item differs from the held one, including a full
/// removal; the fuel takes only coal; the output takes only the registered
/// smelting products read from the same single table that defines them, so
/// the whitelist cannot drift from the smelting rows.
pub(super) fn set_furnace_slot(
    slots: &mut [ItemStack; INVENTORY_SLOTS],
    view: &mut FurnaceView,
    slot: usize,
    stack: ItemStack,
) -> bool {
    if !stack.is_valid() {
        return false;
    }
    match slot {
        FURNACE_INPUT => {
            if stack.item != ITEM_NONE && domain::smelting_output(stack.item).is_none() {
                return false;
            }
            if view.input.item != stack.item {
                view.progress = 0;
            }
            view.input = stack;
            true
        }
        FURNACE_FUEL => {
            if stack.item != ITEM_NONE
                && (stack.item != ITEM_COAL || stack.count == 0 || stack.count > MAX_STACK_COUNT)
            {
                return false;
            }
            view.fuel_slot = stack;
            true
        }
        FURNACE_OUTPUT => {
            if stack.item != ITEM_NONE && !domain::is_smelting_product(stack.item) {
                return false;
            }
            view.output = stack;
            true
        }
        _ => {
            if slot >= INVENTORY_SLOTS {
                return false;
            }
            slots[slot] = stack;
            true
        }
    }
}
/// One whole-stack furnace transfer over value copies, the exact
/// `moveFurnaceStack` row: same routing as the chest variant, but the output
/// refuses as a destination and every cross-region write passes the material
/// constraints.
pub(super) fn move_furnace_whole(
    inventory: &InventoryRecord,
    view: &FurnaceView,
    from: usize,
    to: usize,
) -> Option<(InventoryRecord, FurnaceView)> {
    if from >= FURNACE_VIEW_SLOTS || to >= FURNACE_VIEW_SLOTS || from == to {
        return None;
    }
    if to == FURNACE_OUTPUT {
        return None;
    }
    let mut next_inventory = *inventory;
    if from < INVENTORY_SLOTS && to < INVENTORY_SLOTS {
        if !stack_transfer::move_whole(&mut next_inventory.slots, from, to) {
            return None;
        }
        return Some((next_inventory, *view));
    }
    let source = furnace_slot(&next_inventory.slots, view, from)?;
    if source.item == ITEM_NONE {
        return None;
    }
    let target = furnace_slot(&next_inventory.slots, view, to)?;
    let (next_source, next_target) = stack_transfer::whole(source, target)?;
    let mut next_view = *view;
    if !set_furnace_slot(&mut next_inventory.slots, &mut next_view, from, next_source) {
        return None;
    }
    if !set_furnace_slot(&mut next_inventory.slots, &mut next_view, to, next_target) {
        return None;
    }
    Some((next_inventory, next_view))
}
/// One partial furnace transfer over value copies, the exact
/// `moveFurnaceStackAmount` row: same shape as the whole variant with the
/// derived amount and the never-swapping partial merge. The output refuses
/// as a destination here as well, because the protocol admits the index and
/// leaves the judgment to the authority.
pub(super) fn move_furnace_amount(
    inventory: &InventoryRecord,
    view: &FurnaceView,
    from: usize,
    to: usize,
    single: bool,
) -> Option<(InventoryRecord, FurnaceView)> {
    if from >= FURNACE_VIEW_SLOTS || to >= FURNACE_VIEW_SLOTS || from == to {
        return None;
    }
    if to == FURNACE_OUTPUT {
        return None;
    }
    let mut next_inventory = *inventory;
    if from < INVENTORY_SLOTS && to < INVENTORY_SLOTS {
        let amount = stack_transfer::split_amount(next_inventory.slots[from], single)?;
        if !stack_transfer::move_amount(&mut next_inventory.slots, from, to, amount) {
            return None;
        }
        return Some((next_inventory, *view));
    }
    let source = furnace_slot(&next_inventory.slots, view, from)?;
    let amount = stack_transfer::split_amount(source, single)?;
    let target = furnace_slot(&next_inventory.slots, view, to)?;
    let (next_source, next_target) = stack_transfer::partial(source, target, amount)?;
    let mut next_view = *view;
    if !set_furnace_slot(&mut next_inventory.slots, &mut next_view, from, next_source) {
        return None;
    }
    if !set_furnace_slot(&mut next_inventory.slots, &mut next_view, to, next_target) {
        return None;
    }
    Some((next_inventory, next_view))
}
/// One furnace quick move over value copies, the exact
/// `quickMoveFurnaceStack` row: a material source (output only ever as a
/// source) credits through the pickup order with the remainder written back
/// through the material constraints, and a pack source lands smeltable input
/// before coal fuel with the earlier candidate tried first and the later
/// candidate taken when the earlier has no fitting capacity. Zero absorption
/// refuses the whole request.
pub(super) fn quick_furnace(
    inventory: &InventoryRecord,
    view: &FurnaceView,
    from: usize,
) -> Option<(InventoryRecord, FurnaceView)> {
    if from >= FURNACE_VIEW_SLOTS {
        return None;
    }
    if from >= INVENTORY_SLOTS {
        let source = furnace_slot(&inventory.slots, view, from)?;
        if source.item == ITEM_NONE {
            return None;
        }
        let (slots, leftover) = crafting::add_stack(&inventory.slots, source);
        if leftover.count == source.count {
            return None;
        }
        let mut next_inventory = *inventory;
        next_inventory.slots = slots;
        let mut next_view = *view;
        if !set_furnace_slot(&mut next_inventory.slots, &mut next_view, from, leftover) {
            return None;
        }
        return Some((next_inventory, next_view));
    }
    let source = inventory.slots[from];
    if source.item == ITEM_NONE {
        return None;
    }
    let smeltable = domain::smelting_output(source.item).is_some();
    let fuel = source.item == ITEM_COAL;
    if !smeltable && !fuel {
        return None;
    }
    for step in 0..2 {
        let slot = if step == 0 {
            if !smeltable {
                continue;
            }
            FURNACE_INPUT
        } else {
            if !fuel {
                break;
            }
            FURNACE_FUEL
        };
        let target = furnace_slot(&inventory.slots, view, slot)?;
        let (landed, leftover) = match merge_into(source, target) {
            Some(fit) => fit,
            None => continue,
        };
        let mut next_inventory = *inventory;
        if !leftover.is_valid() {
            return None;
        }
        next_inventory.slots[from] = leftover;
        let mut next_view = *view;
        if !set_furnace_slot(&mut next_inventory.slots, &mut next_view, slot, landed) {
            return None;
        }
        return Some((next_inventory, next_view));
    }
    None
}
