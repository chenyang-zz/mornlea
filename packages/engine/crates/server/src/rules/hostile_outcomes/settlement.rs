use super::*;

pub fn settle_frame(
    ctx: &mut TickContext<'_>,
    frame: CombatFrame,
) -> Result<CombatOutcome, ServerError> {
    if frame.tick != ctx.read().tick() {
        return Err(ServerError::InvalidInput {
            field: "combat_tick",
        });
    }
    for actor in &frame.actors {
        let Some(mut live) = ctx.read().actor(actor.key).cloned() else {
            continue;
        };
        if live.dimension != actor.dimension {
            continue;
        }
        match (&mut live.body, actor.key) {
            (ActorBody::Hostile(body), ActorKey::Hostile(_)) => {
                body.attack_cooldown = actor.attack_cooldown as u8;
                body.hurt_cooldown = actor.hurt_cooldown as u8;
                ctx.stage(RuleEffect::Actor(live))
                    .map_err(|_| ServerError::Internal {
                        invariant: "combat cooldown stage",
                    })?;
            }
            (ActorBody::Player(_), ActorKey::Player(_))
                if live.lifecycle == ActorLifecycle::Active =>
            {
                if let Some(mut runtime) = ctx.read().runtime(actor.key).cloned() {
                    runtime.attack_cooldown = actor.attack_cooldown;
                    runtime.hurt_cooldown = actor.hurt_cooldown;
                    ctx.stage(RuleEffect::Runtime(runtime))
                        .map_err(|_| ServerError::Internal {
                            invariant: "combat cooldown stage",
                        })?;
                }
            }
            _ => {}
        }
    }
    let mut reserved = Vec::with_capacity(frame.intents.len());
    let mut damaged_players = Vec::new();
    let mut applied = 0;
    let mut rejected = 0;
    for intent in frame.intents {
        if reserved.contains(&intent.victim.key) {
            rejected += 1;
            continue;
        }
        reserved.push(intent.victim.key);
        if settle_intent(ctx, &intent)? {
            applied += 1;
            if let ActorKey::Player(key) = intent.victim.key {
                damaged_players.push(key);
            }
        } else {
            rejected += 1;
        }
    }
    Ok(CombatOutcome {
        report: PhaseReport {
            examined: frame.actors.len(),
            applied,
            carried: 0,
            rejected,
        },
        damaged_players,
    })
}
pub(super) fn settle_intent(
    ctx: &mut TickContext<'_>,
    intent: &Intent,
) -> Result<bool, ServerError> {
    let view = ctx.read();
    let Some(mut attacker) = view.actor(intent.attacker.key).cloned() else {
        return Ok(false);
    };
    let Some(mut victim) = view.actor(intent.victim.key).cloned() else {
        return Ok(false);
    };
    if !same_body_identity(&attacker.body, intent.attacker.body_identity)
        || !same_body_identity(&victim.body, intent.victim.body_identity)
    {
        return Ok(false);
    }
    if attacker.dimension != intent.attacker.dimension
        || victim.dimension != intent.victim.dimension
        || attacker.dimension != victim.dimension
    {
        return Ok(false);
    }
    if matches!(attacker.key, ActorKey::Player(_)) && attacker.lifecycle != ActorLifecycle::Active
        || matches!(victim.key, ActorKey::Player(_)) && victim.lifecycle != ActorLifecycle::Active
    {
        return Ok(false);
    }
    if !matches!(
        (&attacker.body, attacker.key),
        (ActorBody::Player(_), ActorKey::Player(_)) | (ActorBody::Hostile(_), ActorKey::Hostile(_))
    ) || !matches!(
        (&victim.body, victim.key),
        (ActorBody::Player(_), ActorKey::Player(_))
            | (ActorBody::Hostile(_), ActorKey::Hostile(_))
            | (ActorBody::Passive(_), ActorKey::Passive(_))
    ) {
        return Ok(false);
    }
    let mut parts = Vec::with_capacity(6);
    let mut attacker_runtime = None;
    let mut attacker_inventory = None;
    if intent.player_attack {
        let Some(inventory) = view.inventory(attacker.key).copied() else {
            return Ok(false);
        };
        let slot = usize::from(inventory.selected.get());
        let stack = inventory.slots[slot];
        if slot != intent.attacker.selected_slot
            || stack.item != intent.attacker.selected.item
            || stack.count != intent.attacker.selected.count
        {
            return Ok(false);
        }
        let Some(runtime) = view.runtime(attacker.key).cloned() else {
            return Ok(false);
        };
        attacker_runtime = Some(runtime);
        attacker_inventory = Some(inventory);
    }
    let target_kind = match victim.key {
        ActorKey::Player(_) => CombatTarget::Player,
        ActorKey::Hostile(_) => CombatTarget::Hostile,
        ActorKey::Passive(_) => CombatTarget::Passive,
        ActorKey::Companion(_) => return Ok(false),
    };
    let mut target_inventory = None;
    let mut target_runtime = None;
    let impulse = knockback(
        intent.attacker.position,
        intent.victim.position,
        intent.attacker.yaw,
    );
    let old = victim.motion;
    let velocity = old.velocity().get();
    let moved = [
        velocity[0] + impulse[0],
        velocity[1],
        velocity[2] + impulse[2],
    ];
    victim.motion = MotionState::new(MotionStateParts {
        position: old.position(),
        velocity: FiniteVec3::try_new(moved).map_err(|_| ServerError::Internal {
            invariant: "combat knockback",
        })?,
        on_ground: old.on_ground(),
    });
    let health = match &mut victim.body {
        ActorBody::Player(body) => {
            let Some(before) = view.inventory(victim.key).copied() else {
                return Ok(false);
            };
            let Some(mut runtime) = view.runtime(victim.key).cloned() else {
                return Ok(false);
            };
            let mut after = before;
            let damage = inventory::settle_damage(
                DamageCause::Melee,
                i32::from(intent.damage),
                intent.victim.armor_points,
                &mut after.armor,
            ) as f32;
            let current = domain::survival::resolve_health(body.health, victim.survival.health());
            let new_health = (current - damage).clamp(0.0, domain::survival::MAX_HEALTH);
            let health = domain::survival::health_to_wire(new_health);
            body.health = new_health;
            body.armor = after.armor;
            runtime.eating = None;
            runtime.bow = None;
            if intent.player_attack {
                runtime.hurt_cooldown = 10;
            } else {
                runtime.hurt_cooldown = 20;
            }
            target_inventory = Some((before, after));
            target_runtime = Some(runtime);
            health
        }
        ActorBody::Hostile(body) => {
            let current = domain::survival::resolve_health(body.health, victim.survival.health());
            let new_health =
                (current - f32::from(intent.damage)).clamp(0.0, domain::survival::MAX_HEALTH);
            let health = domain::survival::health_to_wire(new_health);
            body.health = new_health;
            body.velocity = moved;
            body.hurt_cooldown = 10;
            health
        }
        ActorBody::Passive(body) => {
            let Some(mut runtime) = view.runtime(victim.key).cloned() else {
                return Ok(false);
            };
            let ActorAux::Passive {
                flee_ticks,
                flee_from,
                graze_ticks,
                ..
            } = &mut runtime.aux
            else {
                return Ok(false);
            };
            *flee_ticks = 60;
            *flee_from = Some(FiniteVec3::try_new(intent.attacker.position).map_err(|_| {
                ServerError::Internal {
                    invariant: "combat flee source",
                }
            })?);
            *graze_ticks = 0;
            let current = domain::survival::resolve_health(body.health, victim.survival.health());
            let new_health =
                (current - f32::from(intent.damage)).clamp(0.0, domain::survival::MAX_HEALTH);
            let health = domain::survival::health_to_wire(new_health);
            body.health = new_health;
            body.velocity = moved;
            target_runtime = Some(runtime);
            health
        }
        ActorBody::Companion(_) => return Ok(false),
    };
    victim.survival = survival(
        victim.survival,
        health,
        target_inventory
            .as_ref()
            .map_or(victim.survival.armor_points(), |(_, after)| {
                inventory::armor_points(&after.armor)
            }),
    )?;
    parts.push(RuleEffect::Actor(victim));
    if let Some((before, after)) = target_inventory {
        parts.push(RuleEffect::Inventory(InventoryPatch {
            actor: intent.victim.key,
            before,
            after,
        }));
    }
    if let Some(runtime) = target_runtime {
        parts.push(RuleEffect::Runtime(runtime));
    }
    match (&mut attacker.body, intent.attacker.key) {
        (ActorBody::Player(body), ActorKey::Player(_)) => {
            let mut runtime = attacker_runtime.ok_or(ServerError::Internal {
                invariant: "combat attacker runtime",
            })?;
            let before = attacker_inventory.ok_or(ServerError::Internal {
                invariant: "combat attacker inventory",
            })?;
            let mut after = before;
            runtime.attack_cooldown = 10;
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
            })
            .map_err(|_| ServerError::Internal {
                invariant: "combat exhaustion",
            })?;
            if matches!(intent.attacker.selected.item, 47..=49)
                && after.slots[intent.attacker.selected_slot].count == 1
            {
                let sword = &mut after.slots[intent.attacker.selected_slot];
                if sword.durability > 1 {
                    sword.durability -= 1;
                } else {
                    sword.item += 3;
                    sword.durability = 0;
                }
            }
            parts.push(RuleEffect::Actor(attacker));
            parts.push(RuleEffect::Inventory(InventoryPatch {
                actor: intent.attacker.key,
                before,
                after,
            }));
            parts.push(RuleEffect::Runtime(runtime));
        }
        (ActorBody::Hostile(body), ActorKey::Hostile(_)) => {
            body.attack_cooldown = 20;
            parts.push(RuleEffect::Actor(attacker));
        }
        _ => return Ok(false),
    }
    ctx.stage(RuleEffect::Compound(parts))
        .map_err(|_| ServerError::Internal {
            invariant: "combat compound stage",
        })?;
    if intent.player_attack {
        ctx.suppress_mining(intent.attacker.key)?;
        if ctx.read().tick() != 0 {
            let ActorKey::Player(session) = intent.attacker.key else {
                unreachable!()
            };
            let hit = CombatHit::try_new(ctx.read().tick(), intent.damage, target_kind).map_err(
                |_| ServerError::Internal {
                    invariant: "combat hit event",
                },
            )?;
            ctx.emit(RoutedEvent::new(
                EventRecipient::Session(session.get()),
                Event::CombatHit(hit),
            ))?;
        }
    }
    Ok(true)
}
pub(super) fn same_body_identity(body: &ActorBody, frozen: BodyIdentity) -> bool {
    matches!((body, frozen),
        (ActorBody::Player(body), BodyIdentity::Player(id)) if body.player_id == id
    ) || matches!((body, frozen),
        (ActorBody::Hostile(body), BodyIdentity::Mob(id)) if body.id == id
    ) || matches!((body, frozen),
        (ActorBody::Passive(body), BodyIdentity::Mob(id)) if body.id == id
    )
}
pub(super) fn survival(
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
    })
    .map_err(|_| ServerError::Internal {
        invariant: "combat survival",
    })
}
pub(super) fn knockback(from: [f32; 3], to: [f32; 3], yaw: f32) -> [f32; 3] {
    let mut delta = [to[0] - from[0], to[2] - from[2]];
    if delta[0] == 0.0 && delta[1] == 0.0 {
        let look = look_direction(yaw, 0.0);
        delta = [look[0], look[2]];
    }
    let length = (delta[0] * delta[0] + delta[1] * delta[1]).sqrt();
    [delta[0] / length * 0.35, 0.0, delta[1] / length * 0.35]
}
