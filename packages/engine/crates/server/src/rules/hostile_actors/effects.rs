use super::*;

/// The `HostileMotion` batch: spawn admission first (one candidate), then the
/// movement advance in ascending-id order, mirroring `advanceHostiles`
/// (`hostile.go`) minus the action intents the combat node owns.
pub(super) fn hostile_motion(ctx: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    let environment = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "hostile environment snapshot",
        })?;
    let mut entries = collect_hostiles(ctx)?;
    let examined = entries.len();

    // Spawn admission (`advanceHostileSpawn`): exactly one candidate is
    // derived and validated per tick; a refused candidate ends the attempt
    // for this tick.
    if let Some(spawned) = spawn_admission(ctx, &environment, &entries)? {
        // The fresh hostile joins the movement pass below, where its fresh
        // flag is consumed: spawn order runs before physics and a new body
        // moves from the next tick (`advanceHostileMovement` fresh rule).
        entries.push(spawned);
        entries.sort_by_key(|entry| entry.id());
    }

    // Movement advance (`advanceHostileMovement`): each body steps exactly
    // once, in id order, through the shared physics kernels.
    let mut path_scratch = ctx.take_path_scratch();
    let motion_result = (|| -> Result<(), ServerError> {
        for entry in entries.iter_mut() {
            if entry.dead {
                continue;
            }
            if entry.fresh {
                // A just-spawned body skips its first movement tick; clearing
                // the flag is the skip's only observable effect.
                entry.fresh = false;
                entry.dirty = true;
                continue;
            }
            advance_movement(ctx, &environment, entry, &mut path_scratch)?;
        }
        Ok(())
    })();
    ctx.restore_path_scratch(path_scratch);
    motion_result?;

    let applied = stage_entries(ctx, &entries)?;
    Ok(PhaseReport {
        examined: examined + 1,
        applied,
        carried: 0,
        rejected: 0,
    })
}
/// The `HostileBurnDistant` batch: daylight burn for the whole set, then the
/// distant-despawn counters, mirroring the Go orchestration order
/// (`advanceHostileBurn` before `advanceHostileDistant` so a burn death is
/// never preempted by a no-drop removal).
pub(super) fn hostile_burn_distant(ctx: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    let environment = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "hostile environment snapshot",
        })?;
    let mut entries = collect_hostiles(ctx)?;
    let examined = entries.len();

    let phase = effective_day_phase_at(
        environment.world_time,
        environment.day_phase_offset,
        environment.season_offset,
    );
    // Burn window mirror (`phaseIsDay` in `hostile.go`): the sun is above
    // the horizon for effective phases 1..=11999 only.
    let is_day = (1..=11999).contains(&phase);
    let view = ctx.read();
    for entry in &mut entries {
        if entry.dead {
            continue;
        }
        let previous = (entry.fire_ticks, entry.body.health.to_bits());
        if !is_day {
            // Night or a warp-invalid phase resets every timer
            // (`resetHostileBurnTimers`).
            entry.fire_ticks = COOLDOWN_PERIOD_TICKS as u16;
        } else if sky_exposed(&view, entry.dimension, entry.body.position)? {
            // Exposed: the timer counts down and every zero deals one point
            // of burn damage before restarting (`advanceHostileBurn`).
            if entry.fire_ticks > 0 {
                entry.fire_ticks -= 1;
            }
            if entry.fire_ticks == 0 {
                entry.fire_ticks = COOLDOWN_PERIOD_TICKS as u16;
                if entry.body.health > 0.0 {
                    entry.body.health = (entry.body.health - 1.0).max(0.0);
                    // Death and combat consume survival health; the save body
                    // must mirror that same burn without resetting other stats.
                    entry.survival = SurvivalState::try_new(SurvivalStateParts {
                        health: domain::survival::health_to_wire(entry.body.health),
                        oxygen: entry.survival.oxygen(),
                        hunger: entry.survival.hunger(),
                        saturation_zero: entry.survival.saturation_zero(),
                        armor_points: entry.survival.armor_points(),
                    })
                    .map_err(|_| ServerError::Internal {
                        invariant: "hostile staging",
                    })?;
                }
            }
        } else {
            // Roofed bodies reset exactly like night (`advanceHostileBurn`
            // covered branch).
            entry.fire_ticks = COOLDOWN_PERIOD_TICKS as u16;
        }
        if (entry.fire_ticks, entry.body.health.to_bits()) != previous {
            entry.body.fire_ticks = entry.fire_ticks;
            entry.dirty = true;
        }
    }

    // Distant pass (`advanceHostileDistant`): bodies that just burned to
    // zero are skipped so the death settlement node owns them; everyone
    // else accumulates out of range of every active same-dimension player
    // and resets inside the boundary. Health-zero bodies keep their counter
    // untouched.
    for entry in &mut entries {
        if entry.dead || entry.body.health <= 0.0 {
            continue;
        }
        let within = player_within(
            ctx,
            entry.dimension,
            entry.body.position,
            DISTANT_RADIUS * DISTANT_RADIUS,
        );
        let previous = entry.no_action_ticks;
        if within {
            entry.no_action_ticks = 0;
        } else {
            entry.no_action_ticks = entry.no_action_ticks.saturating_add(1);
            if entry.no_action_ticks >= MAX_DISTANT_TICKS {
                entry.remove();
            }
        }
        if entry.no_action_ticks != previous {
            entry.body.no_action_ticks = entry.no_action_ticks;
            entry.dirty = true;
        }
    }

    let applied = stage_entries(ctx, &entries)?;

    Ok(PhaseReport {
        examined,
        applied,
        carried: 0,
        rejected: 0,
    })
}
/// Collects active hostile actors in ascending-id order with their runtime
/// transients merged in.
pub(super) fn collect_hostiles(ctx: &TickContext<'_>) -> Result<Vec<HostileEntry>, ServerError> {
    let view = ctx.read();
    let mut entries: Vec<HostileEntry> = view
        .actors()
        .iter()
        .filter(|actor| {
            matches!(actor.key, ActorKey::Hostile(_)) && actor.lifecycle == ActorLifecycle::Active
        })
        .map(|actor| HostileEntry::from_record(actor, view.runtime(actor.key)))
        .collect();
    entries.sort_by_key(|entry| entry.id());
    Ok(entries)
}
