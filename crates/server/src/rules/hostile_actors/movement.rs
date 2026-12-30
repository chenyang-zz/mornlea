use super::*;

const FLOAT_SALT: u64 = 0x464C_4F41_5421_2121;
const STRAFE_SALT: u64 = 0x5354_5241_4645_2121;
const STRAFE_SPEED_FACTOR: f32 = 0.5;

pub(super) fn advance_movement(
    ctx: &TickContext<'_>,
    environment: &EnvironmentState,
    players: &[PlayerFact],
    entry: &mut HostileEntry,
    path_scratch: &mut Option<PathScratch>,
) -> Result<(), ServerError> {
    let now = environment.world_time;
    let view = ctx.read();
    let tunables = environment.tunables;
    let kind = entry.hostile_kind();
    let profile = kind.profile();

    let position = entry.body.position;
    let velocity = entry.body.velocity;
    let on_ground = entry.body.on_ground;
    if !position
        .iter()
        .chain(velocity.iter())
        .all(|v| v.is_finite())
    {
        entry.remove();
        return Ok(());
    }

    let float_roll = {
        let h = splitmix64(
            splitmix64(splitmix64((environment.seed as u64) ^ FLOAT_SALT) ^ now) ^ entry.id(),
        );
        roll_f32(h) < 0.8
    };
    let float_jump = float_roll
        && submersion_state(
            &view,
            entry.dimension,
            position,
            profile.height,
            profile.eye_height,
        )?
        .in_water;

    if entry.body.has_target && owned_target_in(players, entry, profile.follow_range).is_none() {
        clear_combat_target(entry, now);
    }

    if now >= entry.body.next_repath_ticks {
        match nearest_target_in(players, entry.dimension, position, profile.follow_range) {
            Some(fact) => {
                let changed = !entry.body.has_target || entry.body.player_id.to_bytes() != fact.id;
                let generation = next_path_generation(entry, changed)?;
                if changed {
                    entry.path = None;
                    entry.aux.wander = None;
                    entry.aux.strafe_time = -1;
                }
                entry.body.has_target = true;
                entry.body.player_id = PlayerId::from_bytes(fact.id);
                if combat_holds_or_strafes(kind, profile, entry, &fact) {
                    entry.path = None;
                    entry.body.next_repath_ticks = now.saturating_add(1);
                    entry.dirty = true;
                } else {
                    let raw_goal = block_pos_of(fact.position)?;
                    refresh_path_to(ctx, entry, raw_goal, generation, now, path_scratch)?;
                }
            }
            None if entry.body.has_target => {
                clear_combat_target(entry, now.saturating_add(1));
            }
            None => {}
        }
    }

    let target = owned_target_in(players, entry, profile.follow_range);
    let mut move_input = MovementInput {
        move_x: 0,
        move_z: 0,
        jump: false,
        yaw: entry.body.yaw,
    };
    let mut walk_speed = profile.scaled_walk_speed(tunables.physics().walk_speed, 1.0);
    let mut turn_yaw = false;

    if let Some(fact) = target {
        if entry.aux.wander.is_some() {
            entry.aux.wander = None;
            entry.dirty = true;
        }
        match kind {
            HostileKind::Nightwalker => {
                if within_melee_range(
                    position,
                    profile.width,
                    profile.height,
                    fact.position,
                    PLAYER_WIDTH,
                    PLAYER_HEIGHT,
                ) {
                    if let Some(yaw) = yaw_toward(position, fact.position) {
                        move_input.yaw = yaw;
                        turn_yaw = true;
                    }
                } else if let Some(input) = follow_path(&view, entry, now, true)? {
                    move_input = input;
                }
            }
            HostileKind::BoneThrower => {
                let dist_sq = distance_sq_3d(position, fact.position);
                if dist_sq <= BOW_RADIUS_SQ && entry.aux.see_time >= 20 {
                    if entry.path.is_some() {
                        entry.path = None;
                    }
                    entry.aux.strafe_time = entry.aux.strafe_time.saturating_add(1);
                    if entry.aux.strafe_time >= 20 {
                        let h1 = splitmix64(
                            splitmix64(splitmix64((environment.seed as u64) ^ STRAFE_SALT) ^ now)
                                ^ entry.id(),
                        );
                        let h2 = splitmix64(h1);
                        if roll_f32(h1) < 0.3 {
                            entry.aux.strafe_clockwise = !entry.aux.strafe_clockwise;
                        }
                        if roll_f32(h2) < 0.3 {
                            entry.aux.strafe_back = !entry.aux.strafe_back;
                        }
                        entry.aux.strafe_time = 0;
                    }
                    if dist_sq > BOW_RADIUS_SQ * 0.75 {
                        entry.aux.strafe_back = false;
                    } else if dist_sq < BOW_RADIUS_SQ * 0.25 {
                        entry.aux.strafe_back = true;
                    }
                    if let Some(yaw) = yaw_toward(position, fact.position) {
                        move_input.yaw = yaw;
                        turn_yaw = true;
                    }
                    move_input.move_z = if entry.aux.strafe_back { -1 } else { 1 };
                    move_input.move_x = if entry.aux.strafe_clockwise { 1 } else { -1 };
                    walk_speed *= STRAFE_SPEED_FACTOR;
                    entry.dirty = true;
                } else {
                    if entry.aux.strafe_time != -1 {
                        entry.aux.strafe_time = -1;
                        entry.dirty = true;
                    }
                    if let Some(input) = follow_path(&view, entry, now, true)? {
                        move_input = input;
                    } else if let Some(yaw) = yaw_toward(position, fact.position) {
                        move_input.yaw = yaw;
                        turn_yaw = true;
                    }
                }
            }
            HostileKind::Creeper => {
                if creeper_swelling_or_close(entry, fact.position) {
                    if entry.path.is_some() {
                        entry.path = None;
                        entry.dirty = true;
                    }
                    if let Some(yaw) = yaw_toward(position, fact.position) {
                        move_input.yaw = yaw;
                        turn_yaw = true;
                    }
                } else if let Some(input) = follow_path(&view, entry, now, true)? {
                    move_input = input;
                }
            }
        }
    } else {
        if entry.aux.strafe_time != -1 {
            entry.aux.strafe_time = -1;
            entry.dirty = true;
        }
        let feet = block_pos_of(position)?;
        let phase =
            effective_day_phase_at(now, environment.day_phase_offset, environment.season_offset);
        let fleeing_sun =
            kind == HostileKind::BoneThrower && is_daylight(phase) && entry.aux.fire_ticks > 0;

        if fleeing_sun {
            if !can_see_sky(&view, entry.dimension, feet) {
                if entry.aux.wander.is_some() || entry.path.is_some() {
                    entry.aux.wander = None;
                    entry.path = None;
                    entry.dirty = true;
                }
            } else if !matches!(entry.aux.wander, Some(HostileWanderGoal::FleeSun(_)))
                && let Some(dest) = pick_flee_sun_target(
                    &view,
                    entry.dimension,
                    feet,
                    environment.seed,
                    now,
                    entry.id(),
                )
            {
                let generation = next_path_generation(entry, true)?;
                if refresh_path_to(ctx, entry, dest, generation, now, path_scratch)? {
                    entry.aux.wander = Some(HostileWanderGoal::FleeSun(dest));
                    entry.dirty = true;
                }
            }
        } else {
            if matches!(entry.aux.wander, Some(HostileWanderGoal::FleeSun(_))) {
                entry.aux.wander = None;
                entry.path = None;
                entry.dirty = true;
            }
            if entry.aux.wander.is_none()
                && let Some(dest) = pick_stroll_target(
                    &view,
                    entry.dimension,
                    feet,
                    entry.aux.no_action_ticks,
                    environment.seed,
                    now,
                    entry.id(),
                )
            {
                let generation = next_path_generation(entry, true)?;
                if refresh_path_to(ctx, entry, dest, generation, now, path_scratch)? {
                    entry.aux.wander = Some(HostileWanderGoal::Stroll(dest));
                    entry.dirty = true;
                }
            }
        }

        if let Some(goal) = entry.aux.wander {
            let dest = goal.target();
            if feet == dest {
                entry.aux.wander = None;
                entry.path = None;
                entry.dirty = true;
            } else if let Some(input) = follow_path(&view, entry, now, false)? {
                move_input = input;
            } else {
                entry.aux.wander = None;
                entry.dirty = true;
            }
        }

        if move_input.move_x == 0
            && move_input.move_z == 0
            && let Some(yaw) = idle_look_yaw(players, entry, environment.seed, now)
        {
            move_input.yaw = yaw;
            turn_yaw = true;
        }
    }

    move_input.jump |= float_jump;
    let mut tuning: PhysicsTuning = tunables.physics();
    tuning.walk_speed = walk_speed;
    let stepped = step_mob(
        &view,
        entry.dimension,
        MobMoveInput {
            state: PhysicsState {
                position,
                velocity,
                on_ground,
            },
            move_x: move_input.move_x,
            move_z: move_input.move_z,
            jump: move_input.jump,
            yaw: move_input.yaw,
            tuning,
            eye_height: profile.eye_height,
            height: profile.height,
        },
    )?;

    if !stepped
        .state
        .position
        .iter()
        .chain(stepped.state.velocity.iter())
        .all(|v| v.is_finite())
        || stepped.state.position[1] < WORLD_MIN_Y as f32
    {
        entry.remove();
        return Ok(());
    }
    entry.body.position = stepped.state.position;
    entry.body.velocity = stepped.state.velocity;
    entry.body.on_ground = stepped.state.on_ground;
    if move_input.move_z != 0 || move_input.move_x != 0 || turn_yaw {
        entry.body.yaw = move_input.yaw;
    }
    entry.dirty = true;
    Ok(())
}

