use super::*;

/// Settles one whole-stack container move, the exact `moveChestStack` /
/// `moveFurnaceStack` row: both ends inside the pack reuse the inventory
/// whole-move semantics, and any cross-region transfer merges through the
/// kind's slot constraints with copies committed only after the repack
/// preview.
pub(super) fn settle_whole(
    ctx: &mut TickContext<'_>,
    envelope: CommandEnvelope,
    movement: ContainerMove,
) -> Result<bool, TransferFailure> {
    let basis = move_basis(ctx, envelope, movement.container())
        .ok_or(TransferFailure::Refused(RejectReason::InvalidInput))?;
    let from = movement.from() as usize;
    let to = movement.to() as usize;
    let computed = match &basis.stored.slots {
        ContainerSlots::Chest(cells) => move_chest_whole(&basis.viewer.inventory, cells, from, to)
            .map(|(inventory, cells)| (inventory, ContainerSlots::Chest(cells))),
        ContainerSlots::Furnace {
            slots,
            fuel,
            progress,
        } => {
            let view = FurnaceView {
                input: slots[0],
                fuel_slot: slots[1],
                output: slots[2],
                fuel: *fuel,
                progress: *progress,
            };
            move_furnace_whole(&basis.viewer.inventory, &view, from, to).map(|(inventory, next)| {
                (
                    inventory,
                    ContainerSlots::Furnace {
                        slots: [next.input, next.fuel_slot, next.output],
                        fuel: next.fuel,
                        progress: next.progress,
                    },
                )
            })
        }
    };
    let (inventory, slots) =
        computed.ok_or(TransferFailure::Refused(RejectReason::InvalidInput))?;
    commit(ctx, &basis.viewer, &basis.stored, inventory, slots)?;
    Ok(true)
}
/// Settles one container-view partial move, the exact
/// `moveChestStackAmount` / `moveFurnaceStackAmount` row: the amount derives
/// from the settlement-time source stack, a partial move never swaps, and the
/// furnace output stays refused as a destination even though the protocol
/// admits the index.
pub(super) fn settle_partial(
    ctx: &mut TickContext<'_>,
    envelope: CommandEnvelope,
    reference: ContainerRef,
    partial: PartialMove,
) -> Result<bool, TransferFailure> {
    let basis = move_basis(ctx, envelope, reference)
        .ok_or(TransferFailure::Refused(RejectReason::InvalidInput))?;
    let from = partial.from() as usize;
    let to = partial.to() as usize;
    let computed = match &basis.stored.slots {
        ContainerSlots::Chest(cells) => {
            move_chest_amount(&basis.viewer.inventory, cells, from, to, partial.single())
                .map(|(inventory, cells)| (inventory, ContainerSlots::Chest(cells)))
        }
        ContainerSlots::Furnace {
            slots,
            fuel,
            progress,
        } => {
            let view = FurnaceView {
                input: slots[0],
                fuel_slot: slots[1],
                output: slots[2],
                fuel: *fuel,
                progress: *progress,
            };
            move_furnace_amount(&basis.viewer.inventory, &view, from, to, partial.single()).map(
                |(inventory, next)| {
                    (
                        inventory,
                        ContainerSlots::Furnace {
                            slots: [next.input, next.fuel_slot, next.output],
                            fuel: next.fuel,
                            progress: next.progress,
                        },
                    )
                },
            )
        }
    };
    let (inventory, slots) =
        computed.ok_or(TransferFailure::Refused(RejectReason::InvalidInput))?;
    commit(ctx, &basis.viewer, &basis.stored, inventory, slots)?;
    Ok(true)
}
/// Settles one container-view quick move, the exact `quickMoveChestStack` /
/// `quickMoveFurnaceStack` row: container sources credit through the pickup
/// order with the remainder kept at the source, and pack sources land by the
/// kind's target order.
pub(super) fn settle_quick(
    ctx: &mut TickContext<'_>,
    envelope: CommandEnvelope,
    reference: ContainerRef,
    source: StackSource,
) -> Result<bool, TransferFailure> {
    let basis = move_basis(ctx, envelope, reference)
        .ok_or(TransferFailure::Refused(RejectReason::InvalidInput))?;
    let from = source.slot() as usize;
    let computed = match &basis.stored.slots {
        ContainerSlots::Chest(cells) => quick_chest(&basis.viewer.inventory, cells, from)
            .map(|(inventory, cells)| (inventory, ContainerSlots::Chest(cells))),
        ContainerSlots::Furnace {
            slots,
            fuel,
            progress,
        } => {
            let view = FurnaceView {
                input: slots[0],
                fuel_slot: slots[1],
                output: slots[2],
                fuel: *fuel,
                progress: *progress,
            };
            quick_furnace(&basis.viewer.inventory, &view, from).map(|(inventory, next)| {
                (
                    inventory,
                    ContainerSlots::Furnace {
                        slots: [next.input, next.fuel_slot, next.output],
                        fuel: next.fuel,
                        progress: next.progress,
                    },
                )
            })
        }
    };
    let (inventory, slots) =
        computed.ok_or(TransferFailure::Refused(RejectReason::InvalidInput))?;
    commit(ctx, &basis.viewer, &basis.stored, inventory, slots)?;
    Ok(true)
}
/// Debits the current unified source and publishes a foot-position drop in
/// the same compound as the durable container touch.
pub(super) fn settle_drop(
    ctx: &mut TickContext<'_>,
    envelope: CommandEnvelope,
    reference: ContainerRef,
    source: StackSource,
) -> Result<PhaseReport, TransferFailure> {
    let basis = move_basis(ctx, envelope, reference)
        .ok_or(TransferFailure::Refused(RejectReason::InvalidInput))?;
    let slot = usize::from(source.slot());
    let mut inventory = basis.viewer.inventory;
    let mut slots = basis.stored.slots.clone();
    let held = match &mut slots {
        ContainerSlots::Chest(cells) => {
            let held = chest_slot(&inventory.slots, cells, slot)
                .ok_or(TransferFailure::Refused(RejectReason::InvalidSlot))?;
            if !set_chest_slot(&mut inventory.slots, cells, slot, ItemStack::default()) {
                return Err(TransferFailure::Refused(RejectReason::InvalidSlot));
            }
            held
        }
        ContainerSlots::Furnace {
            slots,
            fuel,
            progress,
        } => {
            let mut view = FurnaceView {
                input: slots[0],
                fuel_slot: slots[1],
                output: slots[2],
                fuel: *fuel,
                progress: *progress,
            };
            let held = furnace_slot(&inventory.slots, &view, slot)
                .ok_or(TransferFailure::Refused(RejectReason::InvalidSlot))?;
            if !set_furnace_slot(&mut inventory.slots, &mut view, slot, ItemStack::default()) {
                return Err(TransferFailure::Refused(RejectReason::InvalidSlot));
            }
            *slots = [view.input, view.fuel_slot, view.output];
            *fuel = view.fuel;
            *progress = view.progress;
            held
        }
    };
    if held.count == 0 {
        return Err(TransferFailure::Refused(RejectReason::InvalidSlot));
    }
    if !stacks_valid(&inventory, &slots) {
        return Err(TransferFailure::Refused(RejectReason::InvalidInput));
    }
    let batch =
        drops::prepare_player_drop_checked(ctx, basis.viewer.session, envelope.sequence(), held)
            .map_err(|error| match error {
                drops::PlayerDropFailure::Refused(reason) => TransferFailure::Refused(reason),
                drops::PlayerDropFailure::Trusted(error) => TransferFailure::Trusted(error),
            })?;
    let patch = InventoryPatch::try_new(basis.viewer.actor, basis.viewer.inventory, inventory)
        .map_err(TransferFailure::Trusted)?;
    let next = ContainerRecord {
        reference: basis.stored.reference,
        revision: basis.stored.revision,
        slots,
    };
    ctx.stage(RuleEffect::Compound(vec![
        RuleEffect::Inventory(patch),
        RuleEffect::Container {
            before: basis.stored,
            after: next,
        },
        RuleEffect::Drops(batch),
    ]))
    .map_err(TransferFailure::Trusted)?;
    ctx.record_inventory_publication_dirty(basis.viewer.session);
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}
/// Commits one computed settlement: the final validity sweep and the bench
/// repack preview run over the copies first, and only then do the inventory
/// patch and the container delta stage together. Staged container deltas are
/// what the serial reducer commits to world at overlay commit. An equal slot
/// record still stages a durable source touch for inventory-only transfers.
pub(super) fn commit(
    ctx: &mut TickContext<'_>,
    viewer: &ViewerBasis,
    stored: &ContainerRecord,
    inventory: InventoryRecord,
    slots: ContainerSlots,
) -> Result<(), TransferFailure> {
    if !stacks_valid(&inventory, &slots) {
        return Err(TransferFailure::Refused(RejectReason::InvalidInput));
    }
    if !crafting::can_repack(&inventory.slots, &inventory.crafting) {
        return Err(TransferFailure::Refused(RejectReason::InvalidInput));
    }
    let mut effects = Vec::with_capacity(2);
    if inventory != viewer.inventory {
        let patch = InventoryPatch::try_new(viewer.actor, viewer.inventory, inventory)
            .map_err(TransferFailure::Trusted)?;
        effects.push(RuleEffect::Inventory(patch));
    }
    let next = ContainerRecord {
        reference: stored.reference,
        revision: stored.revision,
        slots,
    };
    effects.push(RuleEffect::Container {
        before: stored.clone(),
        after: next,
    });
    // A rejected durable container write must not spend the source inventory.
    ctx.stage(RuleEffect::Compound(effects))
        .map_err(TransferFailure::Trusted)?;
    ctx.record_inventory_publication_dirty(viewer.session);
    Ok(())
}
/// Final validity sweep over the computed sides, the `Valid` conjunction the
/// Go transfer rows check before committing.
pub(super) fn stacks_valid(inventory: &InventoryRecord, slots: &ContainerSlots) -> bool {
    if !inventory.slots.iter().all(ItemStack::is_valid) {
        return false;
    }
    match slots {
        ContainerSlots::Chest(cells) => cells.iter().all(ItemStack::is_valid),
        ContainerSlots::Furnace { slots, .. } => slots.iter().all(ItemStack::is_valid),
    }
}
/// Whole-stack move inside the pack half of a container view, the exact
/// `core.Inventory.MoveStack` row the Go container rows reuse for
/// pack-internal ends: an empty target receives the whole stack, a same-item
/// target merges up to the cap with the remainder kept at the source, an
/// unlike target swaps, and an empty source or a full same-item target
/// refuses with zero change.
pub(super) fn move_whole(slots: &mut [ItemStack; INVENTORY_SLOTS], from: usize, to: usize) -> bool {
    stack_transfer::move_whole(slots, from, to)
}
/// Partial move inside the pack half of a container view, the exact
/// `core.Inventory.MoveStackAmount` row: an empty target inherits the source
/// item and durability before the capacity-truncated move, a same-item target
/// merges with the remainder kept at the source, and an unlike non-empty
/// target refuses because a partial move never swaps.
pub(super) fn move_amount(
    slots: &mut [ItemStack; INVENTORY_SLOTS],
    from: usize,
    to: usize,
    amount: u8,
) -> bool {
    stack_transfer::move_amount(slots, from, to, amount)
}
/// Derives the partial amount from the settlement-time source stack, the
/// exact `stackSplitAmount` row (`packages/server/sim/entity/container.go`):
/// a single move takes one, a half move takes the ceiling half, and an empty
/// source refuses. The amount is authority derived; no client count exists on
/// the wire.
pub(super) fn split_amount(source: ItemStack, single: bool) -> Option<u8> {
    stack_transfer::split_amount(source, single)
}
/// Merges one source stack into one target cell for whole moves, the exact
/// `mergeStacks` row (`packages/server/sim/entity/container.go`): an empty
/// target receives the whole stack, a same-item target merges up to the
/// target item's cap with the remainder kept at the source, an unlike target
/// swaps, and a full same-item target refuses.
pub(super) fn merge_stacks(source: ItemStack, target: ItemStack) -> Option<(ItemStack, ItemStack)> {
    stack_transfer::whole(source, target)
}
/// Merges at most `amount` items into one target cell for partial moves, the
/// exact `mergeStacksAmount` row: an empty target inherits the source item
/// and durability before the truncated move, a same-item target merges with
/// the remainder kept at the source, and an unlike non-empty target refuses
/// because a partial move never swaps.
pub(super) fn merge_stacks_amount(
    source: ItemStack,
    target: ItemStack,
    amount: u8,
) -> Option<(ItemStack, ItemStack)> {
    stack_transfer::partial(source, target, amount)
}
/// Reports whether one target cell can take a quick-move source and, when it
/// can, the landed cell plus the remainder, the exact `quickMoveMergeInto`
/// row (`packages/server/sim/entity/quick_move.go`): an empty cell migrates
/// the whole fitting stack with the source durability, a same-item non-full
/// cell merges, and the remainder drops its durability field exactly like the
/// Go row builds the bare item-count leftover.
pub(super) fn merge_into(source: ItemStack, target: ItemStack) -> Option<(ItemStack, ItemStack)> {
    let limit = domain::item_stack_limit(source.item)?;
    if target.item != ITEM_NONE && (target.item != source.item || target.count >= limit) {
        return None;
    }
    let mut landed = if target.item == ITEM_NONE {
        ItemStack {
            item: source.item,
            count: 0,
            durability: source.durability,
        }
    } else {
        target
    };
    let moved = source.count.min(limit - landed.count);
    landed.count += moved;
    let leftover = if source.count > moved {
        ItemStack {
            item: source.item,
            count: source.count - moved,
            durability: 0,
        }
    } else {
        ItemStack::default()
    };
    Some((landed, leftover))
}
