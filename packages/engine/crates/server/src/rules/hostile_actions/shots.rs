use super::*;

/// Settles one admitted shot through the accepted ports: the shard spawns
/// with an ID from the derive port, and on success the 40-cooldown stages.
/// A stale candidate (kind, liveness or cooldown changed) or a refused
/// spawn stages nothing, consumes no cooldown, and never blocks the other
/// intents.
pub(super) fn settle_shot(
    ctx: &mut TickContext<'_>,
    shot: &ShotStaging,
) -> Result<bool, ServerError> {
    let (kind, health, distant_ticks, burn_cooldown) = {
        let view = ctx.read();
        let Some(record) = view.actor(shot.key) else {
            return Ok(false);
        };
        if record.lifecycle != ActorLifecycle::Active {
            return Ok(false);
        }
        let ActorBody::Hostile(body) = &record.body else {
            return Ok(false);
        };
        (
            body.kind,
            body.health,
            body.distant_ticks,
            body.burn_cooldown,
        )
    };
    if kind != HURLER || health <= 0.0 {
        return Ok(false);
    }
    if hostile_cooldown(&ctx.read(), shot.key) != 0 {
        return Ok(false);
    }
    let environment = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "hostile action environment",
        })?;
    let eye = FiniteVec3::try_new(shot.eye).map_err(|_| ServerError::Internal {
        invariant: "hostile shot eye",
    })?;
    let velocity = FiniteVec3::try_new(shard_velocity(
        environment.seed,
        ctx.read().tick(),
        shot.hostile_id,
        shot.aim,
    ))
    .map_err(|_| ServerError::Internal {
        invariant: "hostile shot velocity",
    })?;
    let id = match projectiles::derive_spawn_id(
        ctx,
        ProjectileKind::Shard,
        shot.dimension,
        shot.key,
        eye,
    ) {
        Ok(id) => id,
        Err(_) => return Ok(false),
    };
    let record = ProjectileRecord {
        id,
        owner: shot.key,
        dimension: shot.dimension,
        position: eye,
        velocity,
        kind: ProjectileKind::Shard,
        base_damage: SHOT_DAMAGE,
        critical: false,
        in_ground: false,
        in_ground_ticks: 0,
        stuck_block: None,
        age: 0,
    };
    if projectiles::spawn(ctx, record).is_err() {
        return Ok(false);
    }
    let runtime = match ctx.read().runtime(shot.key) {
        Some(current) => {
            let mut staged = current.clone();
            if let ActorAux::Hostile { shoot_cooldown, .. } = &mut staged.aux {
                *shoot_cooldown = SHOT_COOLDOWN;
            }
            staged
        }
        None => ActorRuntime {
            key: shot.key,
            controls: None,
            locomotion: domain::LocomotionState::default(),
            has_view: false,
            reset: false,
            combat: Default::default(),
            hurt_cooldown: 0,
            burn_cooldown: u32::from(burn_cooldown),
            air_supply: 0,
            fall_distance: 0.0,
            exhaustion: 0.0,
            saturation: 0.0,
            food_timer: 0,
            peaceful_tick: 0,
            eating: None,
            bow: None,
            path: None,
            drag: None,
            aux: ActorAux::Hostile {
                distant_ticks,
                shoot_cooldown: SHOT_COOLDOWN,
                fresh: false,
            },
        },
    };
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "hostile shot staging",
        })?;
    Ok(true)
}
/// Folds the normalized aim into a shard velocity: yaw/pitch plus the
/// deterministic spread offsets, pitch clamped, speed rebuilt
/// (`hostileShardVelocity`).
pub(super) fn shard_velocity(seed: i64, tick: u64, id: u64, aim: [f32; 3]) -> [f32; 3] {
    let yaw = f64::from(-aim[0]).atan2(f64::from(-aim[2])) as f32;
    let pitch = f64::from(aim[1]).clamp(-1.0, 1.0).asin() as f32;
    let (yaw_offset, pitch_offset) = shot_spread(seed, tick, id);
    let yaw = normalize_yaw(yaw + yaw_offset);
    let pitch = (pitch + pitch_offset).clamp(-QUARTER_PI, QUARTER_PI);
    let direction = look_direction(yaw, pitch);
    [
        direction[0] * SHOT_SPEED,
        direction[1] * SHOT_SPEED,
        direction[2] * SHOT_SPEED,
    ]
}
/// Deterministic shot spread from seed, executing tick and hostile ID
/// (`HostileShotSpread`): two independent uniform offsets within the fixed
/// bound, no process randomness.
pub(super) fn shot_spread(seed: i64, tick: u64, id: u64) -> (f32, f32) {
    let hash = splitmix64(splitmix64(splitmix64((seed as u64) ^ SPREAD_SALT) ^ tick) ^ id);
    (spread_offset(hash), spread_offset(splitmix64(hash)))
}
/// Maps one draw into the symmetric uniform bound.
pub(super) fn spread_offset(hash: u64) -> f32 {
    let unit = (hash & (SPREAD_QUANTUM - 1)) as f32 / SPREAD_QUANTUM as f32;
    (unit * 2.0 - 1.0) * SPREAD_MAX_RADIANS
}
/// The pre-step shoot cooldown: the staged runtime transient, or ready when
/// no runtime was staged (restored records refire immediately).
pub(super) fn hostile_cooldown(view: &AuthorityReadView<'_>, key: ActorKey) -> u32 {
    view.runtime(key).map_or(0, |runtime| match runtime.aux {
        ActorAux::Hostile { shoot_cooldown, .. } => shoot_cooldown,
        _ => 0,
    })
}
/// Whether the pre-step runtime still marks the hostile freshly spawned.
pub(super) fn hostile_fresh(view: &AuthorityReadView<'_>, key: ActorKey) -> bool {
    view.runtime(key).is_some_and(|runtime| match runtime.aux {
        ActorAux::Hostile { fresh, .. } => fresh,
        _ => false,
    })
}
/// Sort key for ascending-ID planning order.
pub(super) fn hostile_id_of(record: &crate::core::contracts::ActorRecord) -> u64 {
    match &record.body {
        ActorBody::Hostile(body) => body.id,
        _ => u64::MAX,
    }
}
/// Squared horizontal distance, the only comparison domain the radius rules
/// use (`horizontalDistanceSq` in `hostile.go`).
pub(super) fn horizontal_distance_sq(from: [f32; 3], to: [f32; 3]) -> f32 {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    dx * dx + dz * dz
}
/// Reject an unrepresentable eye cell before the numerical ray can alias it.
pub(super) fn floor_to_i32(value: f32) -> Result<i32, ServerError> {
    let floored = f64::from(value).floor();
    if !floored.is_finite() || !((i32::MIN as f64)..=(i32::MAX as f64)).contains(&floored) {
        Err(ServerError::InvalidInput { field: "actor" })
    } else {
        Ok(floored as i32)
    }
}
/// Yaw normalization mirror (`normalizeYaw` in
/// `packages/server/sim/entity/placement.go`): into [-pi, pi).
pub(super) fn normalize_yaw(yaw: f32) -> f32 {
    let mut normalized = (f64::from(yaw) + std::f64::consts::PI) % (2.0 * std::f64::consts::PI);
    if normalized < 0.0 {
        normalized += 2.0 * std::f64::consts::PI;
    }
    (normalized - std::f64::consts::PI) as f32
}
/// The repository's shared SplitMix64 mixer (`sampler.SplitMix64` in
/// `packages/server/updates/sampler.go`).
pub(super) fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}
