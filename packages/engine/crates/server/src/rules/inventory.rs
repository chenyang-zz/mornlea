//! Inventory authority for hotbar selection, in-world armor equip, and armor damage settlement.

use domain::items::{ARMOR_SLOTS, MAX_ARMOR_POINTS, armor_slot_for_item};
use domain::{Command, CommandEnvelope, RejectReason};
use storage::ItemStack;

use crate::contracts::{
    ActorKey, ActorLifecycle, DamageCause, InventoryPatch, InventoryRecord, PhaseReport, RuleCall,
    RuleEffect, RulePhase, ServerError, SessionKey,
};
use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::state::TickContext;

pub fn armor_points(worn: &[ItemStack; ARMOR_SLOTS]) -> u8 {
    let mut total: u16 = 0;
    for stack in worn {
        let Some((_, points)) = armor_slot_for_item(stack.item) else {
            continue;
        };
        let intact = domain::durability_max(stack.item).is_some_and(|max| {
            stack.count >= 1 && stack.durability >= 1 && stack.durability <= max
        });
        if intact {
            total += u16::from(points);
        }
    }
    total.min(u16::from(MAX_ARMOR_POINTS)) as u8
}

pub fn reduced_damage(damage: i32, points: u8) -> i32 {
    if damage <= 0 {
        return 0;
    }
    let scaled = i64::from(damage) * (100 - 4 * i64::from(points)) / 100;
    if scaled < 1 {
        return 1;
    }
    i32::try_from(scaled).unwrap_or(damage)
}

pub fn consume_armor_durability(worn: &mut [ItemStack; ARMOR_SLOTS]) -> bool {
    let mut changed = false;
    for (slot, stack) in worn.iter_mut().enumerate() {
        let mapped = armor_slot_for_item(stack.item).is_some_and(|(expected, _)| expected == slot);
        let intact = domain::durability_max(stack.item)
            .is_some_and(|max| stack.durability >= 1 && stack.durability <= max);
        if !mapped || stack.count != 1 || !intact {
            continue;
        }
        if stack.durability <= 1 {
            *stack = ItemStack::default();
        } else {
            stack.durability -= 1;
        }
        changed = true;
    }
    changed
}

pub fn settle_damage(
    cause: DamageCause,
    damage: i32,
    points: u8,
    worn: &mut [ItemStack; ARMOR_SLOTS],
) -> i32 {
    if !matches!(cause, DamageCause::Melee | DamageCause::Projectile) {
        return damage;
    }
    let effective = reduced_damage(damage, points);
    if points > 0 && effective < damage {
        consume_armor_durability(worn);
    }
    effective
}

fn equip_armor(record: &mut InventoryRecord) -> bool {
    let selected = usize::from(record.selected.get());
    let stack = record.slots[selected];
    let Some((slot, _points)) = armor_slot_for_item(stack.item) else {
        return false;
    };
    if stack.count != 1 {
        return false;
    }
    let worn = record.armor[slot];
    record.armor[slot] = stack;
    record.slots[selected] = worn;
    true
}

pub(crate) fn admit_command(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    if !matches!(envelope.command(), Command::EquipArmor) {
        return Ok(CommandDisposition::Unowned);
    }
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "inventory admission session",
    })?;
    let actor = ActorKey::Player(session);
    if !ctx
        .read()
        .actor(actor)
        .is_some_and(|record| record.lifecycle == ActorLifecycle::Active)
    {
        return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
    }
    let before = *ctx.read().inventory(actor).ok_or(ServerError::Internal {
        invariant: "inventory admission owner",
    })?;
    settle_owned(ctx, envelope, session, before)
}

fn stage_inventory_change(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    before: InventoryRecord,
    after: InventoryRecord,
) -> Result<(), ServerError> {
    let patch =
        InventoryPatch::try_new(actor, before, after).map_err(|_| ServerError::Internal {
            invariant: "inventory patch",
        })?;
    ctx.stage(RuleEffect::Inventory(patch))
        .map_err(|_| ServerError::Internal {
            invariant: "inventory staging",
        })
}

pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::PlayerCommand {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    let envelope = call
        .command
        .ok_or(ServerError::InvalidInput { field: "command" })?;
    let session = SessionKey::from_raw(envelope.session())
        .ok_or(ServerError::InvalidInput { field: "session" })?;
    let actor = ActorKey::Player(session);
    let before = *ctx
        .read()
        .inventory(actor)
        .ok_or(ServerError::InvalidInput { field: "session" })?;
    match settle_owned(ctx, envelope, session, before)? {
        CommandDisposition::Settled(report) => Ok(report),
        CommandDisposition::Refused(_) => Err(ServerError::InvalidInput { field: "inventory" }),
        CommandDisposition::Unowned => Err(ServerError::InvalidInput { field: "command" }),
    }
}

fn settle_owned(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
    session: SessionKey,
    before: InventoryRecord,
) -> CommandResult {
    let actor = ActorKey::Player(session);
    let mut after = before;
    let settled = match envelope.command() {
        Command::SelectHotbar(slot) => {
            after.selected = slot;
            true
        }
        Command::EquipArmor => equip_armor(&mut after),
        _ => return Ok(CommandDisposition::Unowned),
    };
    if !settled {
        return Ok(CommandDisposition::Refused(
            if matches!(envelope.command(), Command::EquipArmor) {
                RejectReason::NotArmor
            } else {
                RejectReason::InvalidInput
            },
        ));
    }
    if after != before {
        stage_inventory_change(ctx, actor, before, after)?;
    }
    if after != before || matches!(envelope.command(), Command::EquipArmor) {
        ctx.record_inventory_publication_dirty(session);
    }
    Ok(CommandDisposition::Settled(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{ServerLimits, TickBudget};
    use crate::state::AuthorityState;
    use domain::{HostileId, HotbarSlot};

    fn authority() -> AuthorityState {
        AuthorityState::try_new(
            ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            7,
        )
        .unwrap()
    }

    #[test]
    fn inventory_stale_patch_remains_hard_and_preserves_current_owner() {
        let mut authority = authority();
        let mut context = TickContext::harness(&mut authority, TickBudget::full());
        let actor = ActorKey::Player(SessionKey::from_raw(1).unwrap());
        let before = InventoryRecord::empty();
        let current = before.with_selected(HotbarSlot::new(2).unwrap());
        let after = before.with_selected(HotbarSlot::new(1).unwrap());
        context.preload_inventory(actor, current);
        assert_eq!(
            stage_inventory_change(&mut context, actor, before, after),
            Err(ServerError::Internal {
                invariant: "inventory staging"
            })
        );
        assert_eq!(context.read().inventory(actor), Some(&current));
        assert!(context.events().is_empty());
    }

    #[test]
    fn inventory_non_owner_patch_remains_hard_before_staging() {
        let mut authority = authority();
        let mut context = TickContext::harness(&mut authority, TickBudget::full());
        let actor = ActorKey::Hostile(HostileId::try_new(1).unwrap());
        let before = InventoryRecord::empty();
        let after = before.with_selected(HotbarSlot::new(1).unwrap());
        assert_eq!(
            stage_inventory_change(&mut context, actor, before, after),
            Err(ServerError::Internal {
                invariant: "inventory patch"
            })
        );
        assert!(context.events().is_empty());
    }
}
