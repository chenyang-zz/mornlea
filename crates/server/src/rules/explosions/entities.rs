use domain::{
    CombatHit, CombatTarget, Event, EventRecipient, FiniteVec3, MotionState, MotionStateParts,
    RoutedEvent, SurvivalState, SurvivalStateParts,
};

use super::non_actors::{destroy_drops_in_reach, push_primed_tnts};
use super::rays::seen_percent;
use super::{ExplosionSource, ExplosionSpec};
use crate::core::actor_motion::actor_eye_height;
use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, DamageCause,
    EnvironmentState, HostileAux, InventoryPatch, PassiveAux, RuleEffect, ServerError, SessionKey,
};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::combat;
use crate::rules::inventory;
use crate::rules::mobs::{HostileKind, PassiveKind, actor_hitbox};
use crate::rules::player_survival::SurvivalDifficulty;

pub(super) fn distance_3d(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dz = b[2] - a[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

pub(super) fn add_finite_velocity(vel: [f32; 3], impulse: [f64; 3]) -> Option<FiniteVec3> {
    let summed = [
        (f64::from(vel[0]) + impulse[0]) as f32,
        (f64::from(vel[1]) + impulse[1]) as f32,
        (f64::from(vel[2]) + impulse[2]) as f32,
    ];
    FiniteVec3::try_new(summed).ok()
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
        invariant: "explosion survival state",
    })
}

fn eye_height_for(
    view: &AuthorityReadView<'_>,
    actor: &ActorRecord,
    default_player_eye: f32,
) -> f32 {
    match &actor.body {
        ActorBody::Player(_) => actor_eye_height(view, actor.key, default_player_eye),
        ActorBody::Hostile(body) => {
            HostileKind::from_wire(body.kind)
                .unwrap_or(HostileKind::Nightwalker)
                .profile()
                .eye_height
        }
        ActorBody::Passive(body) => {
            PassiveKind::from_wire(body.kind)
                .unwrap_or(PassiveKind::Cow)
                .profile()
                .eye_height
        }
        ActorBody::Companion(_) => default_player_eye,
    }
}

fn fallback_mob_runtime(actor: &ActorRecord) -> Option<ActorRuntime> {
    let aux = match &actor.body {
        ActorBody::Hostile(body) => {
            ActorAux::Hostile(HostileAux::restored(body.no_action_ticks, body.fire_ticks))
        }
        ActorBody::Passive(_) => ActorAux::Passive(PassiveAux::restored()),
        _ => return None,
    };
    Some(ActorRuntime {
        key: actor.key,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 0,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 0.0,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        drag: None,
        item_cooldowns: domain::ItemCooldowns::default(),
        aux,
    })
}

