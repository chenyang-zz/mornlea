use super::*;
use crate::contracts::InventoryRecord;
use crate::core::contracts::ActorRuntime;
use crate::rules::cooldowns;
use crate::rules::shield::ShieldBlockResult;

pub(super) enum IntentSettlement {
    Rejected,
    Damaged,
    Blocked,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn settle_blocked_melee(
    ctx: &mut TickContext<'_>,
    attacker: &mut ActorRecord,
    victim: &ActorRecord,
    attacker_runtime: Option<ActorRuntime>,
    attacker_inventory: Option<InventoryRecord>,
    victim_runtime: ActorRuntime,
    victim_before: InventoryRecord,
    victim_after: InventoryRecord,
    frozen_attacker: &FrozenActor,
    frozen_victim: &FrozenActor,
    intent: &Intent,
    block: ShieldBlockResult,
) -> Result<IntentSettlement, ServerError> {
    let ActorKey::Player(victim_session) = frozen_victim.key else {
        return Err(ServerError::Internal {
            invariant: "shield block victim owner",
        });
    };
    let mut parts = Vec::with_capacity(6);
    let mut dirty_sessions = Vec::with_capacity(2);
    if block.inventory_changed {
        dirty_sessions.push(victim_session);
        parts.push(RuleEffect::Inventory(InventoryPatch {
            actor: frozen_victim.key,
            before: victim_before,
            after: victim_after,
        }));
    }
    let disabled_cooldown = block.disabled_cooldown;
    parts.push(RuleEffect::Runtime(victim_runtime));

    let pushed = combat::apply_knockback(
        attacker.motion.velocity().get(),
        attacker.motion.on_ground(),
        0.5,
        frozen_victim.position,
        frozen_attacker.position,
        victim.look.yaw(),
    );
    attacker.motion = MotionState::new(MotionStateParts {
        position: attacker.motion.position(),
        velocity: FiniteVec3::try_new(pushed).map_err(|_| ServerError::Internal {
            invariant: "shield block attacker knockback",
        })?,
        on_ground: attacker.motion.on_ground(),
    });

    match (&mut attacker.body, frozen_attacker.key) {
        (ActorBody::Player(body), ActorKey::Player(attacker_session)) => {
            let mut runtime = attacker_runtime.ok_or(ServerError::Internal {
                invariant: "combat attacker runtime",
            })?;
            let before = attacker_inventory.ok_or(ServerError::Internal {
                invariant: "combat attacker inventory",
            })?;
            let mut after = before.clone();
            runtime.combat.attack_ticker = 0;
            runtime.combat.attack_item = frozen_attacker.selected.item;
            runtime.combat.primary_held = true;
            let mut food = crate::rules::player_survival::FoodData {
                food: attacker.survival.hunger(),
                saturation: runtime.saturation,
                exhaustion: runtime.exhaustion,
                timer: runtime.food_timer,
            };
            food.add_exhaustion(crate::rules::player_survival::MELEE_EXHAUSTION);
            runtime.exhaustion = food.exhaustion;
            runtime.saturation = food.saturation;
            body.hunger = food.food;
            body.saturation = food.saturation;
            body.exhaustion = food.exhaustion;
            attacker.survival = SurvivalState::try_new(SurvivalStateParts {
                health: attacker.survival.health(),
                oxygen: attacker.survival.oxygen(),
                hunger: food.food,
                saturation_zero: food.saturation == 0.0,
                armor_points: attacker.survival.armor_points(),
                attack_ticker: attacker.survival.attack_ticker(),
                freeze_ticks: attacker.survival.freeze_ticks(),
            })
            .map_err(|_| ServerError::Internal {
                invariant: "combat exhaustion",
            })?;
            let stats = combat::weapon_stats(frozen_attacker.selected.item);
            if stats.durability_wear > 0 && after.slots[frozen_attacker.selected_slot].count == 1 {
                let tool = &mut after.slots[frozen_attacker.selected_slot];
                if tool.durability > stats.durability_wear {
                    tool.durability -= stats.durability_wear;
                } else if let Some(broken) = combat::broken_weapon_item(tool.item) {
                    tool.item = broken;
                    tool.durability = 0;
                    tool.components = None;
                }
            }
            if after != before {
                dirty_sessions.push(attacker_session);
            }
            parts.push(RuleEffect::Actor(attacker.clone()));
            parts.push(RuleEffect::Inventory(InventoryPatch {
                actor: frozen_attacker.key,
                before,
                after,
            }));
            parts.push(RuleEffect::Runtime(runtime));
        }
        (ActorBody::Hostile(body), ActorKey::Hostile(_)) => {
            body.attack_cooldown = 20;
            body.no_action_ticks = 0;
            body.velocity = pushed;
            parts.push(RuleEffect::Actor(attacker.clone()));
            if let Some(mut runtime) = ctx.read().runtime(frozen_attacker.key).cloned() {
                if let ActorAux::Hostile(aux) = &mut runtime.aux {
                    aux.no_action_ticks = 0;
                }
                parts.push(RuleEffect::Runtime(runtime));
            }
        }
        _ => return Ok(IntentSettlement::Rejected),
    }

    ctx.stage(RuleEffect::Compound(parts))
        .map_err(|_| ServerError::Internal {
            invariant: "shield block stage",
        })?;
    for session in dirty_sessions {
        ctx.record_inventory_publication_dirty(session);
    }
    if let Some((group, duration_ticks)) = disabled_cooldown {
        cooldowns::emit_cooldown(ctx, victim_session, group, duration_ticks)?;
    }
    if intent.player_attack {
        ctx.suppress_mining(frozen_attacker.key)?;
    }
    Ok(IntentSettlement::Blocked)
}
