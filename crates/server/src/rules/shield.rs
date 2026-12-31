use domain::CooldownGroup;
use domain::combat::shield_blocks_horizontal;
use domain::items::{ITEM_SHIELD, SHIELD_RAISE_DELAY_TICKS, durability_max, shield_wear_amount};
use storage::ItemStack;

use crate::core::contracts::{ActorKey, ActorRuntime, InventoryRecord};
use crate::core::state::AuthorityReadView;
use crate::rules::cooldowns;

pub struct ShieldBlockResult {
    pub inventory_changed: bool,
    pub disabled_cooldown: Option<(CooldownGroup, u32)>,
}

pub fn is_raising_shield(runtime: &ActorRuntime) -> bool {
    runtime
        .eating
        .is_some_and(|progress| progress.item == ITEM_SHIELD)
}

pub fn is_intact_shield(stack: &ItemStack) -> bool {
    stack.item == ITEM_SHIELD
        && stack.count == 1
        && durability_max(ITEM_SHIELD)
            .is_some_and(|max| stack.durability >= 1 && stack.durability <= max)
}

pub fn is_blocking_ready(
    view: &AuthorityReadView<'_>,
    actor: ActorKey,
    runtime: &ActorRuntime,
    inventory: &InventoryRecord,
) -> bool {
    let Some(progress) = runtime.eating else {
        return false;
    };
    if progress.item != ITEM_SHIELD
        || progress.ticks < u16::from(SHIELD_RAISE_DELAY_TICKS)
        || progress.slot != inventory.selected
    {
        return false;
    }
    let stack = &inventory.slots[usize::from(inventory.selected.get())];
    is_intact_shield(stack) && !cooldowns::is_storage_stack_on_cooldown(view, actor, stack)
}

/// Clears food/drink consumption on unblocked damage while leaving a raised shield active.
pub fn clear_consumable_use(runtime: &mut ActorRuntime) {
    if !is_raising_shield(runtime) {
        runtime.eating = None;
    }
}

/// Attempts to block a horizontal attack with the defender's raised shield.
/// Applies shield wear, breaks to empty at zero durability, and disables on axe hits.
#[allow(clippy::too_many_arguments)]
pub fn try_block_attack(
    view: &AuthorityReadView<'_>,
    actor: ActorKey,
    defender_yaw: f32,
    incoming_dx: f32,
    incoming_dz: f32,
    raw_damage: f32,
    disable_ticks: u32,
    runtime: &mut ActorRuntime,
    inventory: &mut InventoryRecord,
) -> Option<ShieldBlockResult> {
    if !is_blocking_ready(view, actor, runtime, inventory)
        || !shield_blocks_horizontal(defender_yaw, incoming_dx, incoming_dz)
    {
        return None;
    }
    let slot = usize::from(inventory.selected.get());
    let stack = &mut inventory.slots[slot];
    let components = stack.components.clone();
    let wear = shield_wear_amount(raw_damage);
    let mut inventory_changed = false;
    if wear > 0 {
        if stack.durability <= wear {
            *stack = ItemStack::EMPTY;
            runtime.eating = None;
        } else {
            stack.durability -= wear;
        }
        inventory_changed = true;
    }
    let mut disabled_cooldown = None;
    if disable_ticks > 0 {
        runtime.eating = None;
        if let Some(group) =
            CooldownGroup::for_item_and_components(ITEM_SHIELD, components.as_deref())
            && runtime
                .item_cooldowns
                .add(group.clone(), disable_ticks)
                .is_ok()
        {
            disabled_cooldown = Some((group, disable_ticks));
        }
    }
    Some(ShieldBlockResult {
        inventory_changed,
        disabled_cooldown,
    })
}
