use domain::blocks::{BlockId, block_id};
use domain::{SurvivalState, SurvivalStateParts};

use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, DamageCause, FallingBlockRecord, InventoryPatch,
    RuleEffect, ServerError, SessionKey,
};
use crate::core::state::TickContext;
use crate::rules::combat;
use crate::rules::inventory;
use crate::rules::mobs::{PassiveKind, actor_hitbox, roll_f32, splitmix64};

const WEAR_SALT: u64 = 0x414e_5649_4c57_4541;
const HALF_WIDTH: f32 = 0.49;
const HEIGHT: f32 = 0.98;

fn intersects(fb_pos: [f32; 3], actor_feet: [f32; 3], half_width: f32, height: f32) -> bool {
    let fb_min = [fb_pos[0] - HALF_WIDTH, fb_pos[1], fb_pos[2] - HALF_WIDTH];
    let fb_max = [
        fb_pos[0] + HALF_WIDTH,
        fb_pos[1] + HEIGHT,
        fb_pos[2] + HALF_WIDTH,
    ];
    let a_min = [
        actor_feet[0] - half_width,
        actor_feet[1],
        actor_feet[2] - half_width,
    ];
    let a_max = [
        actor_feet[0] + half_width,
        actor_feet[1] + height,
        actor_feet[2] + half_width,
    ];
    fb_min[0] < a_max[0]
        && fb_max[0] > a_min[0]
        && fb_min[1] < a_max[1]
        && fb_max[1] > a_min[1]
        && fb_min[2] < a_max[2]
        && fb_max[2] > a_min[2]
}

fn survival_with_health(
    previous: SurvivalState,
    health: u8,
    armor_points: u8,
) -> Result<SurvivalState, ServerError> {
    SurvivalState::try_new(SurvivalStateParts {
        health,
        oxygen: previous.oxygen(),
        hunger: previous.hunger(),
        saturation_zero: previous.saturation_zero(),
        armor_points,
        attack_ticker: previous.attack_ticker(),
        freeze_ticks: previous.freeze_ticks(),
    })
    .map_err(|_| ServerError::Internal {
        invariant: "falling block impact survival",
    })
}

fn hurt_actor(
    ctx: &mut TickContext<'_>,
    target: ActorKey,
    amount: f32,
    damaged_players: &mut Vec<SessionKey>,
) -> Result<(), ServerError> {
    let (effects, dirty_session, damaged_session) = {
        let view = ctx.read();
        let Some(mut actor) = view.actor(target).cloned() else {
            return Ok(());
        };
        if actor.lifecycle != ActorLifecycle::Active || actor.survival.health() == 0 {
            return Ok(());
        }
        let mut target_runtime = view.runtime(target).cloned();
        let live_hurt_cooldown = match &actor.body {
            ActorBody::Hostile(body) => u32::from(body.hurt_cooldown),
            _ => target_runtime.as_ref().map_or(0, |rt| rt.hurt_cooldown),
        };
        let live_last_hurt = target_runtime
            .as_ref()
            .map_or(0.0, |rt| rt.combat.last_hurt);
        let Some(gate) = combat::evaluate_hurt(amount, live_hurt_cooldown, live_last_hurt) else {
            return Ok(());
        };

        let mut parts = Vec::with_capacity(3);
        let mut dirty_session = None;
        let mut damaged_session = None;
        match (&target, &mut actor.body) {
            (ActorKey::Player(session), ActorBody::Player(body)) => {
                let Some(current) = view.inventory(target).copied() else {
                    return Ok(());
                };
                let mut updated = current;
                let points = inventory::armor_points(&current.armor);
                let effective = inventory::settle_damage(
                    DamageCause::FallingBlock,
                    gate.damage,
                    points,
                    &mut updated.armor,
                );
                let current_health =
                    domain::survival::resolve_health(body.health, actor.survival.health());
                let new_health =
                    (current_health - effective).clamp(0.0, domain::survival::MAX_HEALTH);
                let health = domain::survival::health_to_wire(new_health);
                actor.survival = survival_with_health(
                    actor.survival,
                    health,
                    inventory::armor_points(&updated.armor),
                )?;
                body.health = new_health;
                body.armor = updated.armor;
                parts.push(RuleEffect::Actor(actor));
                if updated != current {
                    dirty_session = Some(*session);
                    parts.push(RuleEffect::Inventory(InventoryPatch {
                        actor: target,
                        before: current,
                        after: updated,
                    }));
                }
                if let Some(mut runtime) = target_runtime.take() {
                    if gate.fresh {
                        runtime.eating = None;
                        runtime.bow = None;
                    }
                    runtime.hurt_cooldown = gate.next_cooldown;
                    runtime.combat.last_hurt = gate.next_last_hurt;
                    parts.push(RuleEffect::Runtime(runtime));
                }
                if effective > 0.0 {
                    damaged_session = Some(*session);
                }
            }
            (ActorKey::Hostile(_), ActorBody::Hostile(body)) => {
                let current =
                    domain::survival::resolve_health(body.health, actor.survival.health());
                let new_health = (current - gate.damage).clamp(0.0, domain::survival::MAX_HEALTH);
                let health = domain::survival::health_to_wire(new_health);
                actor.survival =
                    survival_with_health(actor.survival, health, actor.survival.armor_points())?;
                body.health = new_health;
                body.hurt_cooldown = gate.next_cooldown as u8;
                body.no_action_ticks = 0;
                parts.push(RuleEffect::Actor(actor));
                if let Some(mut runtime) = target_runtime.take() {
                    runtime.combat.last_hurt = gate.next_last_hurt;
                    if let ActorAux::Hostile(aux) = &mut runtime.aux {
                        aux.no_action_ticks = 0;
                    }
                    parts.push(RuleEffect::Runtime(runtime));
                }
            }
            (ActorKey::Passive(_), ActorBody::Passive(body)) => {
                let max_health = PassiveKind::from_wire(body.kind)
                    .unwrap_or(PassiveKind::Cow)
                    .profile()
                    .max_health;
                let current =
                    domain::survival::resolve_health(body.health, actor.survival.health());
                let new_health = (current - gate.damage).clamp(0.0, max_health);
                let health = domain::survival::health_to_wire(new_health);
                actor.survival =
                    survival_with_health(actor.survival, health, actor.survival.armor_points())?;
                body.health = new_health;
                parts.push(RuleEffect::Actor(actor));
                if let Some(mut runtime) = target_runtime.take() {
                    if let ActorAux::Passive(aux) = &mut runtime.aux
                        && gate.fresh
                    {
                        let hurt_tick = view
                            .environment()
                            .map_or_else(|| view.tick(), |env| env.world_time);
                        aux.last_hurt_tick = Some(hurt_tick);
                        aux.panic_target = None;
                        aux.no_action_ticks = 0;
                    }
                    runtime.hurt_cooldown = gate.next_cooldown;
                    runtime.combat.last_hurt = gate.next_last_hurt;
                    parts.push(RuleEffect::Runtime(runtime));
                }
            }
            _ => return Ok(()),
        }
        (parts, dirty_session, damaged_session)
    };

    ctx.stage(RuleEffect::Compound(effects))
        .map_err(|_| ServerError::Internal {
            invariant: "falling block impact stage",
        })?;
    if let Some(session) = dirty_session {
        ctx.record_inventory_publication_dirty(session);
    }
    if let Some(session) = damaged_session
        && !damaged_players.contains(&session)
    {
        damaged_players.push(session);
    }
    Ok(())
}

