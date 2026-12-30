use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct BlockImpact {
    pub t: f32,
    pub pos: BlockPos,
    pub block: u16,
    pub point: [f32; 3],
}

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
                runtime.eating = None;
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

pub(super) fn subscribed(
    dimension: Dimension,
    position: [f32; 3],
    scopes: &[ProjectileScope],
) -> bool {
    let x = (position[0] as f64).floor() / 16.0;
    let z = (position[2] as f64).floor() / 16.0;
    if x < i32::MIN as f64 || x > i32::MAX as f64 || z < i32::MIN as f64 || z > i32::MAX as f64 {
        return false;
    }
    let x = x.floor() as i64;
    let z = z.floor() as i64;
    scopes.iter().any(|scope| {
        scope.dimension == dimension
            && (x - i64::from(scope.center.x())).unsigned_abs() <= scope.radius
            && (z - i64::from(scope.center.z())).unsigned_abs() <= scope.radius
    })
}

fn capped_walk_endpoint(start: [f64; 3], delta: [f64; 3], length: f64) -> [f64; 3] {
    const MAX_WALK_DISTANCE: f64 = (MAX_RAY_CELLS as f64) + 2.0;
    let scale = if length > MAX_WALK_DISTANCE {
        MAX_WALK_DISTANCE / length
    } else {
        1.0
    };
    [
        start[0] + delta[0] * scale,
        start[1] + delta[1] * scale,
        start[2] + delta[2] * scale,
    ]
}

pub(super) fn block_hit(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    delta: [f32; 3],
) -> Result<Option<BlockImpact>, ServerError> {
    if origin.iter().chain(&delta).any(|v| !v.is_finite()) {
        return Err(ServerError::InvalidInput {
            field: "projectile_ray",
        });
    }
    let delta64 = delta.map(f64::from);
    let length64 = delta64[0].hypot(delta64[1]).hypot(delta64[2]);
    if !length64.is_finite() {
        return Err(ServerError::InvalidInput {
            field: "projectile_ray",
        });
    }
    if length64 < 1e-6 {
        return Ok(None);
    }
    let start = origin.map(f64::from);
    let end = capped_walk_endpoint(start, delta64, length64);
    struct ProjectileRayWorld<'a, 'b> {
        reader: &'b mut AuthorityRayReader<'a>,
    }
    impl RayWorld for ProjectileRayWorld<'_, '_> {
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
    let mut ray_world = ProjectileRayWorld {
        reader: &mut reader,
    };
    match clip_world(
        &mut ray_world,
        start,
        end,
        RayBlockMode::Collider,
        RayFluidMode::None,
        MAX_RAY_CELLS,
    ) {
        Ok(Some(hit)) => {
            let dist = ray_distance_squared(start, hit.hit.location).sqrt();
            let pos = BlockPos::new(hit.hit.cell[0], hit.hit.cell[1], hit.hit.cell[2]);
            let point = [
                hit.hit.location[0] as f32,
                hit.hit.location[1] as f32,
                hit.hit.location[2] as f32,
            ];
            Ok(Some(BlockImpact {
                t: (dist / length64) as f32,
                pos,
                block: hit.block,
                point,
            }))
        }
        Ok(None) | Err(RayError::World(())) => Ok(None),
        Err(RayError::Traversal(RayTraversalError::VisitLimit)) => Err(ray_capacity()),
        Err(RayError::Traversal(RayTraversalError::NonFinite)) => Err(ServerError::InvalidInput {
            field: "projectile_ray",
        }),
    }
}

pub(super) fn ray_capacity() -> ServerError {
    ServerError::Capacity {
        resource: Resource::RuleEffects,
        limit: MAX_RAY_CELLS,
        observed: MAX_RAY_CELLS + 1,
    }
}

pub(super) fn entity_hit(
    view: &AuthorityReadView<'_>,
    projectile: &ProjectileRecord,
    origin: [f32; 3],
    delta: [f32; 3],
) -> Option<(ActorKey, f32)> {
    let margin = combat::projectile_hit_margin(projectile.age);
    let mut best: Option<(ActorKey, f32, u8, u64)> = None;
    for actor in view.actors() {
        if actor.lifecycle != ActorLifecycle::Active
            || actor.dimension != projectile.dimension
            || actor.survival.health() == 0
        {
            continue;
        }
        let (kind_rank, id) = match actor.key {
            ActorKey::Player(session) if projectile.kind == ProjectileKind::Arrow => {
                if projectile.owner == actor.key {
                    continue;
                }
                (1, session.get())
            }
            ActorKey::Player(session) => (1, session.get()),
            ActorKey::Hostile(id) if projectile.kind == ProjectileKind::Arrow => (2, id.get()),
            ActorKey::Passive(id) if projectile.kind == ProjectileKind::Arrow => (3, id.get()),
            _ => continue,
        };
        let hitbox = crate::rules::mobs::actor_hitbox(view, actor);
        let feet = actor.motion.position().get();
        let Some(t) = segment_aabb(
            origin,
            delta,
            feet,
            hitbox.half_width,
            hitbox.height,
            margin,
        ) else {
            continue;
        };
        if best.as_ref().is_none_or(|(_, old_t, old_rank, old_id)| {
            t < *old_t || (t == *old_t && (kind_rank, id) < (*old_rank, *old_id))
        }) {
            best = Some((actor.key, t, kind_rank, id));
        }
    }
    best.map(|(key, t, _, _)| (key, t))
}

pub(super) fn segment_aabb(
    origin: [f32; 3],
    delta: [f32; 3],
    feet: [f32; 3],
    half_width: f32,
    height: f32,
    margin: f32,
) -> Option<f32> {
    let half_w = half_width + margin;
    let minimum = [feet[0] - half_w, feet[1] - margin, feet[2] - half_w];
    let maximum = [
        feet[0] + half_w,
        feet[1] + height + margin,
        feet[2] + half_w,
    ];
    let mut near: f32 = 0.0;
    let mut far: f32 = 1.0;
    for axis in 0..3 {
        if delta[axis].abs() < 1e-6 {
            if origin[axis] < minimum[axis] || origin[axis] > maximum[axis] {
                return None;
            }
            continue;
        }
        let mut entry = (minimum[axis] - origin[axis]) / delta[axis];
        let mut exit = (maximum[axis] - origin[axis]) / delta[axis];
        if entry > exit {
            (entry, exit) = (exit, entry);
        }
        near = near.max(entry);
        far = far.min(exit);
        if near > far {
            return None;
        }
    }
    Some(near)
}
