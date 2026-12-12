use super::*;

/// The complete inventory publication of one record.
pub(super) fn inventory_event(record: &InventoryRecord) -> domain::InventoryState {
    let mut hotbar = [ItemStack::EMPTY; 9];
    let mut backpack = [ItemStack::EMPTY; 27];
    for (index, held) in record.slots.iter().take(9).enumerate() {
        hotbar[index] = domain_stack(*held);
    }
    for (index, held) in record.slots.iter().skip(9).enumerate() {
        backpack[index] = domain_stack(*held);
    }
    domain::InventoryState::new(domain::InventoryStateParts {
        selected: record.selected,
        hotbar,
        backpack,
    })
}

/// One viewed container's record family event, chest or furnace by the
/// record's own kind. The furnace timers narrow to the wire bounds the
/// provider maintains; an out-of-bound record is skipped rather than failing
/// the tick.
pub(super) fn container_event(
    reference: domain::ContainerRef,
    slots: &ContainerSlots,
) -> Option<Event> {
    match slots {
        ContainerSlots::Chest(cells) => {
            let mut items = [ItemStack::EMPTY; 27];
            for (index, held) in cells.iter().enumerate() {
                items[index] = domain_stack(*held);
            }
            domain::ChestState::try_new(domain::ChestStateParts {
                container: reference,
                items,
            })
            .ok()
            .map(Event::ChestState)
        }
        ContainerSlots::Furnace {
            slots,
            fuel,
            progress,
        } => {
            let progress_ticks = u8::try_from(*progress).ok().filter(|value| *value < 200)?;
            let burn_ticks = u16::try_from(*fuel).ok()?;
            domain::FurnaceState::try_new(domain::FurnaceStateParts {
                container: reference,
                input: domain_stack(slots[0]),
                fuel: domain_stack(slots[1]),
                output: domain_stack(slots[2]),
                progress_ticks,
                burn_ticks,
            })
            .ok()
            .map(Event::FurnaceState)
        }
    }
}

/// Converts one stored slot through the checked domain stack rule; an invalid
/// stored value collapses to the canonical empty stack so a publication can
/// never fail at the domain boundary.
pub(super) fn domain_stack(stack: storage::ItemStack) -> ItemStack {
    ItemStack::try_new(stack.item, stack.count, stack.durability).unwrap_or(ItemStack::EMPTY)
}

/// Converts a fixed stored slot array through the domain stack rule.
pub(super) fn domain_stacks<const N: usize>(stacks: &[storage::ItemStack; N]) -> [ItemStack; N] {
    let mut converted = [ItemStack::EMPTY; N];
    for (index, held) in stacks.iter().enumerate() {
        converted[index] = domain_stack(*held);
    }
    converted
}
