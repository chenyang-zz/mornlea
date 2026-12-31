use super::*;

pub(super) fn settle_death(
    ctx: &mut TickContext<'_>,
    record: &ActorRecord,
    runtime: &ActorRuntime,
) -> Result<PhaseReport, ServerError> {
    let ActorBody::Player(save) = &record.body else {
        return Err(ServerError::Internal {
            invariant: "player survival body",
        });
    };
    take_own_charges(ctx, record.key)?;
    let position = record.motion.position().get();
    let motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new(position).map_err(|_| ServerError::Internal {
            invariant: "player survival staging",
        })?,
        velocity: FiniteVec3::try_new([0.0; 3]).map_err(|_| ServerError::Internal {
            invariant: "player survival staging",
        })?,
        on_ground: record.motion.on_ground(),
    });
    let survival = SurvivalState::try_new(SurvivalStateParts {
        health: health_to_wire(MAX_HEALTH),
        hunger: MAX_HUNGER,
        oxygen: MAX_AIR_SUPPLY as u16,
        saturation_zero: false,
        armor_points: record.survival.armor_points(),
        attack_ticker: domain::combat::MAX_ATTACK_TICKER,
        freeze_ticks: 0,
    })
    .map_err(|_| ServerError::Internal {
        invariant: "player survival staging",
    })?;
    let mut body = save.clone();
    body.health = MAX_HEALTH;
    body.hunger = MAX_HUNGER;
    body.saturation = INITIAL_SATURATION;
    body.exhaustion = 0.0;
    let settled = ActorRecord::try_new(
        record.key,
        ActorLifecycle::Respawning,
        record.dimension,
        motion,
        record.look,
        survival,
        ActorBody::Player(body),
    )
    .map_err(|_| ServerError::Internal {
        invariant: "player survival staging",
    })?;
    ctx.stage(RuleEffect::Actor(settled))
        .map_err(|_| ServerError::Internal {
            invariant: "player survival staging",
        })?;
    let mut item_cooldowns = runtime.item_cooldowns.clone();
    let cleared = item_cooldowns.clear();
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        locomotion: domain::LocomotionState::default(),
        combat: crate::core::contracts::CombatRuntime::default(),
        hurt_cooldown: 0,
        air_supply: MAX_AIR_SUPPLY,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: INITIAL_SATURATION,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        item_cooldowns,
        ..runtime.clone()
    }))
    .map_err(|_| ServerError::Internal {
        invariant: "player survival staging",
    })?;
    if !cleared.is_empty() {
        if let ActorKey::Player(session) = record.key {
            crate::rules::cooldowns::emit_cleared(ctx, session, cleared)?;
        }
    }
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}

pub(super) fn regen_starvation(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    record: &ActorRecord,
    runtime: &ActorRuntime,
    environment: &EnvironmentState,
    difficulty: SurvivalDifficulty,
) -> Result<PhaseReport, ServerError> {
    let ActorBody::Player(save) = &record.body else {
        return Err(ServerError::Internal {
            invariant: "player survival body",
        });
    };
    let mut work = load_work(record, runtime);
    let outcome = work.food.tick(work.health, difficulty, true);
    if outcome.heal > 0.0 && work.health > 0.0 {
        work.health = (work.health + outcome.heal).min(MAX_HEALTH);
    }
    if outcome.starvation_damage > 0.0 {
        let dealt = apply_damage(&mut work, outcome.starvation_damage);
        emit_damage(ctx, session, dealt)?;
    }
    if difficulty == SurvivalDifficulty::Peaceful && work.health > 0.0 {
        work.peaceful_tick = work.peaceful_tick.wrapping_add(1) % 20;
        if work.peaceful_tick == 0 && work.health < MAX_HEALTH {
            work.health = (work.health + 1.0).min(MAX_HEALTH);
        }
        if work.peaceful_tick.is_multiple_of(10) && work.food.food < MAX_HUNGER {
            work.food.food += 1;
        }
    }
    let (next_freeze, cold_damage) = {
        let view = ctx.read();
        let position = record.motion.position().get();
        let biome = match (
            clamp_block(position[0]),
            clamp_block(position[1]),
            clamp_block(position[2]),
        ) {
            (Some(x), Some(y), Some(z)) => view.biome(record.dimension, BlockPos::new(x, y, z)),
            _ => None,
        };
        let ambient = crate::rules::environment::ambient_temperature_in_biome(
            environment,
            record.dimension,
            position[1],
            biome,
        );
        let heat = nearby_heat_bonus_c(&view, record.dimension, position);
        let worn_armor = view
            .inventory(record.key)
            .map_or(&save.armor, |inventory| &inventory.armor);
        let armor_pieces = intact_armor_pieces(worn_armor);
        let effective = effective_temperature_c(ambient, heat, armor_pieces);
        step_freeze_ticks(work.freeze_ticks, effective, difficulty, view.tick())
    };
    work.freeze_ticks = next_freeze;
    if cold_damage > 0.0 && work.health > 0.0 {
        let dealt = apply_damage(&mut work, cold_damage);
        emit_damage(ctx, session, dealt)?;
    }
    write_back(
        ctx,
        record,
        runtime,
        &work,
        runtime.controls,
        runtime.fall_distance,
    )?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}

pub(super) fn oxygen(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    record: &ActorRecord,
    runtime: &ActorRuntime,
    tunables: RuleTunables,
) -> Result<PhaseReport, ServerError> {
    let position = record.motion.position().get();
    let pose = runtime.locomotion.pose;
    let eye_in_fluid = crate::core::actor_motion::submersion_state(
        &ctx.read(),
        record.dimension,
        position,
        pose.height(),
        pose.eye_height(tunables.eye_height()),
    )?
    .eye_in_water;
    let mut work = load_work(record, runtime);
    let (next_air, drown_damage) = step_air_supply(work.air_supply, eye_in_fluid);
    work.air_supply = next_air;
    if drown_damage > 0.0 {
        let dealt = apply_damage(&mut work, drown_damage);
        emit_damage(ctx, session, dealt)?;
    }
    let controls = held_control(ctx, session, runtime.controls);
    write_back(ctx, record, runtime, &work, controls, runtime.fall_distance)?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}
