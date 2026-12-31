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
                if actor.hostile_attack_cooldown != actor.prev_hostile_attack_cooldown
                    || actor.hurt_cooldown != actor.prev_hurt_cooldown
                {
                    body.attack_cooldown = actor.hostile_attack_cooldown as u8;
                    body.hurt_cooldown = actor.hurt_cooldown as u8;
                    ctx.stage(RuleEffect::Actor(live))
                        .map_err(|_| ServerError::Internal {
                            invariant: "combat cooldown stage",
                        })?;
                }
                if actor.combat != actor.prev_combat
                    && let Some(mut runtime) = ctx.read().runtime(actor.key).cloned()
                {
                    runtime.combat = actor.combat;
                    ctx.stage(RuleEffect::Runtime(runtime))
                        .map_err(|_| ServerError::Internal {
                            invariant: "combat cooldown stage",
                        })?;
                }
            }
            (ActorBody::Player(_), ActorKey::Player(_))
                if live.lifecycle == ActorLifecycle::Active =>
            {
                if (actor.hurt_cooldown != actor.prev_hurt_cooldown
                    || actor.combat != actor.prev_combat)
                    && let Some(mut runtime) = ctx.read().runtime(actor.key).cloned()
                {
                    runtime.hurt_cooldown = actor.hurt_cooldown;
                    runtime.combat = actor.combat;
                    ctx.stage(RuleEffect::Runtime(runtime))
                        .map_err(|_| ServerError::Internal {
                            invariant: "combat cooldown stage",
                        })?;
                }
            }
            (ActorBody::Passive(_), ActorKey::Passive(_)) => {
                if (actor.hurt_cooldown != actor.prev_hurt_cooldown
                    || actor.combat != actor.prev_combat)
                    && let Some(mut runtime) = ctx.read().runtime(actor.key).cloned()
                {
                    runtime.hurt_cooldown = actor.hurt_cooldown;
                    runtime.combat = actor.combat;
                    ctx.stage(RuleEffect::Runtime(runtime))
                        .map_err(|_| ServerError::Internal {
                            invariant: "combat cooldown stage",
                        })?;
                }
            }
            _ => {}
        }
    }
    let mut damaged_players = Vec::new();
    let mut applied = 0;
    let mut rejected = 0;
    for intent in &frame.intents {
        let attacker = &frame.actors[intent.attacker];
        let victim = &frame.actors[intent.victim];
        match settle_intent(ctx, frame.difficulty, attacker, victim, intent)? {
            blocked::IntentSettlement::Damaged => {
                applied += 1;
                if let ActorKey::Player(key) = victim.key {
                    damaged_players.push(key);
                }
            }
            blocked::IntentSettlement::Blocked => {
                applied += 1;
            }
            blocked::IntentSettlement::Rejected => {
                rejected += 1;
            }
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
    difficulty: SurvivalDifficulty,
    frozen_attacker: &FrozenActor,
    frozen_victim: &FrozenActor,
    intent: &Intent,
) -> Result<blocked::IntentSettlement, ServerError> {
    use blocked::IntentSettlement;
    let view = ctx.read();
    let Some(mut attacker) = view.actor(frozen_attacker.key).cloned() else {
        return Ok(IntentSettlement::Rejected);
    };
    let Some(mut victim) = view.actor(frozen_victim.key).cloned() else {
        return Ok(IntentSettlement::Rejected);
    };
    if !same_body_identity(&attacker.body, frozen_attacker.body_identity)
        || !same_body_identity(&victim.body, frozen_victim.body_identity)
    {
        return Ok(IntentSettlement::Rejected);
    }
    if attacker.dimension != frozen_attacker.dimension
        || victim.dimension != frozen_victim.dimension
        || attacker.dimension != victim.dimension
    {
        return Ok(IntentSettlement::Rejected);
    }
    if matches!(attacker.key, ActorKey::Player(_)) && attacker.lifecycle != ActorLifecycle::Active
        || matches!(victim.key, ActorKey::Player(_)) && victim.lifecycle != ActorLifecycle::Active
    {
        return Ok(IntentSettlement::Rejected);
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
        return Ok(IntentSettlement::Rejected);
    }

    let mut attacker_runtime = None;
    let mut attacker_inventory = None;
    if intent.player_attack {
        let Some(inventory) = view.inventory(attacker.key).cloned() else {
            return Ok(IntentSettlement::Rejected);
        };
        let slot = usize::from(inventory.selected.get());
        let stack = &inventory.slots[slot];
        if slot != frozen_attacker.selected_slot
            || stack.item != frozen_attacker.selected.item
            || stack.count != frozen_attacker.selected.count
        {
            return Ok(IntentSettlement::Rejected);
        }
        let Some(runtime) = view.runtime(attacker.key).cloned() else {
            return Ok(IntentSettlement::Rejected);
        };
        attacker_runtime = Some(runtime);
        attacker_inventory = Some(inventory);
    }

    let target_kind = match victim.key {
        ActorKey::Player(_) => CombatTarget::Player,
        ActorKey::Hostile(_) => CombatTarget::Hostile,
        ActorKey::Passive(_) => CombatTarget::Passive,
        ActorKey::Companion(_) => return Ok(IntentSettlement::Rejected),
    };

    let Some(mut victim_runtime) = view.runtime(victim.key).cloned() else {
        return Ok(IntentSettlement::Rejected);
    };
    let live_hurt_cooldown = match &victim.body {
        ActorBody::Hostile(body) => u32::from(body.hurt_cooldown),
        _ => victim_runtime.hurt_cooldown,
    };
    let incoming = if !intent.player_attack && matches!(victim.key, ActorKey::Player(_)) {
        combat::scale_hostile_damage(combat::HOSTILE_MELEE_DAMAGE, difficulty)
    } else {
        intent.damage
    };
    if matches!(victim.key, ActorKey::Player(_))
        && incoming.is_finite()
        && incoming > 0.0
        && let Some(victim_before) = view.inventory(victim.key).cloned()
    {
        let mut victim_after = victim_before.clone();
        let disable_ticks = if intent.player_attack {
            domain::items::shield_disable_ticks(frozen_attacker.selected.item)
        } else {
            0
        };
        if let Some(block) = crate::rules::shield::try_block_attack(
            &view,
            victim.key,
            victim.look.yaw(),
            frozen_attacker.position[0] - frozen_victim.position[0],
            frozen_attacker.position[2] - frozen_victim.position[2],
            incoming,
            disable_ticks,
            &mut victim_runtime,
            &mut victim_after,
        ) {
            return blocked::settle_blocked_melee(
                ctx,
                &mut attacker,
                &victim,
                attacker_runtime,
                attacker_inventory,
                victim_runtime,
                victim_before,
                victim_after,
                frozen_attacker,
                frozen_victim,
                intent,
                block,
            );
        }
    }
    let Some(gate) = combat::evaluate_hurt(
        incoming,
        live_hurt_cooldown,
        victim_runtime.combat.last_hurt,
    ) else {
        return Ok(IntentSettlement::Rejected);
    };

    let (kb_power, sprint_kb) = if intent.player_attack {
        combat::sprint_knockback(intent.strength, frozen_attacker.sprinting)
    } else {
        (combat::BASE_KNOCKBACK, false)
    };
    let old = victim.motion;
    let moved = if gate.fresh {
        combat::apply_knockback(
            old.velocity().get(),
            old.on_ground(),
            kb_power,
            frozen_attacker.position,
            frozen_victim.position,
            frozen_attacker.yaw,
        )
    } else {
        old.velocity().get()
    };
    victim.motion = MotionState::new(MotionStateParts {
        position: old.position(),
        velocity: FiniteVec3::try_new(moved).map_err(|_| ServerError::Internal {
            invariant: "combat knockback",
        })?,
        on_ground: old.on_ground(),
    });

    let mut parts = Vec::with_capacity(6);
    let mut target_inventory = None;
    let (health, dealt) = match &mut victim.body {
        ActorBody::Player(body) => {
            let Some(before) = view.inventory(victim.key).cloned() else {
                return Ok(IntentSettlement::Rejected);
            };
            let mut after = before.clone();
            let points = inventory::armor_points(&before.armor);
            let effective =
                inventory::settle_damage(DamageCause::Melee, gate.damage, points, &mut after.armor);
            let current = domain::survival::resolve_health(body.health, victim.survival.health());
            let new_health = (current - effective).clamp(0.0, domain::survival::MAX_HEALTH);
            let health = domain::survival::health_to_wire(new_health);
            body.health = new_health;
            body.armor = after.armor.clone();
            if gate.fresh {
                crate::rules::shield::clear_consumable_use(&mut victim_runtime);
                victim_runtime.bow = None;
            }
            victim_runtime.hurt_cooldown = gate.next_cooldown;
            victim_runtime.combat.last_hurt = gate.next_last_hurt;
            target_inventory = Some((before, after));
            (health, effective)
        }
        ActorBody::Hostile(body) => {
            let current = domain::survival::resolve_health(body.health, victim.survival.health());
            let new_health = (current - gate.damage).clamp(0.0, domain::survival::MAX_HEALTH);
            let health = domain::survival::health_to_wire(new_health);
            body.health = new_health;
            body.velocity = moved;
            body.hurt_cooldown = gate.next_cooldown as u8;
            body.no_action_ticks = 0;
            victim_runtime.combat.last_hurt = gate.next_last_hurt;
            if let ActorAux::Hostile(aux) = &mut victim_runtime.aux {
                aux.no_action_ticks = 0;
                if intent.player_attack {
                    aux.hurt_by_player = true;
                }
            }
            (health, gate.damage)
        }
        ActorBody::Passive(body) => {
            let ActorAux::Passive(aux) = &mut victim_runtime.aux else {
                return Ok(IntentSettlement::Rejected);
            };
            if gate.fresh {
                let hurt_tick = view
                    .environment()
                    .map_or_else(|| view.tick(), |env| env.world_time);
                aux.last_hurt_tick = Some(hurt_tick);
                aux.panic_target = None;
                aux.no_action_ticks = 0;
            }
            let current = domain::survival::resolve_health(body.health, victim.survival.health());
            let new_health =
                (current - gate.damage).clamp(0.0, crate::rules::mobs::COW_PROFILE.max_health);
            let health = domain::survival::health_to_wire(new_health);
            body.health = new_health;
            body.velocity = moved;
            victim_runtime.hurt_cooldown = gate.next_cooldown;
            victim_runtime.combat.last_hurt = gate.next_last_hurt;
            (health, gate.damage)
        }
        ActorBody::Companion(_) => return Ok(IntentSettlement::Rejected),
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
            actor: frozen_victim.key,
            before,
            after,
        }));
    }
    parts.push(RuleEffect::Runtime(victim_runtime));

    match (&mut attacker.body, frozen_attacker.key) {
        (ActorBody::Player(body), ActorKey::Player(_)) => {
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
            if sprint_kb && gate.fresh {
                let vel = attacker.motion.velocity().get();
                let slowed = [
                    vel[0] * combat::ATTACKER_SLOWDOWN,
                    vel[1],
                    vel[2] * combat::ATTACKER_SLOWDOWN,
                ];
                attacker.motion = MotionState::new(MotionStateParts {
                    position: attacker.motion.position(),
                    velocity: FiniteVec3::try_new(slowed).map_err(|_| ServerError::Internal {
                        invariant: "combat attacker slowdown",
                    })?,
                    on_ground: attacker.motion.on_ground(),
                });
                runtime.locomotion.sprinting = false;
            }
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
            parts.push(RuleEffect::Actor(attacker));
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
            parts.push(RuleEffect::Actor(attacker));
            if let Some(mut runtime) = view.runtime(frozen_attacker.key).cloned() {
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
            invariant: "combat compound stage",
        })?;
    if intent.player_attack {
        ctx.suppress_mining(frozen_attacker.key)?;
        if ctx.read().tick() != 0
            && let Some(wire_damage) = combat::damage_to_wire(dealt)
        {
            let ActorKey::Player(session) = frozen_attacker.key else {
                unreachable!()
            };
            let hit =
                CombatHit::try_new(ctx.read().tick(), wire_damage, target_kind).map_err(|_| {
                    ServerError::Internal {
                        invariant: "combat hit event",
                    }
                })?;
            ctx.emit(RoutedEvent::new(
                EventRecipient::Session(session.get()),
                Event::CombatHit(hit),
            ))?;
        }
    }
    Ok(IntentSettlement::Damaged)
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
        attack_ticker: previous.attack_ticker(),
        freeze_ticks: previous.freeze_ticks(),
    })
    .map_err(|_| ServerError::Internal {
        invariant: "combat survival",
    })
}
