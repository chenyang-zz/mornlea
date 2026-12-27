use super::*;

pub(super) fn freeze_with_limits(
    ctx: &TickContext<'_>,
    attacks: &HostileMeleeBatch,
    actor_limit: usize,
    intent_limit: usize,
) -> Result<CombatFrame, ServerError> {
    let view = ctx.read();
    if attacks.tick() != view.tick() {
        return Err(ServerError::InvalidInput {
            field: "combat_tick",
        });
    }
    let environment = view.environment().ok_or(ServerError::Internal {
        invariant: "combat environment",
    })?;
    let difficulty =
        SurvivalDifficulty::from_wire(environment.difficulty).unwrap_or(SurvivalDifficulty::Normal);

    let mut hostiles = Vec::new();
    let mut passives = Vec::new();
    let mut players: Vec<&ActorRecord> = view.online_players().collect();
    for actor in view.actors() {
        match actor.key {
            ActorKey::Hostile(_) if actor.lifecycle == ActorLifecycle::Active => {
                hostiles.push(actor)
            }
            ActorKey::Passive(_) if actor.lifecycle == ActorLifecycle::Active => {
                passives.push(actor)
            }
            _ => {}
        }
    }
    for (count, ceiling, resource) in [
        (players.len(), usize::from(MAX_PLAYERS), Resource::Players),
        (hostiles.len(), 64, Resource::RuleEffects),
        (passives.len(), 32, Resource::RuleEffects),
    ] {
        if count > ceiling {
            return Err(ServerError::Capacity {
                resource,
                limit: ceiling,
                observed: count,
            });
        }
    }
    let ceiling = actor_limit.min(MAX_ACTORS);
    let count = players.len() + hostiles.len() + passives.len();
    if count > ceiling {
        return Err(ServerError::Capacity {
            resource: Resource::RuleEffects,
            limit: ceiling,
            observed: count,
        });
    }
    hostiles.sort_by_key(|actor| actor.key);
    players.sort_by_key(|actor| actor.key);
    passives.sort_by_key(|actor| actor.key);
    let hostile_count = hostiles.len();
    let player_end = hostile_count + players.len();

    let mut actors = Vec::with_capacity(count);
    for actor in hostiles.into_iter().chain(players).chain(passives) {
        let position = actor.motion.position().get();
        let eye_h = actor_eye_height(&view, actor.key, environment.tunables.eye_height());
        let eye = f64::from(position[1]) + f64::from(eye_h);
        if position
            .iter()
            .any(|value| !in_floor_bounds(f64::from(*value)))
            || !in_floor_bounds(eye)
        {
            return Err(ServerError::InvalidInput {
                field: "combat_actor",
            });
        }
        let key = actor.key;
        let runtime = view.runtime(key).ok_or(ServerError::Internal {
            invariant: "combat actor runtime",
        })?;
        if runtime.key != key {
            return Err(ServerError::Internal {
                invariant: "combat actor runtime",
            });
        }
        let hitbox = crate::rules::mobs::actor_hitbox(&view, actor);
        let (half_width, body_height) = (hitbox.half_width, hitbox.height);
        let prev_combat = runtime.combat;
        let (
            body_identity,
            prev_hostile_attack_cooldown,
            prev_hurt_cooldown,
            primary,
            hostile_kind,
            selected_slot,
            selected,
            mut next_combat,
        ) = match (&actor.body, key) {
            (ActorBody::Hostile(body), ActorKey::Hostile(_)) => {
                if !matches!(runtime.aux, ActorAux::Hostile(_)) {
                    return Err(ServerError::Internal {
                        invariant: "combat hostile runtime",
                    });
                }
                (
                    BodyIdentity::Mob(body.id),
                    u32::from(body.attack_cooldown),
                    u32::from(body.hurt_cooldown),
                    false,
                    body.kind,
                    0,
                    ItemStack::default(),
                    prev_combat,
                )
            }
            (ActorBody::Player(body), ActorKey::Player(_)) => {
                if !matches!(runtime.aux, ActorAux::Player { .. }) {
                    return Err(ServerError::Internal {
                        invariant: "combat player runtime",
                    });
                }
                let inventory = view.inventory(key).ok_or(ServerError::Internal {
                    invariant: "combat player inventory",
                })?;
                let slot = usize::from(inventory.selected.get());
                let held = inventory.slots[slot];
                let primary = runtime
                    .controls
                    .is_some_and(|control| control.actions().primary);
                let mut ticked = prev_combat.tick_attack(held.item);
                ticked.primary_held = primary;
                (
                    BodyIdentity::Player(body.player_id),
                    0,
                    runtime.hurt_cooldown,
                    primary,
                    0,
                    slot,
                    held,
                    ticked,
                )
            }
            (ActorBody::Passive(body), ActorKey::Passive(_)) => {
                if !matches!(runtime.aux, ActorAux::Passive(_)) {
                    return Err(ServerError::Internal {
                        invariant: "combat passive runtime",
                    });
                }
                (
                    BodyIdentity::Mob(body.id),
                    0,
                    runtime.hurt_cooldown,
                    false,
                    0,
                    0,
                    ItemStack::default(),
                    prev_combat,
                )
            }
            _ => {
                return Err(ServerError::Internal {
                    invariant: "combat actor body",
                });
            }
        };
        let hurt_cooldown = prev_hurt_cooldown.saturating_sub(1);
        if hurt_cooldown <= combat::INVULNERABLE_HALF {
            next_combat.last_hurt = 0.0;
        }
        actors.push(FrozenActor {
            key,
            body_identity,
            dimension: actor.dimension,
            position,
            half_width,
            body_height,
            on_ground: actor.motion.on_ground(),
            in_water: runtime.locomotion.was_touching_water,
            sprinting: runtime.locomotion.sprinting,
            fall_distance: runtime.fall_distance,
            yaw: actor.look.yaw(),
            pitch: actor.look.pitch(),
            health: actor.survival.health(),
            hostile_attack_cooldown: prev_hostile_attack_cooldown.saturating_sub(1),
            prev_hostile_attack_cooldown,
            hurt_cooldown,
            prev_hurt_cooldown,
            combat: next_combat,
            prev_combat,
            primary,
            hostile_kind,
            selected_slot,
            selected,
        });
    }

    let mut intents = Vec::new();
    let ceiling = intent_limit.min(MAX_INTENTS);
    let hostile_damage = combat::scale_hostile_damage(combat::HOSTILE_MELEE_DAMAGE, difficulty);
    if hostile_damage > 0.0 {
        for attack in attacks.entries() {
            let Ok(source_idx) = actors[..hostile_count]
                .binary_search_by_key(&ActorKey::Hostile(attack.attacker()), |a| a.key)
            else {
                continue;
            };
            let Ok(target_rel) = actors[hostile_count..player_end]
                .binary_search_by_key(&ActorKey::Player(attack.target()), |a| a.key)
            else {
                continue;
            };
            let target_idx = hostile_count + target_rel;
            let source = &actors[source_idx];
            let target = &actors[target_idx];
            let walker = crate::rules::mobs::NIGHTWALKER_PROFILE;
            if crate::rules::mobs::HostileKind::from_wire(source.hostile_kind)
                == Some(crate::rules::mobs::HostileKind::Nightwalker)
                && source.health > 0
                && source.hostile_attack_cooldown == 0
                && target.health > 0
                && source.dimension == target.dimension
                && crate::rules::mobs::within_melee_range(
                    source.position,
                    walker.width,
                    walker.height,
                    target.position,
                    engine::native::contracts::collision::PLAYER_WIDTH as f32,
                    target.body_height,
                )
                && combat::evaluate_hurt(
                    hostile_damage,
                    target.hurt_cooldown,
                    target.combat.last_hurt,
                )
                .is_some()
            {
                push_intent(
                    &mut intents,
                    ceiling,
                    Intent {
                        attacker: source_idx,
                        victim: target_idx,
                        damage: hostile_damage,
                        strength: 1.0,
                        player_attack: false,
                    },
                )?;
            }
        }
    }

    for source_idx in hostile_count..player_end {
        let source = &actors[source_idx];
        if !source.primary
            || source.health == 0
            || matches!(source.selected.item, ITEM_BOW | ITEM_BROKEN_BOW)
        {
            continue;
        }
        let stats = combat::weapon_stats(source.selected.item);
        let delay_ticks = combat::attack_strength_delay(stats.attack_speed).ceil() as u32;
        if source.prev_combat.primary_held && source.combat.attack_ticker < delay_ticks {
            continue;
        }
        let eye_h = actor_eye_height(&view, source.key, environment.tunables.eye_height());
        let eye = [
            source.position[0],
            source.position[1] + eye_h,
            source.position[2],
        ];
        let direction = look_direction(source.yaw, source.pitch);
        let mut chosen: Option<(usize, f32)> = None;
        for (target_idx, target) in actors.iter().enumerate() {
            if target_idx == source_idx
                || target.dimension != source.dimension
                || target.health == 0
            {
                continue;
            }
            if let Some(distance) = aabb_distance_with_size(
                eye,
                direction,
                target.position,
                target.half_width,
                target.body_height,
            ) && chosen.is_none_or(|(old_idx, current)| {
                distance < current
                    || distance == current && key_rank(target.key) < key_rank(actors[old_idx].key)
            }) {
                chosen = Some((target_idx, distance));
            }
        }
        if let Some((target_idx, distance)) = chosen {
            let target = &actors[target_idx];
            let strength =
                combat::attack_strength_scale(source.combat.attack_ticker, 0.5, stats.attack_speed);
            let mut damage = combat::scaled_melee_damage(stats.damage, strength);
            if combat::is_critical_hit(
                strength,
                source.fall_distance,
                source.on_ground,
                source.in_water,
                source.sprinting,
            ) {
                damage *= combat::CRIT_MULTIPLIER;
            }
            if combat::evaluate_hurt(damage, target.hurt_cooldown, target.combat.last_hurt)
                .is_none()
                || !clear_ray(&view, source.dimension, eye, direction, distance)?
            {
                continue;
            }
            push_intent(
                &mut intents,
                ceiling,
                Intent {
                    attacker: source_idx,
                    victim: target_idx,
                    damage,
                    strength,
                    player_attack: true,
                },
            )?;
        }
    }

    for intent in &intents {
        if intent.player_attack {
            ctx.check_mining_suppression(actors[intent.attacker].key)?;
        }
    }
    Ok(CombatFrame {
        tick: view.tick(),
        difficulty,
        actors,
        intents,
    })
}

