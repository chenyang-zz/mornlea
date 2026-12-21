use super::*;

/// Death settlement mirror (`settleDeath` in
/// `packages/server/sim/entity/death.go` with `beginReset` in
/// `packages/server/sim/entity/player.go`): full health, fixed hunger,
/// cleared transients and a non-active lifecycle, staged exactly once. The
/// position stays because spatial restore to the anchor or bed needs the
/// pending restore scan; the velocity zeroes like the reference reset, and
/// the bed record carries forward unverified. Drops and crafting recovery
/// belong to their own nodes. Staged silently: the tick's confirmed pose is
/// assembled after settlement, so no half-dead record is ever emitted.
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
    // Death resets the hunger state to fixed values, discarding exhaustion
    // accounting with it: pending charge receipts for this actor drop here,
    // mirroring `resetHunger` zeroing the exhaustion lanes.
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
        health: MAX_HEALTH,
        hunger: MAX_HUNGER,
        oxygen: MAX_OXYGEN,
        saturation_zero: false,
        armor_points: record.survival.armor_points(),
    })
    .map_err(|_| ServerError::Internal {
        invariant: "player survival staging",
    })?;
    let mut body = save.clone();
    body.health = MAX_HEALTH;
    body.hunger = MAX_HUNGER;
    body.saturation_milli = INITIAL_SATURATION_MILLI;
    body.exhaustion_milli = 0;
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
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        locomotion: domain::LocomotionState::default(),
        oxygen: MAX_OXYGEN,
        peak_y: position[1],
        exhaustion_milli: 0,
        saturation_milli: u32::from(INITIAL_SATURATION_MILLI),
        since_damage_ticks: 0,
        drown_ticks: 0,
        starvation_ticks: 0,
        eating: None,
        ..runtime.clone()
    }))
    .map_err(|_| ServerError::Internal {
        invariant: "player survival staging",
    })?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}
/// Pre-motion regen and starvation mirror (`advanceHealthRegen` with
/// `regenHungerThreshold` and `restoreFullHunger`, then `advanceStarvation`):
/// the counter increments below max health before the gate, the heal lands
/// above the configured delay on its interval with a 6000 charge shared across
/// difficulties, peaceful restores after the charge, and starvation clears
/// above zero hunger, skips peaceful, freezes non-hard at one health, and
/// damages on the configured interval otherwise.
pub(super) fn regen_starvation(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    record: &ActorRecord,
    runtime: &ActorRuntime,
    difficulty: Difficulty,
    tunables: RuleTunables,
) -> Result<PhaseReport, ServerError> {
    let exhaustion_threshold = tunables.exhaustion_threshold_milli();
    let mut work = load_work(record, runtime);
    if work.health < MAX_HEALTH {
        work.since_damage_ticks = work.since_damage_ticks.wrapping_add(1);
        let threshold = match difficulty {
            Difficulty::Peaceful => 0,
            Difficulty::Normal | Difficulty::Hard => tunables.regen_hunger_threshold(),
        };
        if work.hunger >= threshold
            && work.since_damage_ticks > tunables.regen_delay_ticks()
            && (work.since_damage_ticks - tunables.regen_delay_ticks())
                .is_multiple_of(tunables.regen_interval_ticks().max(1))
        {
            work.health += 1;
            settle_exhaustion(&mut work, REGEN_EXHAUSTION_MILLI, exhaustion_threshold);
            if difficulty == Difficulty::Peaceful {
                work.hunger = MAX_HUNGER;
                work.saturation_milli = FULL_SATURATION_MILLI;
            }
        }
    }
    if work.hunger > 0 {
        work.starvation_ticks = 0;
    } else if difficulty != Difficulty::Peaceful {
        // Non-hard keeps the reference floor: at one health the timer freezes
        // instead of advancing, so no banked damage lands after recovery.
        if difficulty != Difficulty::Hard && work.health <= 1 {
            // Timer frozen by leaving it untouched.
        } else {
            work.starvation_ticks = work.starvation_ticks.wrapping_add(1);
            if work.starvation_ticks >= tunables.starvation_interval_ticks().max(1) {
                work.starvation_ticks = 0;
                let dealt = apply_damage(&mut work, 1);
                emit_damage(ctx, session, dealt)?;
            }
        }
    }
    write_back(
        ctx,
        record,
        runtime,
        &work,
        runtime.controls,
        runtime.peak_y,
    )?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}
/// Pre-physics eye-submersion mirror (`advanceOxygen` in
/// `packages/server/sim/entity/oxygen.go`, called with the tick-start eye
/// flag in `advanceActivePlayers`): dry eyes refill immediately, wet ticks
/// drain one oxygen, and zero oxygen uses the configured damage interval.
/// Held controls remain raw; hunger and sneak gates belong to local physics.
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
    if !eye_in_fluid {
        work.oxygen = MAX_OXYGEN;
        work.drown_ticks = 0;
    } else if work.oxygen > 0 {
        work.oxygen -= 1;
    } else {
        work.drown_ticks = work.drown_ticks.wrapping_add(1);
        if work.drown_ticks >= tunables.drown_interval_ticks().max(1) {
            work.drown_ticks = 0;
            let dealt = apply_damage(&mut work, 1);
            emit_damage(ctx, session, dealt)?;
        }
    }
    let controls = held_control(ctx, session, runtime.controls);
    write_back(ctx, record, runtime, &work, controls, runtime.peak_y)?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}
