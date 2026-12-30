use domain::items::{ARMOR_SLOTS, MAX_ARMOR_POINTS, armor_slot_for_item, armor_toughness_for_item};
use domain::{Command, CommandEnvelope, RejectReason};
use storage::ItemStack;

use crate::contracts::{
    ActorKey, ActorLifecycle, DamageCause, InventoryPatch, InventoryRecord, PhaseReport, RuleCall,
    RuleEffect, RulePhase, ServerError, SessionKey,
};
use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::state::TickContext;

use crate::rules::combat;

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

fn sum_armor_toughness(
    worn: &[ItemStack; ARMOR_SLOTS],
    item_toughness: impl Fn(u16) -> f32,
) -> f32 {
    let mut total = 0.0_f32;
    for (slot, stack) in worn.iter().enumerate() {
        let mapped = armor_slot_for_item(stack.item).is_some_and(|(expected, _)| expected == slot);
        let intact = domain::durability_max(stack.item).is_some_and(|max| {
            stack.count >= 1 && stack.durability >= 1 && stack.durability <= max
        });
        if mapped && intact {
            total += item_toughness(stack.item);
        }
    }
    total
}

pub fn armor_toughness(worn: &[ItemStack; ARMOR_SLOTS]) -> f32 {
    sum_armor_toughness(worn, armor_toughness_for_item)
}

pub fn reduced_damage(damage: f32, points: u8) -> f32 {
    reduced_damage_with_toughness(damage, points, 0.0)
}

pub fn reduced_damage_with_toughness(damage: f32, points: u8, toughness: f32) -> f32 {
    combat::after_armor(damage, f32::from(points), toughness)
}

pub fn damage_armor_durability(worn: &mut [ItemStack; ARMOR_SLOTS], wear: u16) -> bool {
    if wear == 0 {
        return false;
    }
    let mut changed = false;
    for (slot, stack) in worn.iter_mut().enumerate() {
        let mapped = armor_slot_for_item(stack.item).is_some_and(|(expected, _)| expected == slot);
        let intact = domain::durability_max(stack.item)
            .is_some_and(|max| stack.durability >= 1 && stack.durability <= max);
        if !mapped || stack.count != 1 || !intact {
            continue;
        }
        if stack.durability <= wear {
            *stack = ItemStack::default();
        } else {
            stack.durability -= wear;
        }
        changed = true;
    }
    changed
}

fn wear_helmet(helmet: &mut ItemStack, wear: u16) -> bool {
    let is_helmet = armor_slot_for_item(helmet.item).is_some_and(|(slot, _)| slot == 0);
    let intact = domain::durability_max(helmet.item)
        .is_some_and(|max| helmet.durability >= 1 && helmet.durability <= max);
    if !is_helmet || helmet.count != 1 || !intact {
        return false;
    }
    if wear > 0 {
        if helmet.durability <= wear {
            *helmet = ItemStack::default();
        } else {
            helmet.durability -= wear;
        }
    }
    true
}

pub fn settle_damage(
    cause: DamageCause,
    mut damage: f32,
    points: u8,
    worn: &mut [ItemStack; ARMOR_SLOTS],
) -> f32 {
    if cause == DamageCause::FallingBlock {
        if !damage.is_finite() || damage <= 0.0 {
            return 0.0;
        }
        let has_helmet = armor_slot_for_item(worn[0].item).is_some_and(|(slot, _)| slot == 0)
            && worn[0].count == 1
            && domain::durability_max(worn[0].item)
                .is_some_and(|max| worn[0].durability >= 1 && worn[0].durability <= max);
        if has_helmet {
            damage *= 0.75;
            wear_helmet(&mut worn[0], combat::armor_wear_amount(damage));
        }
        let remaining_points = armor_points(worn);
        let toughness = armor_toughness(worn);
        if remaining_points > 0 {
            damage_armor_durability(worn, combat::armor_wear_amount(damage));
        }
        return reduced_damage_with_toughness(damage, remaining_points, toughness);
    }
    if !matches!(
        cause,
        DamageCause::Melee | DamageCause::Projectile | DamageCause::Explosion
    ) {
        return damage;
    }
    if !damage.is_finite() || damage <= 0.0 {
        return 0.0;
    }
    let toughness = armor_toughness(worn);
    if points > 0 {
        damage_armor_durability(worn, combat::armor_wear_amount(damage));
    }
    reduced_damage_with_toughness(damage, points, toughness)
}