pub(super) fn push_intent(
    intents: &mut Vec<Intent>,
    ceiling: usize,
    intent: Intent,
) -> Result<(), ServerError> {
    if intents.len() >= ceiling {
        return Err(ServerError::Capacity {
            resource: Resource::RuleEffects,
            limit: ceiling,
            observed: intents.len() + 1,
        });
    }
    intents.push(intent);
    Ok(())
}

pub(super) fn in_floor_bounds(value: f64) -> bool {
    value.is_finite() && value >= f64::from(i32::MIN) && value < f64::from(i32::MAX) + 1.0
}

pub(super) fn key_rank(key: ActorKey) -> (u8, u64) {
    match key {
        ActorKey::Player(id) => (1, id.get()),
        ActorKey::Hostile(id) => (2, id.get()),
        ActorKey::Passive(id) => (3, id.get()),
        ActorKey::Companion(_) => (4, 0),
    }
}

#[cfg(test)]
pub(super) fn aabb_distance(
    origin: [f32; 3],
    direction: [f32; 3],
    position: [f32; 3],
) -> Option<f32> {
    aabb_distance_with_size(origin, direction, position, 0.3, 1.8)
}

pub(super) fn aabb_distance_with_size(
    origin: [f32; 3],
    direction: [f32; 3],
    position: [f32; 3],
    half_width: f32,
    height: f32,
) -> Option<f32> {
    let min = [
        position[0] - half_width,
        position[1],
        position[2] - half_width,
    ];
    let max = [
        position[0] + half_width,
        position[1] + height,
        position[2] + half_width,
    ];
    let (mut near, mut far) = (-f32::MAX, f32::MAX);
    for axis in 0..3 {
        if direction[axis].abs() < 1e-6 {
            if origin[axis] < min[axis] || origin[axis] > max[axis] {
                return None;
            }
            continue;
        }
        let mut entry = (min[axis] - origin[axis]) / direction[axis];
        let mut exit = (max[axis] - origin[axis]) / direction[axis];
        if entry > exit {
            std::mem::swap(&mut entry, &mut exit);
        }
        near = near.max(entry);
        far = far.min(exit);
        if near > far {
            return None;
        }
    }
    if far < 0.0 {
        return None;
    }
    near = near.max(0.0);
    (near <= REACH).then_some(near)
}

