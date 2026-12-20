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
    let mut hostiles = Vec::new();
    let mut passives = Vec::new();
    // Players come only from the shared online roster.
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
    let mut actors = Vec::with_capacity(count);
    for actor in hostiles.into_iter().chain(players).chain(passives) {
        let position = actor.motion.position().get();
        let eye = f64::from(position[1]) + f64::from(environment.tunables.eye_height());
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
        let (
            body_identity,
            attack_cooldown,
            hurt_cooldown,
            primary,
            hostile_kind,
            selected_slot,
            selected,
            armor_points,
        ) = match (&actor.body, key) {
            (ActorBody::Hostile(body), ActorKey::Hostile(_)) => {
                if !matches!(runtime.aux, ActorAux::Hostile { .. }) {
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
                    0,
                )
            }
            (ActorBody::Player(_), ActorKey::Player(_)) => {
                if runtime.key != key || !matches!(runtime.aux, ActorAux::Player { .. }) {
                    return Err(ServerError::Internal {
                        invariant: "combat player runtime",
                    });
                }
                let inventory = view.inventory(key).ok_or(ServerError::Internal {
                    invariant: "combat player inventory",
                })?;
                let slot = usize::from(inventory.selected.get());
                let ActorBody::Player(body) = &actor.body else {
                    unreachable!()
                };
                (
                    BodyIdentity::Player(body.player_id),
                    runtime.attack_cooldown,
                    runtime.hurt_cooldown,
                    runtime
                        .controls
                        .is_some_and(|control| control.actions().primary),
                    0,
                    slot,
                    inventory.slots[slot],
                    inventory::armor_points(&inventory.armor),
                )
            }
            (ActorBody::Passive(_), ActorKey::Passive(_)) => {
                if !matches!(runtime.aux, ActorAux::Passive { .. }) {
                    return Err(ServerError::Internal {
                        invariant: "combat passive runtime",
                    });
                }
                let ActorBody::Passive(body) = &actor.body else {
                    unreachable!()
                };
                (
                    BodyIdentity::Mob(body.id),
                    0,
                    0,
                    false,
                    0,
                    0,
                    ItemStack::default(),
                    0,
                )
            }
            _ => {
                return Err(ServerError::Internal {
                    invariant: "combat actor body",
                });
            }
        };
        actors.push(FrozenActor {
            key,
            body_identity,
            dimension: actor.dimension,
            position,
            yaw: actor.look.yaw(),
            pitch: actor.look.pitch(),
            health: actor.survival.health(),
            attack_cooldown: attack_cooldown.saturating_sub(1),
            hurt_cooldown: hurt_cooldown.saturating_sub(1),
            primary,
            hostile_kind,
            selected_slot,
            selected,
            armor_points,
        });
    }
    let mut intents = Vec::new();
    let ceiling = intent_limit.min(MAX_INTENTS);
    for attack in attacks.entries() {
        let source = actors
            .iter()
            .find(|actor| actor.key == ActorKey::Hostile(attack.attacker()));
        let target = actors
            .iter()
            .find(|actor| actor.key == ActorKey::Player(attack.target()));
        if let (Some(source), Some(target)) = (source, target) {
            let delta = [
                source.position[0] - target.position[0],
                source.position[2] - target.position[2],
            ];
            if source.hostile_kind == WALKER_KIND
                && source.health > 0
                && source.attack_cooldown == 0
                && target.health > 0
                && target.hurt_cooldown == 0
                && source.dimension == target.dimension
                && delta[0] * delta[0] + delta[1] * delta[1] <= 1.8 * 1.8
            {
                push_intent(
                    &mut intents,
                    ceiling,
                    Intent {
                        attacker: source.clone(),
                        victim: target.clone(),
                        damage: 3,
                        player_attack: false,
                    },
                )?;
            }
        }
    }
    for source in actors
        .iter()
        .filter(|actor| matches!(actor.key, ActorKey::Player(_)))
    {
        if !source.primary
            || source.health == 0
            || source.attack_cooldown != 0
            || matches!(source.selected.item, 62 | 65)
        {
            continue;
        }
        let eye = [
            source.position[0],
            source.position[1] + environment.tunables.eye_height(),
            source.position[2],
        ];
        let direction = look_direction(source.yaw, source.pitch);
        let mut chosen: Option<(&FrozenActor, f32)> = None;
        for target in &actors {
            if target.key == source.key
                || target.dimension != source.dimension
                || target.health == 0
            {
                continue;
            }
            if let Some(distance) = aabb_distance(eye, direction, target.position)
                && chosen.is_none_or(|(old, current)| {
                    distance < current
                        || distance == current && key_rank(target.key) < key_rank(old.key)
                })
            {
                chosen = Some((target, distance));
            }
        }
        if let Some((target, distance)) = chosen {
            if target.hurt_cooldown != 0
                || !clear_ray(&view, source.dimension, eye, direction, distance)?
            {
                continue;
            }
            let damage = match source.selected.item {
                47 => 4,
                48 => 5,
                49 => 6,
                _ => 2,
            };
            push_intent(
                &mut intents,
                ceiling,
                Intent {
                    attacker: source.clone(),
                    victim: target.clone(),
                    damage,
                    player_attack: true,
                },
            )?;
        }
    }
    for intent in &intents {
        if intent.player_attack {
            ctx.check_mining_suppression(intent.attacker.key)?;
        }
    }
    Ok(CombatFrame {
        tick: view.tick(),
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
pub(super) fn aabb_distance(
    origin: [f32; 3],
    direction: [f32; 3],
    position: [f32; 3],
) -> Option<f32> {
    let min = [position[0] - 0.3, position[1], position[2] - 0.3];
    let max = [position[0] + 0.3, position[1] + 1.8, position[2] + 0.3];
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