fn equip_armor(record: &mut InventoryRecord) -> bool {
    let selected = usize::from(record.selected.get());
    let Some((slot, _points)) = armor_slot_for_item(record.slots[selected].item) else {
        return false;
    };
    if record.slots[selected].count != 1 {
        return false;
    }
    std::mem::swap(&mut record.armor[slot], &mut record.slots[selected]);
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
    let before = ctx
        .read()
        .inventory(actor)
        .ok_or(ServerError::Internal {
            invariant: "inventory admission owner",
        })?
        .clone();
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
    let before = ctx
        .read()
        .inventory(actor)
        .ok_or(ServerError::InvalidInput { field: "session" })?
        .clone();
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
    let mut after = before.clone();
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
        stage_inventory_change(ctx, actor, before.clone(), after.clone())?;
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
        let current = before.clone().with_selected(HotbarSlot::new(2).unwrap());
        let after = before.clone().with_selected(HotbarSlot::new(1).unwrap());
        context.preload_inventory(actor, current.clone());
        assert_eq!(
            stage_inventory_change(&mut context, actor, before.clone(), after.clone()),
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
        let after = before.clone().with_selected(HotbarSlot::new(1).unwrap());
        assert_eq!(
            stage_inventory_change(&mut context, actor, before, after),
            Err(ServerError::Internal {
                invariant: "inventory patch"
            })
        );
        assert!(context.events().is_empty());
    }

    fn armor_piece(item: u16, count: u8, durability: u16) -> ItemStack {
        ItemStack {
            components: None,
            item,
            count,
            durability,
        }
    }

    #[test]
    fn armor_toughness_filters_slot_and_integrity_and_sums_intact_pieces() {
        use domain::items::{
            ITEM_IRON_BOOTS, ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET, ITEM_IRON_LEGGINGS, ITEM_STONE,
        };

        let empty = [ItemStack::EMPTY; ARMOR_SLOTS];
        assert_eq!(armor_toughness(&empty), 0.0);

        let full_iron = [
            armor_piece(ITEM_IRON_HELMET, 1, 165),
            armor_piece(ITEM_IRON_CHESTPLATE, 1, 240),
            armor_piece(ITEM_IRON_LEGGINGS, 1, 225),
            armor_piece(ITEM_IRON_BOOTS, 1, 195),
        ];
        assert_eq!(armor_toughness(&full_iron), 0.0);

        let two_per_piece = |item| match item {
            ITEM_IRON_HELMET | ITEM_IRON_CHESTPLATE | ITEM_IRON_LEGGINGS | ITEM_IRON_BOOTS => 2.0,
            _ => 9.0,
        };
        assert_eq!(sum_armor_toughness(&full_iron, two_per_piece), 8.0);

        let mixed_invalid = [
            armor_piece(ITEM_IRON_HELMET, 1, 0),
            armor_piece(ITEM_IRON_HELMET, 1, 165),
            armor_piece(ITEM_IRON_LEGGINGS, 0, 225),
            armor_piece(ITEM_IRON_BOOTS, 1, 196),
        ];
        assert_eq!(sum_armor_toughness(&mixed_invalid, two_per_piece), 0.0);

        let partial_valid = [
            ItemStack::default(),
            armor_piece(ITEM_IRON_CHESTPLATE, 1, 1),
            armor_piece(ITEM_STONE, 1, 0),
            armor_piece(ITEM_IRON_BOOTS, 1, 195),
        ];
        assert_eq!(sum_armor_toughness(&partial_valid, two_per_piece), 4.0);
    }

    #[test]
    fn reduced_damage_applies_nonzero_toughness_per_horizon_formula() {
        assert!((reduced_damage(20.0, 20) - 12.0).abs() < 1e-5);
        assert!((reduced_damage_with_toughness(20.0, 20, 0.0) - 12.0).abs() < 1e-5);
        assert!((reduced_damage_with_toughness(20.0, 20, 8.0) - 8.0).abs() < 1e-5);
        assert!((reduced_damage_with_toughness(20.0, 20, 12.0) - 7.2).abs() < 1e-5);
    }

    #[test]
    fn settle_damage_reduces_melee_and_projectile_and_leaves_fall_unreduced() {
        use domain::items::{
            ITEM_IRON_BOOTS, ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET, ITEM_IRON_LEGGINGS,
        };

        let full_iron = [
            armor_piece(ITEM_IRON_HELMET, 1, 165),
            armor_piece(ITEM_IRON_CHESTPLATE, 1, 240),
            armor_piece(ITEM_IRON_LEGGINGS, 1, 225),
            armor_piece(ITEM_IRON_BOOTS, 1, 195),
        ];

        let mut melee = full_iron.clone();
        let melee_out = settle_damage(DamageCause::Melee, 10.0, 15, &mut melee);
        assert!((melee_out - 6.0).abs() < 1e-5);
        assert_eq!(melee[0].durability, 163);
        assert_eq!(melee[1].durability, 238);

        let mut projectile = full_iron.clone();
        let projectile_out = settle_damage(DamageCause::Projectile, 8.0, 15, &mut projectile);
        assert!((projectile_out - 4.48).abs() < 1e-5);
        assert_eq!(projectile[0].durability, 163);

        let mut explosion = full_iron.clone();
        let explosion_out = settle_damage(DamageCause::Explosion, 12.0, 15, &mut explosion);
        assert!((explosion_out - reduced_damage(12.0, 15)).abs() < 1e-5);
        assert_eq!(explosion[0].durability, 162);

        let mut fall = full_iron.clone();
        let fall_out = settle_damage(DamageCause::Fall, 6.0, 15, &mut fall);
        assert_eq!(fall_out, 6.0);
        assert_eq!(fall, full_iron);
    }

    #[test]
    fn settle_damage_falling_block_applies_helmet_reduction_wear_and_break() {
        use domain::items::{ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET};

        let mut helmet_only = [
            armor_piece(ITEM_IRON_HELMET, 1, 165),
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
        ];
        let dealt = settle_damage(DamageCause::FallingBlock, 8.0, 2, &mut helmet_only);
        assert!(
            (dealt - reduced_damage(6.0, 2)).abs() < 1e-5,
            "expected 25% helmet reduction then 2 armor points, got {dealt}"
        );
        assert_eq!(helmet_only[0].durability, 163);

        let mut brittle_helmet = [
            armor_piece(ITEM_IRON_HELMET, 1, 1),
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
        ];
        let brittle_dealt = settle_damage(DamageCause::FallingBlock, 8.0, 2, &mut brittle_helmet);
        assert!((brittle_dealt - 6.0).abs() < 1e-5);
        assert_eq!(brittle_helmet[0], ItemStack::default());

        let mut chest_only = [
            ItemStack::default(),
            armor_piece(ITEM_IRON_CHESTPLATE, 1, 240),
            ItemStack::default(),
            ItemStack::default(),
        ];
        let chest_dealt = settle_damage(DamageCause::FallingBlock, 8.0, 6, &mut chest_only);
        assert!((chest_dealt - reduced_damage(8.0, 6)).abs() < 1e-5);
        assert_eq!(chest_only[1].durability, 238);

        assert_eq!(
            settle_damage(DamageCause::FallingBlock, 0.0, 6, &mut chest_only),
            0.0
        );
        assert_eq!(
            settle_damage(DamageCause::FallingBlock, f32::NAN, 6, &mut chest_only),
            0.0
        );
    }
}