pub(super) fn clear_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    eye: [f32; 3],
    direction: [f32; 3],
    target_distance: f32,
) -> Result<bool, ServerError> {
    let Some((start, end)) = ray_segment(eye, direction, REACH) else {
        return Err(ServerError::InvalidInput {
            field: "combat_actor",
        });
    };
    struct MeleeRayWorld<'a, 'b> {
        reader: &'b mut AuthorityRayReader<'a>,
    }
    impl RayWorld for MeleeRayWorld<'_, '_> {
        type Error = ();
        type Block = u16;
        fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
            self.reader
                .block(BlockPos::new(cell[0], cell[1], cell[2]))
                .ok_or(())
        }
        fn block_shape(
            &mut self,
            block: Self::Block,
            cell: [i32; 3],
            mode: RayBlockMode,
        ) -> Result<RayShape, Self::Error> {
            Ok(self
                .reader
                .block_shape(BlockPos::new(cell[0], cell[1], cell[2]), block, mode))
        }
        fn fluid_shape(
            &mut self,
            _block: Self::Block,
            _cell: [i32; 3],
            _mode: RayFluidMode,
        ) -> Result<RayShape, Self::Error> {
            Ok(RayShape::Empty)
        }
    }
    let mut reader = AuthorityRayReader::new(view, dimension);
    let mut ray_world = MeleeRayWorld {
        reader: &mut reader,
    };
    match clip_world(
        &mut ray_world,
        start,
        end,
        RayBlockMode::Collider,
        RayFluidMode::None,
        8 * 64,
    ) {
        Ok(Some(hit)) => {
            Ok(ray_distance_squared(start, hit.hit.location).sqrt() >= f64::from(target_distance))
        }
        Ok(None) => Ok(true),
        Err(RayError::World(()) | RayError::Traversal(RayTraversalError::VisitLimit)) => Ok(false),
        Err(RayError::Traversal(RayTraversalError::NonFinite)) => Err(ServerError::InvalidInput {
            field: "combat_actor",
        }),
    }
}