fn apply_actor_blast(
    ctx: &mut TickContext<'_>,
    spec: &ExplosionSpec,
    env: &EnvironmentState,
    target: ActorKey,
    damaged_players: &mut Vec<SessionKey>,
) -> Result<(), ServerError> {
    let diameter = f64::from(spec.radius * 2.0);
    let difficulty =
        SurvivalDifficulty::from_wire(env.difficulty).unwrap_or(SurvivalDifficulty::Normal);
    let tick = ctx.read().tick();

    let staged = {
        let view = ctx.read();
        let Some(mut actor) = view.actor(target).cloned() else {
            return Ok(());
        };
        if actor.lifecycle != ActorLifecycle::Active
            || actor.dimension != spec.dimension
            || actor.survival.health() == 0
        {
            return Ok(());
        }
        let feet = actor.motion.position().get().map(f64::from);
        let dist = distance_3d(spec.center, feet);
        if dist > diameter {
            return Ok(());
        }
        let hitbox = actor_hitbox(&view, &actor);
        let half_w = f64::from(hitbox.half_width);
        let height = f64::from(hitbox.height);
        let min = [feet[0] - half_w, feet[1], feet[2] - half_w];
        let max = [feet[0] + half_w, feet[1] + height, feet[2] + half_w];
        let exposure = seen_percent(&view, spec.dimension, spec.center, min, max);
        let Some(impact) = world::explosion_impact(dist, spec.radius, exposure) else {
            return Ok(());
        };
        let raw_damage = world::explosion_damage(impact, spec.radius);
        let eye_h = eye_height_for(&view, &actor, env.tunables.eye_height());
        let eye = [feet[0], feet[1] + f64::from(eye_h), feet[2]];
        let kb = world::explosion_knockback(spec.center, eye, impact);
        let old_vel = actor.motion.velocity();
        let next_vel = add_finite_velocity(old_vel.get(), kb).unwrap_or(old_vel);
        actor.motion = MotionState::new(MotionStateParts {
            position: actor.motion.position(),
            velocity: next_vel,
            on_ground: actor.motion.on_ground(),
        });

        let mut parts = Vec::with_capacity(3);
        let mut dirty_session = None;
        let mut hit_player: Option<(SessionKey, f32)> = None;
        let existing_runtime = view.runtime(target).cloned();

        match (&target, &mut actor.body) {
            (ActorKey::Player(session), ActorBody::Player(body)) => {
                let scaled = combat::scale_hostile_damage(raw_damage, difficulty);
                let mut runtime = existing_runtime.or_else(|| {
                    let fallback_actor = view.actor(target)?;
                    crate::rules::player_survival::merged_runtime(&view, fallback_actor).ok()
                });
                let mut inventory_patch = None;
                let mut effective = 0.0_f32;
                let mut blocked_by_shield = false;
                if scaled > 0.0
                    && let Some(rt) = runtime.as_mut()
                    && let Some(current) = view.inventory(target).cloned()
                {
                    let mut updated = current.clone();
                    if let Some(block) = crate::rules::shield::try_block_attack(
                        &view,
                        target,
                        actor.look.yaw(),
                        (spec.center[0] - feet[0]) as f32,
                        (spec.center[2] - feet[2]) as f32,
                        scaled,
                        0,
                        rt,
                        &mut updated,
                    ) {
                        blocked_by_shield = true;
                        if block.inventory_changed {
                            dirty_session = Some(*session);
                            inventory_patch = Some(InventoryPatch {
                                actor: target,
                                before: current,
                                after: updated,
                            });
                        }
                    }
                }
                if scaled > 0.0 && !blocked_by_shield {
                    let live_cooldown = runtime.as_ref().map_or(0, |rt| rt.hurt_cooldown);
                    let live_last = runtime.as_ref().map_or(0.0, |rt| rt.combat.last_hurt);
                    if let Some(gate) = combat::evaluate_hurt(scaled, live_cooldown, live_last) {
                        let next_armor_points =
                            if let Some(current) = view.inventory(target).cloned() {
                                let mut updated = current.clone();
                                let points = inventory::armor_points(&current.armor);
                                effective = inventory::settle_damage(
                                    DamageCause::Explosion,
                                    gate.damage,
                                    points,
                                    &mut updated.armor,
                                );
                                body.armor = updated.armor.clone();
                                if updated != current {
                                    dirty_session = Some(*session);
                                    let armor_points = inventory::armor_points(&updated.armor);
                                    inventory_patch = Some(InventoryPatch {
                                        actor: target,
                                        before: current,
                                        after: updated,
                                    });
                                    armor_points
                                } else {
                                    inventory::armor_points(&updated.armor)
                                }
                            } else {
                                effective = gate.damage;
                                actor.survival.armor_points()
                            };
                        let current_hp =
                            domain::survival::resolve_health(body.health, actor.survival.health());
                        let new_hp =
                            (current_hp - effective).clamp(0.0, domain::survival::MAX_HEALTH);
                        let wire_hp = domain::survival::health_to_wire(new_hp);
                        actor.survival =
                            survival_with_health(actor.survival, wire_hp, next_armor_points)?;
                        body.health = new_hp;
                        if let Some(rt) = runtime.as_mut() {
                            if gate.fresh {
                                crate::rules::shield::clear_consumable_use(rt);
                                rt.bow = None;
                            }
                            rt.hurt_cooldown = gate.next_cooldown;
                            rt.combat.last_hurt = gate.next_last_hurt;
                        }
                    }
                }
                parts.push(RuleEffect::Actor(actor));
                if let Some(patch) = inventory_patch {
                    parts.push(RuleEffect::Inventory(patch));
                }
                if let Some(rt) = runtime {
                    parts.push(RuleEffect::Runtime(rt));
                }
                if effective > 0.0 {
                    hit_player = Some((*session, effective));
                }
            }
            (ActorKey::Hostile(_), ActorBody::Hostile(body)) => {
                body.velocity = next_vel.get();
                let mut runtime = existing_runtime.or_else(|| {
                    let fallback_actor = view.actor(target)?;
                    fallback_mob_runtime(fallback_actor)
                });
                let live_cooldown = u32::from(body.hurt_cooldown);
                let live_last = runtime.as_ref().map_or(0.0, |rt| rt.combat.last_hurt);
                if let Some(gate) = combat::evaluate_hurt(raw_damage, live_cooldown, live_last) {
                    let max_hp = HostileKind::from_wire(body.kind)
                        .unwrap_or(HostileKind::Nightwalker)
                        .profile()
                        .max_health;
                    let current_hp =
                        domain::survival::resolve_health(body.health, actor.survival.health());
                    let new_hp = (current_hp - gate.damage).clamp(0.0, max_hp);
                    let wire_hp = domain::survival::health_to_wire(new_hp);
                    actor.survival = survival_with_health(
                        actor.survival,
                        wire_hp,
                        actor.survival.armor_points(),
                    )?;
                    body.health = new_hp;
                    body.hurt_cooldown = gate.next_cooldown as u8;
                    body.no_action_ticks = 0;
                    if let Some(rt) = runtime.as_mut() {
                        rt.combat.last_hurt = gate.next_last_hurt;
                        if let ActorAux::Hostile(aux) = &mut rt.aux {
                            aux.no_action_ticks = 0;
                            if matches!(spec.source.indirect_owner(), Some(ActorKey::Player(_))) {
                                aux.hurt_by_player = true;
                            }
                        }
                    }
                }
                parts.push(RuleEffect::Actor(actor));
                if let Some(rt) = runtime {
                    parts.push(RuleEffect::Runtime(rt));
                }
            }
            (ActorKey::Passive(_), ActorBody::Passive(body)) => {
                body.velocity = next_vel.get();
                let mut runtime = existing_runtime.or_else(|| {
                    let fallback_actor = view.actor(target)?;
                    fallback_mob_runtime(fallback_actor)
                });
                let live_cooldown = runtime.as_ref().map_or(0, |rt| rt.hurt_cooldown);
                let live_last = runtime.as_ref().map_or(0.0, |rt| rt.combat.last_hurt);
                if let Some(gate) = combat::evaluate_hurt(raw_damage, live_cooldown, live_last) {
                    let max_hp = PassiveKind::from_wire(body.kind)
                        .unwrap_or(PassiveKind::Cow)
                        .profile()
                        .max_health;
                    let current_hp =
                        domain::survival::resolve_health(body.health, actor.survival.health());
                    let new_hp = (current_hp - gate.damage).clamp(0.0, max_hp);
                    let wire_hp = domain::survival::health_to_wire(new_hp);
                    actor.survival = survival_with_health(
                        actor.survival,
                        wire_hp,
                        actor.survival.armor_points(),
                    )?;
                    body.health = new_hp;
                    if let Some(rt) = runtime.as_mut() {
                        rt.hurt_cooldown = gate.next_cooldown;
                        rt.combat.last_hurt = gate.next_last_hurt;
                        if let ActorAux::Passive(aux) = &mut rt.aux
                            && gate.fresh
                        {
                            aux.last_hurt_tick = Some(env.world_time);
                            aux.panic_target = None;
                            aux.no_action_ticks = 0;
                        }
                    }
                }
                parts.push(RuleEffect::Actor(actor));
                if let Some(rt) = runtime {
                    parts.push(RuleEffect::Runtime(rt));
                }
            }
            (ActorKey::Companion(_), ActorBody::Companion(_)) => {
                if next_vel == old_vel {
                    return Ok(());
                }
                parts.push(RuleEffect::Actor(actor));
            }
            _ => return Ok(()),
        }
        (parts, dirty_session, hit_player)
    };

    let (parts, dirty_session, hit_player) = staged;
    ctx.stage(RuleEffect::Compound(parts))
        .map_err(|_| ServerError::Internal {
            invariant: "explosion actor stage",
        })?;
    if let Some(session) = dirty_session {
        ctx.record_inventory_publication_dirty(session);
    }
    if let Some((session, effective)) = hit_player {
        ctx.note_player_damaged(session);
        if !damaged_players.contains(&session) {
            damaged_players.push(session);
        }
        if tick != 0
            && let Some(wire_damage) = combat::damage_to_wire(effective)
        {
            let hit =
                CombatHit::try_new(tick, wire_damage, CombatTarget::Player).map_err(|_| {
                    ServerError::Internal {
                        invariant: "explosion combat hit event",
                    }
                })?;
            ctx.emit(RoutedEvent::new(
                EventRecipient::Session(session.get()),
                Event::CombatHit(hit),
            ))?;
        }
    }
    Ok(())
}

