use super::*;

pub(super) fn impact_effect(
    view: &AuthorityReadView<'_>,
    before: &ProjectileRecord,
    target: ActorKey,
    velocity: [f32; 3],
) -> Result<FlightStep, ServerError> {
    if !before.base_damage.is_finite() || before.base_damage <= 0.0 || before.base_damage > 20.0 {
        return Err(target_error());
    }
    let mut actor = view.actor(target).cloned().ok_or_else(target_error)?;
    let difficulty = view
        .environment()
        .and_then(|env| SurvivalDifficulty::from_wire(env.difficulty))
        .unwrap_or(SurvivalDifficulty::Normal);
    let raw_damage = match before.kind {
        ProjectileKind::Arrow => {
            let speed =
                (velocity[0] * velocity[0] + velocity[1] * velocity[1] + velocity[2] * velocity[2])
                    .sqrt();
            let seed = view.environment().map_or(0, |env| env.seed as u64);
            let roll = bow::splitmix64(seed ^ view.tick() ^ before.id.get());
            combat::arrow_impact_damage(speed, before.base_damage, before.critical, roll)
        }
        ProjectileKind::Shard => {
            if matches!(target, ActorKey::Player(_)) {
                combat::scale_hostile_damage(before.base_damage, difficulty)
            } else {
                before.base_damage
            }
        }
    };

    let mut target_runtime = match target {
        ActorKey::Player(_) | ActorKey::Passive(_) => {
            let runtime = view.runtime(target).cloned().ok_or_else(target_error)?;
            if runtime.key != target {
                return Err(target_error());
            }
            Some(runtime)
        }
        ActorKey::Hostile(_) => match view.runtime(target).cloned() {
            Some(runtime) if runtime.key != target => return Err(target_error()),
            other => other,
        },
        ActorKey::Companion(_) => return Err(target_error()),
    };
    let live_hurt_cooldown = match &actor.body {
        ActorBody::Hostile(body) => u32::from(body.hurt_cooldown),
        _ => target_runtime.as_ref().map_or(0, |rt| rt.hurt_cooldown),
    };
    let live_last_hurt = target_runtime
        .as_ref()
        .map_or(0.0, |rt| rt.combat.last_hurt);

    if let ActorKey::Player(session) = target
        && let Some(mut runtime) = target_runtime.clone()
        && let Some(before_inv) = view.inventory(target).cloned()
        && raw_damage.is_finite()
        && raw_damage > 0.0
    {
        let mut after_inv = before_inv.clone();
        if let Some(block) = crate::rules::shield::try_block_attack(
            view,
            target,
            actor.look.yaw(),
            -velocity[0],
            -velocity[2],
            raw_damage,
            0,
            &mut runtime,
            &mut after_inv,
        ) {
            let deflected = deflect_or_remove(before, velocity)?;
            let mut parts = vec![deflected.effect, RuleEffect::Runtime(runtime)];
            let dirty_inventory = if block.inventory_changed {
                parts.push(RuleEffect::Inventory(InventoryPatch {
                    actor: target,
                    before: before_inv,
                    after: after_inv,
                }));
                Some(session)
            } else {
                None
            };
            return Ok(FlightStep {
                effect: RuleEffect::Compound(parts),
                event: None,
                picked_up_by: dirty_inventory,
            });
        }
    }

    let Some(gate) = combat::evaluate_hurt(raw_damage, live_hurt_cooldown, live_last_hurt) else {
        return deflect_or_remove(before, velocity);
    };

    let old_motion = actor.motion;
    let moved = if gate.fresh {
        combat::apply_projectile_knockback(
            old_motion.velocity().get(),
            old_motion.on_ground(),
            combat::BASE_KNOCKBACK,
            velocity,
        )
    } else {
        old_motion.velocity().get()
    };
    actor.motion = MotionState::new(MotionStateParts {
        position: old_motion.position(),
        velocity: FiniteVec3::try_new(moved).map_err(|_| target_error())?,
        on_ground: old_motion.on_ground(),
    });

    let mut parts = vec![remove(before)];
    let (target_kind, dealt) = match (&target, &mut actor.body) {
        (ActorKey::Player(_), ActorBody::Player(body)) => {
            let current = view.inventory(target).cloned().ok_or_else(target_error)?;
            let mut runtime = target_runtime.take().ok_or_else(target_error)?;
            let mut updated = current.clone();
            let mut parts_armor = updated.armor.clone();
            let points = inventory::armor_points(&current.armor);
            let effective = inventory::settle_damage(
                DamageCause::Projectile,
                gate.damage,
                points,
                &mut parts_armor,
            );
            updated.armor = parts_armor;
            let current_health =
                domain::survival::resolve_health(body.health, actor.survival.health());
            let new_health = (current_health - effective).clamp(0.0, domain::survival::MAX_HEALTH);
            let health = domain::survival::health_to_wire(new_health);
            actor.survival = survival_with_health(
                actor.survival,
                health,
                inventory::armor_points(&updated.armor),
            )?;
            body.health = new_health;
            body.armor = updated.armor.clone();
            if gate.fresh {
                crate::rules::shield::clear_consumable_use(&mut runtime);
                runtime.bow = None;
            }
            runtime.hurt_cooldown = gate.next_cooldown;
            runtime.combat.last_hurt = gate.next_last_hurt;
            parts.push(RuleEffect::Actor(actor));
            parts.push(RuleEffect::Inventory(InventoryPatch {
                actor: target,
                before: current,
                after: updated,
            }));
            parts.push(RuleEffect::Runtime(runtime));
            (CombatTarget::Player, effective)
        }
        (ActorKey::Hostile(_), ActorBody::Hostile(body)) => {
            let current = domain::survival::resolve_health(body.health, actor.survival.health());
            let new_health = (current - gate.damage).clamp(0.0, domain::survival::MAX_HEALTH);
            let health = domain::survival::health_to_wire(new_health);
            actor.survival =
                survival_with_health(actor.survival, health, actor.survival.armor_points())?;
            body.health = new_health;
            body.velocity = moved;
            body.hurt_cooldown = gate.next_cooldown as u8;
            body.no_action_ticks = 0;
            parts.push(RuleEffect::Actor(actor));
            if let Some(mut runtime) = target_runtime.take() {
                runtime.combat.last_hurt = gate.next_last_hurt;
                if let ActorAux::Hostile(aux) = &mut runtime.aux {
                    aux.no_action_ticks = 0;
                    if matches!(before.owner, ActorKey::Player(_)) {
                        aux.hurt_by_player = true;
                    }
                }
                parts.push(RuleEffect::Runtime(runtime));
            }
            (CombatTarget::Hostile, gate.damage)
        }
        (ActorKey::Passive(_), ActorBody::Passive(body)) => {
            let mut runtime = target_runtime.take().ok_or_else(target_error)?;
            let ActorAux::Passive(aux) = &mut runtime.aux else {
                return Err(target_error());
            };
            if gate.fresh {
                let hurt_tick = view
                    .environment()
                    .map_or_else(|| view.tick(), |env| env.world_time);
                aux.last_hurt_tick = Some(hurt_tick);
                aux.panic_target = None;
                aux.no_action_ticks = 0;
            }
            let current = domain::survival::resolve_health(body.health, actor.survival.health());
            let new_health =
                (current - gate.damage).clamp(0.0, crate::rules::mobs::COW_PROFILE.max_health);
            let health = domain::survival::health_to_wire(new_health);
            actor.survival =
                survival_with_health(actor.survival, health, actor.survival.armor_points())?;
            body.health = new_health;
            body.velocity = moved;
            runtime.hurt_cooldown = gate.next_cooldown;
            runtime.combat.last_hurt = gate.next_last_hurt;
            parts.push(RuleEffect::Actor(actor));
            parts.push(RuleEffect::Runtime(runtime));
            (CombatTarget::Passive, gate.damage)
        }
        _ => return Err(target_error()),
    };

    let event = if before.kind == ProjectileKind::Arrow && view.tick() != 0 {
        let ActorKey::Player(owner) = before.owner else {
            return Err(target_error());
        };
        if let Some(wire_damage) = combat::damage_to_wire(dealt) {
            let hit = CombatHit::try_new(view.tick(), wire_damage, target_kind)
                .map_err(|_| target_error())?;
            Some(RoutedEvent::new(
                EventRecipient::Session(owner.get()),
                Event::CombatHit(hit),
            ))
        } else {
            None
        }
    } else {
        None
    };
    Ok(FlightStep {
        effect: RuleEffect::Compound(parts),
        event,
        picked_up_by: None,
    })
}

