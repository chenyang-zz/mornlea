use super::*;

pub(super) fn inventory_event(record: &InventoryRecord) -> domain::InventoryState {
    let mut hotbar = [ItemStack::EMPTY; 9];
    let mut backpack = [ItemStack::EMPTY; 27];
    for (index, held) in record.slots.iter().take(9).enumerate() {
        hotbar[index] = domain_stack(held);
    }
    for (index, held) in record.slots.iter().skip(9).enumerate() {
        backpack[index] = domain_stack(held);
    }
    let armor = domain_stacks(&record.armor);
    let carried = domain_stack(&record.carried);
    domain::InventoryState::try_new(domain::InventoryStateParts {
        selected: record.selected,
        hotbar: hotbar.clone(),
        backpack: backpack.clone(),
        armor,
        carried,
    })
    .unwrap_or_else(|_| {
        domain::InventoryState::try_new(domain::InventoryStateParts {
            selected: record.selected,
            hotbar,
            backpack,
            armor: [ItemStack::EMPTY; 4],
            carried: ItemStack::EMPTY,
        })
        .expect("empty armor and carried are valid")
    })
}

pub(super) fn container_event(
    reference: domain::ContainerRef,
    slots: &ContainerSlots,
) -> Option<Event> {
    match slots {
        ContainerSlots::Chest(cells) => {
            let mut items = [ItemStack::EMPTY; 27];
            for (index, held) in cells.iter().enumerate() {
                items[index] = domain_stack(held);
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
            burn_total,
            progress,
        } => {
            let progress_ticks = u8::try_from(*progress).ok().filter(|value| *value < 200)?;
            let burn_ticks = u16::try_from(*fuel).ok()?;
            let burn_total = u16::try_from(*burn_total).ok()?;
            domain::FurnaceState::try_new(domain::FurnaceStateParts {
                container: reference,
                input: domain_stack(&slots[0]),
                fuel: domain_stack(&slots[1]),
                output: domain_stack(&slots[2]),
                progress_ticks,
                burn_ticks,
                burn_total,
            })
            .ok()
            .map(Event::FurnaceState)
        }
    }
}

pub(super) fn domain_stack(stack: &storage::ItemStack) -> ItemStack {
    ItemStack::try_new_with_components(
        stack.item,
        stack.count,
        stack.durability,
        stack.components.clone(),
    )
    .unwrap_or(ItemStack::EMPTY)
}

pub(super) fn domain_stacks<const N: usize>(stacks: &[storage::ItemStack; N]) -> [ItemStack; N] {
    let mut converted = [ItemStack::EMPTY; N];
    for (index, held) in stacks.iter().enumerate() {
        converted[index] = domain_stack(held);
    }
    converted
}