pub(super) fn hurt_entities(
    ctx: &mut TickContext<'_>,
    spec: &ExplosionSpec,
    env: &EnvironmentState,
) -> Result<Vec<SessionKey>, ServerError> {
    if !spec.radius.is_finite()
        || spec.radius < 1.0e-5
        || !spec.center.iter().all(|v| v.is_finite())
    {
        return Ok(Vec::new());
    }
    let self_creeper = match spec.source {
        ExplosionSource::Creeper { id } => Some(ActorKey::Hostile(id)),
        _ => None,
    };
    let mut actors: Vec<(u8, u64, ActorKey)> = {
        let view = ctx.read();
        view.actors()
            .iter()
            .filter(|actor| {
                actor.lifecycle == ActorLifecycle::Active
                    && actor.dimension == spec.dimension
                    && actor.survival.health() > 0
                    && Some(actor.key) != self_creeper
            })
            .map(|actor| {
                let (rank, id) = match actor.key {
                    ActorKey::Player(session) => (1, session.get()),
                    ActorKey::Hostile(id) => (2, id.get()),
                    ActorKey::Passive(id) => (3, id.get()),
                    ActorKey::Companion(id) => {
                        let bytes = id.bytes();
                        let raw = u64::from_be_bytes([
                            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6],
                            bytes[7],
                        ]);
                        (4, raw)
                    }
                };
                (rank, id, actor.key)
            })
            .collect()
    };
    actors.sort_unstable_by_key(|&(rank, id, _)| (rank, id));

    let mut damaged_players = Vec::new();
    for (_, _, target) in actors {
        apply_actor_blast(ctx, spec, env, target, &mut damaged_players)?;
    }
    push_primed_tnts(ctx, spec)?;
    destroy_drops_in_reach(ctx, spec);
    damaged_players.sort_unstable();
    damaged_players.dedup();
    Ok(damaged_players)
}
