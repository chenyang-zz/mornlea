use super::*;

/// Stages non-firing BoneThrower bow timer updates onto runtime aux.
pub(super) fn apply_bow_update(
    ctx: &mut TickContext<'_>,
    update: BowStateUpdate,
) -> Result<(), ServerError> {
    let runtime = {
        let view = ctx.read();
        let Some(record) = view.actor(update.key) else {
            return Ok(());
        };
        if record.lifecycle != ActorLifecycle::Active {
            return Ok(());
        }
        let ActorBody::Hostile(body) = &record.body else {
            return Ok(());
        };
        if HostileKind::from_wire(body.kind) != Some(HostileKind::BoneThrower) || body.health <= 0.0
        {
            return Ok(());
        }
        let mut rt = runtime_for(&view, update.key, body);
        if let ActorAux::Hostile(aux) = &mut rt.aux {
            aux.see_time = update.see_time;
            aux.bow_draw_ticks = update.bow_draw_ticks;
            aux.attack_time = update.attack_time;
        }
        rt
    };
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "hostile bow staging",
        })
}

/// Settles one admitted BoneThrower shot: spawns the shard projectile with
/// difficulty-scaled spread and resets `bow_draw_ticks = 0` and `attack_time`.
pub(super) fn settle_shot(
    ctx: &mut TickContext<'_>,
    shot: &ShotStaging,
) -> Result<bool, ServerError> {
    let body = {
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
        body.clone()
    };
    if HostileKind::from_wire(body.kind) != Some(HostileKind::BoneThrower) || body.health <= 0.0 {
        return Ok(false);
    }
    let current_aux = hostile_aux(&ctx.read(), shot.key, &body);
    if current_aux.bow_draw_ticks < BOW_DRAW_TICKS {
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
        shot.difficulty,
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
        stuck: None,
        age: 0,
    };
    if projectiles::spawn(ctx, record).is_err() {
        return Ok(false);
    }
    let mut runtime = runtime_for(&ctx.read(), shot.key, &body);
    if let ActorAux::Hostile(aux) = &mut runtime.aux {
        aux.see_time = shot.see_time;
        aux.bow_draw_ticks = 0;
        aux.attack_time = shot.attack_time;
    }
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "hostile shot staging",
        })?;
    Ok(true)
}

fn runtime_for(
    view: &AuthorityReadView<'_>,
    key: ActorKey,
    body: &storage::HostileMob,
) -> ActorRuntime {
    match view.runtime(key) {
        Some(current) => current.clone(),
        None => ActorRuntime {
            key,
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
            eating: None,
            bow: None,
            path: None,
            drag: None,
            aux: ActorAux::Hostile(HostileAux::restored(body.no_action_ticks, body.fire_ticks)),
        },
    }
}

/// Horizon `rangedAttackUncertainty` (`undead.rs:285`): `14 - 4 * difficulty_level`
/// (`Easy = 10`, `Normal = 6`, `Hard = 2`) scaled by `0.0075` rad/component.
fn difficulty_level(difficulty: SurvivalDifficulty) -> f32 {
    match difficulty {
        SurvivalDifficulty::Peaceful => 0.0,
        SurvivalDifficulty::Easy => 1.0,
        SurvivalDifficulty::Normal => 2.0,
        SurvivalDifficulty::Hard => 3.0,
    }
}

fn shard_velocity(
    seed: i64,
    tick: u64,
    id: u64,
    aim: [f32; 3],
    difficulty: SurvivalDifficulty,
) -> [f32; 3] {
    let yaw = f64::from(-aim[0]).atan2(f64::from(-aim[2])) as f32;
    let pitch = f64::from(aim[1]).clamp(-1.0, 1.0).asin() as f32;
    let (yaw_offset, pitch_offset) = shot_spread(seed, tick, id, difficulty);
    let yaw = normalize_yaw(yaw + yaw_offset);
    let pitch = (pitch + pitch_offset).clamp(-QUARTER_PI, QUARTER_PI);
    let direction = look_direction(yaw, pitch);
    [
        direction[0] * SHOT_SPEED,
        direction[1] * SHOT_SPEED,
        direction[2] * SHOT_SPEED,
    ]
}

fn shot_spread(seed: i64, tick: u64, id: u64, difficulty: SurvivalDifficulty) -> (f32, f32) {
    let uncertainty = (14.0 - 4.0 * difficulty_level(difficulty)).max(0.0);
    let bound = uncertainty * SPREAD_PER_UNCERTAINTY;
    let hash = splitmix64(splitmix64(splitmix64((seed as u64) ^ SPREAD_SALT) ^ tick) ^ id);
    (
        spread_offset(hash, bound),
        spread_offset(splitmix64(hash), bound),
    )
}

fn spread_offset(hash: u64, bound: f32) -> f32 {
    let unit = (hash & (SPREAD_QUANTUM - 1)) as f32 / SPREAD_QUANTUM as f32;
    (unit * 2.0 - 1.0) * bound
}

pub(super) fn hostile_aux(
    view: &AuthorityReadView<'_>,
    key: ActorKey,
    body: &storage::HostileMob,
) -> HostileAux {
    match view.runtime(key).map(|rt| &rt.aux) {
        Some(ActorAux::Hostile(aux)) => *aux,
        _ => HostileAux::restored(body.no_action_ticks, body.fire_ticks),
    }
}

pub(super) fn hostile_fresh(view: &AuthorityReadView<'_>, key: ActorKey) -> bool {
    view.runtime(key).is_some_and(|runtime| match runtime.aux {
        ActorAux::Hostile(aux) => aux.fresh,
        _ => false,
    })
}

pub(super) fn hostile_id_of(record: &crate::core::contracts::ActorRecord) -> u64 {
    match &record.body {
        ActorBody::Hostile(body) => body.id,
        _ => u64::MAX,
    }
}