fn creeper_swelling_or_close(entry: &HostileEntry, target_position: [f32; 3]) -> bool {
    entry.aux.swell > 0
        || entry.aux.swell_dir > 0
        || entry.aux.ignited
        || distance_sq_3d(entry.body.position, target_position) < 9.0
}

fn combat_holds_or_strafes(
    kind: HostileKind,
    profile: &MobProfile,
    entry: &HostileEntry,
    fact: &PlayerFact,
) -> bool {
    match kind {
        HostileKind::Nightwalker => within_melee_range(
            entry.body.position,
            profile.width,
            profile.height,
            fact.position,
            PLAYER_WIDTH,
            PLAYER_HEIGHT,
        ),
        HostileKind::BoneThrower => {
            distance_sq_3d(entry.body.position, fact.position) <= BOW_RADIUS_SQ
                && entry.aux.see_time >= 20
        }
        HostileKind::Creeper => creeper_swelling_or_close(entry, fact.position),
    }
}

fn clear_combat_target(entry: &mut HostileEntry, next_repath: u64) {
    entry.body.has_target = false;
    entry.body.player_id = PlayerId::from_bytes([0u8; 16]);
    entry.path = None;
    entry.aux.strafe_time = -1;
    entry.body.next_repath_ticks = next_repath;
    entry.dirty = true;
}

pub(super) fn yaw_toward(from: [f32; 3], to: [f32; 3]) -> Option<f32> {
    let dx = f64::from(to[0]) - f64::from(from[0]);
    let dz = f64::from(to[2]) - f64::from(from[2]);
    let length = (dx * dx + dz * dz).sqrt();
    if length == 0.0 || !length.is_finite() {
        return None;
    }
    Some(normalize_yaw(f32::atan2(
        (-dx / length) as f32,
        (-dz / length) as f32,
    )))
}

pub(super) fn block_pos_of(position: [f32; 3]) -> Result<BlockPos, ServerError> {
    Ok(BlockPos::new(
        floor_to_i32(position[0])?,
        floor_to_i32(position[1])?,
        floor_to_i32(position[2])?,
    ))
}

pub(super) fn floor_to_i32(value: f32) -> Result<i32, ServerError> {
    checked_floor(value)
}