fn deflect_or_remove(
    before: &ProjectileRecord,
    velocity: [f32; 3],
) -> Result<FlightStep, ServerError> {
    if before.kind != ProjectileKind::Arrow {
        return Ok(FlightStep {
            effect: remove(before),
            event: None,
            picked_up_by: None,
        });
    }
    let deflected = [
        velocity[0] * combat::ARROW_DEFLECT_FACTOR,
        velocity[1] * combat::ARROW_DEFLECT_FACTOR,
        velocity[2] * combat::ARROW_DEFLECT_FACTOR,
    ];
    let speed_sq =
        deflected[0] * deflected[0] + deflected[1] * deflected[1] + deflected[2] * deflected[2];
    if !speed_sq.is_finite() || speed_sq < combat::ARROW_MIN_SPEED_SQUARED {
        return Ok(FlightStep {
            effect: remove(before),
            event: None,
            picked_up_by: None,
        });
    }
    let mut after = before.clone();
    after.velocity = FiniteVec3::try_new(deflected).map_err(|_| target_error())?;
    after.critical = false;
    after.age = before.age.saturating_add(1);
    Ok(FlightStep {
        effect: RuleEffect::Projectile {
            before: Some(before.clone()),
            after: Some(after),
        },
        event: None,
        picked_up_by: None,
    })
}

pub(super) fn survival_with_health(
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
    .map_err(|_| target_error())
}
