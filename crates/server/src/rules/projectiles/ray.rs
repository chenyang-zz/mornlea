use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct BlockImpact {
    pub t: f32,
    pub pos: BlockPos,
    pub block: u16,
    pub point: [f32; 3],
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
