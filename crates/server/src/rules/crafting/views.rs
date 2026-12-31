use super::*;

pub(crate) fn add_stack(
    slots: &[ItemStack; 36],
    source: ItemStack,
) -> ([ItemStack; 36], ItemStack) {
    crate::rules::menu::transfer::insert_into_inventory(slots.clone(), source)
}

pub(crate) fn can_repack(slots: &[ItemStack; 36], grid: &[ItemStack; CRAFTING_GRID_SLOTS]) -> bool {
    let mut staged = slots.clone();
    for stack in grid {
        if stack.item == ITEM_NONE {
            continue;
        }
        let (next, leftover) = add_stack(&staged, stack.clone());
        if leftover.count != 0 {
            return false;
        }
        staged = next;
    }
    true
}

#[cfg(test)]
use crate::contracts::InventoryRecord;

#[cfg(test)]
pub(super) fn stage_patch(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    before: InventoryRecord,
    after: InventoryRecord,
) -> Result<(), ServerError> {
    if after == before {
        return Ok(());
    }
    let patch =
        InventoryPatch::try_new(actor, before, after).map_err(|_| ServerError::Internal {
            invariant: "crafting patch",
        })?;
    ctx.stage(RuleEffect::Inventory(patch))
        .map_err(|_| ServerError::Internal {
            invariant: "crafting staging",
        })
}

pub(super) fn applied_report() -> PhaseReport {
    PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    }
}
