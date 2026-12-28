use super::*;

const SUN_BURN_SALT: u64 = 0x5355_4E42_5552_4E21;
const SUN_IGNITE_TICKS: u16 = 160;
const FIRE_DAMAGE_INTERVAL: u16 = 20;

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

    let difficulty =
        SurvivalDifficulty::from_wire(environment.difficulty).unwrap_or(SurvivalDifficulty::Normal);
    if difficulty == SurvivalDifficulty::Peaceful {
        for entry in &mut entries {
            entry.remove();
        }
        let applied = stage_entries(ctx, &entries)?;
        return Ok(PhaseReport {
            examined,
            applied,
            carried: 0,
            rejected: 0,
        });
    }

    let players = collect_active_players(&ctx.read())?;
    if let Some(spawned) = spawn_admission(ctx, &environment, &players, &entries)? {
        entries.push(spawned);
        entries.sort_by_key(|entry| entry.id());
    }

    let mut path_scratch = ctx.take_path_scratch();
    let motion_result = (|| -> Result<(), ServerError> {
        for entry in entries.iter_mut() {
            if entry.dead {
                continue;
            }
            if entry.aux.fresh {
                entry.aux.fresh = false;
                entry.dirty = true;
                continue;
            }
            advance_movement(ctx, &environment, &players, entry, &mut path_scratch)?;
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
    let view = ctx.read();
    let players = collect_active_players(&view)?;

    let difficulty =
        SurvivalDifficulty::from_wire(environment.difficulty).unwrap_or(SurvivalDifficulty::Normal);
    let peaceful = difficulty == SurvivalDifficulty::Peaceful;
    let phase = effective_day_phase_at(
        environment.world_time,
        environment.day_phase_offset,
        environment.season_offset,
    );
    let daylight = is_daylight(phase);
    let thundering = environment.weather == Weather::Thunder;
    let weather_raining = environment.weather != Weather::Clear;
    let darken = sky_darken(phase, thundering);

    for entry in &mut entries {
        if entry.dead {
            continue;
        }
        let raining = weather_raining && entry.dimension.facts().allows_precipitation();
        let profile = entry.profile();
        let previous = (
            entry.aux.fire_ticks,
            entry.aux.no_action_ticks,
            entry.body.health.to_bits(),
            entry.body.hurt_cooldown,
            entry.combat.last_hurt.to_bits(),
        );
        let need_fire_env = entry.aux.fire_ticks > 0
            || (profile.burns_in_daylight && entry.body.health > 0.0 && daylight);
        let (wet, eye_can_see_sky) = if need_fire_env {
            let in_water = submersion_state(
                &view,
                entry.dimension,
                entry.body.position,
                profile.height,
                profile.eye_height,
            )?
            .in_water;
            if in_water {
                (true, false)
            } else {
                let eye_pos = BlockPos::new(
                    floor_to_i32(entry.body.position[0])?,
                    floor_to_i32(entry.body.position[1] + profile.eye_height)?,
                    floor_to_i32(entry.body.position[2])?,
                );
                let sky = can_see_sky(&view, entry.dimension, eye_pos);
                (raining && sky, sky)
            }
        } else {
            (false, false)
        };

        if entry.aux.fire_ticks > 0 {
            if wet {
                entry.aux.fire_ticks = 0;
            } else {
                if entry.aux.fire_ticks.is_multiple_of(FIRE_DAMAGE_INTERVAL)
                    && entry.body.health > 0.0
                    && let Some(gate) = combat::evaluate_hurt(
                        1.0,
                        u32::from(entry.body.hurt_cooldown),
                        entry.combat.last_hurt,
                    )
                {
                    let current = domain::survival::resolve_health(
                        entry.body.health,
                        entry.survival.health(),
                    );
                    let new_health = (current - gate.damage).clamp(0.0, profile.max_health);
                    entry.body.health = new_health;
                    entry.body.hurt_cooldown = gate.next_cooldown as u8;
                    entry.combat.last_hurt = gate.next_last_hurt;
                    entry.aux.no_action_ticks = 0;
                    entry.survival = SurvivalState::try_new(SurvivalStateParts {
                        health: domain::survival::health_to_wire(new_health),
                        oxygen: entry.survival.oxygen(),
                        hunger: entry.survival.hunger(),
                        saturation_zero: entry.survival.saturation_zero(),
                        armor_points: entry.survival.armor_points(),
                        attack_ticker: entry.survival.attack_ticker(),
                        freeze_ticks: entry.survival.freeze_ticks(),
                    })
                    .map_err(|_| ServerError::Internal {
                        invariant: "hostile staging",
                    })?;
                }
                entry.aux.fire_ticks -= 1;
            }
        }

        if profile.burns_in_daylight
            && entry.body.health > 0.0
            && daylight
            && !wet
            && eye_can_see_sky
        {
            let raw = (15 - darken).clamp(0, 15) as u8;
            let br = lightmap_brightness(raw);
            let roll_hash = splitmix64(
                splitmix64(
                    splitmix64((environment.seed as u64) ^ SUN_BURN_SALT) ^ environment.world_time,
                ) ^ entry.id(),
            );
            if br > 0.5 && roll_f32(roll_hash) * 30.0 < (br - 0.4) * 2.0 {
                entry.aux.fire_ticks = entry.aux.fire_ticks.max(SUN_IGNITE_TICKS);
            }
        }

        let updated = (
            entry.aux.fire_ticks,
            entry.aux.no_action_ticks,
            entry.body.health.to_bits(),
            entry.body.hurt_cooldown,
            entry.combat.last_hurt.to_bits(),
        );
        if updated != previous {
            entry.body.fire_ticks = entry.aux.fire_ticks;
            entry.body.no_action_ticks = entry.aux.no_action_ticks;
            entry.dirty = true;
        }
    }

    for entry in &mut entries {
        if entry.dead || entry.body.health <= 0.0 || !entry.profile().removed_when_far {
            continue;
        }
        let nearest_sq = nearest_player_dist_sq_3d(&players, entry.dimension, entry.body.position);
        match evaluate_hostile_despawn(
            peaceful,
            nearest_sq,
            entry.aux.no_action_ticks,
            environment.seed,
            environment.world_time,
            entry.id(),
        ) {
            DespawnDecision::Despawn => entry.remove(),
            DespawnDecision::Keep {
                next_no_action_ticks,
            } => {
                if next_no_action_ticks != entry.aux.no_action_ticks {
                    entry.aux.no_action_ticks = next_no_action_ticks;
                    entry.body.no_action_ticks = next_no_action_ticks;
                    entry.dirty = true;
                }
            }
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
