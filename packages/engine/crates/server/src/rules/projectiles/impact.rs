use super::*;

/// Settle one hit against the latest overlay before the next projectile can
/// choose a target. All required target lanes and the owner confirmation are
/// constructed before the compound can remove the projectile.
pub(super) fn impact_effect(
    view: &AuthorityReadView<'_>,
    before: &ProjectileRecord,
    target: ActorKey,
    velocity: [f32; 3],
) -> Result<FlightStep, ServerError> {
    let mut actor = view.actor(target).cloned().ok_or_else(target_error)?;
    let impulse = projectile_impulse(velocity);
    let old_motion = actor.motion;
    let old_velocity = old_motion.velocity().get();
    let moved = [
        old_velocity[0] + impulse[0],
        old_velocity[1],
        old_velocity[2] + impulse[2],
    ];
    actor.motion = MotionState::new(MotionStateParts {
        position: old_motion.position(),
        velocity: FiniteVec3::try_new(moved).map_err(|_| target_error())?,
        on_ground: old_motion.on_ground(),
    });

    let mut parts = vec![remove(before)];
    let target_kind = match (&target, &mut actor.body) {
        (ActorKey::Player(_), ActorBody::Player(body)) => {
            let current = view.inventory(target).copied().ok_or_else(target_error)?;
            let mut runtime = view.runtime(target).cloned().ok_or_else(target_error)?;
            if runtime.key != target {
                return Err(target_error());
            }
            let mut updated = current;
            let points = inventory::armor_points(&current.armor);
            let effective = inventory::settle_damage(
                DamageCause::Projectile,
                i32::from(before.damage),
                points,
                &mut updated.armor,
            );
            let current_health =
                domain::survival::resolve_health(body.health, actor.survival.health());
            let new_health =
                (current_health - effective as f32).clamp(0.0, domain::survival::MAX_HEALTH);
            let health = domain::survival::health_to_wire(new_health);
            actor.survival = survival_with_health(
                actor.survival,
                health,
                inventory::armor_points(&updated.armor),
            )?;
            body.health = new_health;
            body.armor = updated.armor;
            runtime.eating = None;
            runtime.bow = None;
            parts.push(RuleEffect::Actor(actor));
            parts.push(RuleEffect::Inventory(InventoryPatch {
                actor: target,
                before: current,
                after: updated,
            }));
            parts.push(RuleEffect::Runtime(runtime));
            CombatTarget::Player
        }
        (ActorKey::Hostile(_), ActorBody::Hostile(body)) => {
            let current = domain::survival::resolve_health(body.health, actor.survival.health());
            let new_health =
                (current - f32::from(before.damage)).clamp(0.0, domain::survival::MAX_HEALTH);
            let health = domain::survival::health_to_wire(new_health);
            actor.survival =
                survival_with_health(actor.survival, health, actor.survival.armor_points())?;
            body.health = new_health;
            body.velocity = moved;
            parts.push(RuleEffect::Actor(actor));
            CombatTarget::Hostile
        }
        (ActorKey::Passive(_), ActorBody::Passive(body)) => {
            let mut runtime = view.runtime(target).cloned().ok_or_else(target_error)?;
            if runtime.key != target {
                return Err(target_error());
            }
            let ActorAux::Passive {
                flee_ticks,
                flee_from,
                graze_ticks,
                ..
            } = &mut runtime.aux
            else {
                return Err(target_error());
            };
            *flee_ticks = 60;
            *flee_from = Some(before.position);
            *graze_ticks = 0;
            let current = domain::survival::resolve_health(body.health, actor.survival.health());
            let new_health =
                (current - f32::from(before.damage)).clamp(0.0, domain::survival::MAX_HEALTH);
            let health = domain::survival::health_to_wire(new_health);
            actor.survival =
                survival_with_health(actor.survival, health, actor.survival.armor_points())?;
            body.health = new_health;
            body.velocity = moved;
            parts.push(RuleEffect::Actor(actor));
            parts.push(RuleEffect::Runtime(runtime));
            CombatTarget::Passive
        }
        _ => return Err(target_error()),
    };

    let event = if before.kind == ProjectileKind::Arrow && view.tick() != 0 {
        let ActorKey::Player(owner) = before.owner else {
            return Err(target_error());
        };
        let hit = CombatHit::try_new(view.tick(), before.damage, target_kind)
            .map_err(|_| target_error())?;
        Some(RoutedEvent::new(
            EventRecipient::Session(owner.get()),
            Event::CombatHit(hit),
        ))
    } else {
        None
    };
    Ok(FlightStep {
        effect: RuleEffect::Compound(parts),
        event,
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
    })
    .map_err(|_| target_error())
}
pub(super) fn projectile_impulse(velocity: [f32; 3]) -> [f32; 3] {
    let horizontal = [velocity[0], 0.0, velocity[2]];
    let squared = horizontal[0] * horizontal[0] + horizontal[2] * horizontal[2];
    if squared == 0.0 {
        return [0.0; 3];
    }
    // mgl32.Normalize multiplies by the f32 inverse length before the
    // shared f32 knockback speed, preserving source rounding order.
    let length = f64::from(squared).sqrt() as f32;
    let inverse = 1.0 / length;
    [
        horizontal[0] * inverse * 0.35,
        0.0,
        horizontal[2] * inverse * 0.35,
    ]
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

pub(super) fn block_hit_t(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    delta: [f32; 3],
) -> Result<Option<f32>, ServerError> {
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
            Ok(Some((dist / length64) as f32))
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
/// The earliest current AABB along the segment wins; target-kind and stable
/// ID break an exact-distance tie independently of actor iteration order.
pub(super) fn entity_hit(
    view: &AuthorityReadView<'_>,
    projectile: &ProjectileRecord,
    origin: [f32; 3],
    delta: [f32; 3],
) -> Option<(ActorKey, f32)> {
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
        let height = crate::core::actor_motion::actor_body_height(view, actor.key);
        let Some(t) = segment_aabb(origin, delta, actor.motion.position().get(), height) else {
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
    height: f32,
) -> Option<f32> {
    let minimum = [feet[0] - 0.3, feet[1], feet[2] - 0.3];
    let maximum = [feet[0] + 0.3, feet[1] + height, feet[2] + 0.3];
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