/// Applies landing impact damage to intersecting living actors and advances
/// anvil wear deterministically when an anvil or stalactite hits the ground.
pub(super) fn settle_impact(
    ctx: &mut TickContext<'_>,
    tick: u64,
    record: &mut FallingBlockRecord,
    next_pos: [f32; 3],
    fall_distance: f32,
    damaged_players: &mut Vec<SessionKey>,
) -> Result<(), ServerError> {
    let Some(per_dist) = record.hurt_per_distance else {
        return Ok(());
    };
    let steps = (f64::from(fall_distance) - 1.0).ceil() as i32;
    if steps < 0 {
        return Ok(());
    }
    let amount = ((steps as f32 * per_dist).floor()).min(record.hurt_max);
    if amount <= 0.0 {
        return Ok(());
    }

    let targets = {
        let view = ctx.read();
        let mut hits: Vec<(u8, u64, ActorKey)> = Vec::new();
        for actor in view.actors() {
            if actor.lifecycle != ActorLifecycle::Active
                || actor.dimension != record.dimension
                || actor.survival.health() == 0
            {
                continue;
            }
            let (rank, id) = match actor.key {
                ActorKey::Player(session) => (1, session.get()),
                ActorKey::Hostile(id) => (2, id.get()),
                ActorKey::Passive(id) => (3, id.get()),
                ActorKey::Companion(_) => continue,
            };
            let hitbox = actor_hitbox(&view, actor);
            if intersects(
                next_pos,
                actor.motion.position().get(),
                hitbox.half_width,
                hitbox.height,
            ) {
                hits.push((rank, id, actor.key));
            }
        }
        hits.sort_unstable_by_key(|(rank, id, _)| (*rank, *id));
        hits
    };

    for (_, _, target) in targets {
        hurt_actor(ctx, target, amount, damaged_players)?;
    }

    if block_id(record.block_state).is_some_and(BlockId::is_anvil) {
        let wear_chance = 0.05 + steps as f32 * 0.05;
        let seed = ctx.read().environment().map_or(0, |env| env.seed as u64);
        let roll = roll_f32(splitmix64(seed ^ WEAR_SALT ^ tick ^ record.id.get()));
        if roll < wear_chance {
            if let Some(worn) = world::wear_anvil_state(record.block_state) {
                record.block_state = worn;
            } else {
                record.cancel_drop = true;
            }
        }
    }
    Ok(())
}
