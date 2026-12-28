use crate::collision::{box_collides_world, resolve_move_world_with_height};
use crate::native::contracts::collision::{CollisionBox, CollisionError};
use crate::native::contracts::physics::{
    MovementWorld, PhysicsState, PlayerMoveInput, PlayerMoveResult,
};
use crate::step::edge_backoff::{EDGE_BACKOFF_QUERY_BUDGET, EdgeBackoffInput, back_off_from_edge};
use crate::step::fluid::{
    apply_water_current, box_contains_fluid, checked_floor, feet_in_water, sample_fluid_immersion,
};
use crate::step::input::{drop_tiny_velocity, modify_input, move_relative};
use crate::step::sprint_pose::{
    SprintTickInput, tick_sprint, update_local_crouching, update_player_pose, update_swimming,
};

const TINY_VELOCITY: f64 = 0.003;
const GROUND_FRICTION: f32 = 0.6;
const FRICTION_SCALE: f32 = 0.21600002;
const AIR_DRAG: f32 = 0.91;
const VERTICAL_DRAG: f32 = 0.98;
const WATER_VERTICAL_DRAG: f32 = 0.8;
const WATER_ACCEL: f32 = 0.02;
const WATER_SPRINT_DRAG: f32 = 0.9;
pub(super) const WATER_JUMP_IMPULSE: f64 = 0.04_f32 as f64;
const WATER_EXIT_VY: f64 = 0.3_f32 as f64;
const SPRINT_JUMP_IMPULSE: f64 = 0.2;
const BASE_WALK_ATTRIBUTE: f32 = 0.1;
const REF_WALK_SPEED: f32 = 4.3;
const AIR_SPEED: f32 = 0.02;
const THICK_SNOW_SCALE: f32 = 0.7;
const NO_JUMP_DELAY_TICKS: u8 = 10;
const CLIMB_HORIZONTAL_MAX: f64 = 0.15;
const CLIMB_DESCEND_MAX: f64 = -0.15;
const CLIMB_ASCEND_SPEED: f64 = 0.2;

fn feet_climbable<W: MovementWorld>(
    world: &mut W,
    position: [f64; 3],
) -> Result<bool, CollisionError<W::Error>> {
    let (Some(x), Some(y), Some(z)) = (
        checked_floor(position[0]),
        checked_floor(position[1]),
        checked_floor(position[2]),
    ) else {
        return Err(CollisionError::InvalidInput);
    };
    if !(-64..320).contains(&y) {
        return Ok(false);
    }
    world.is_climbable([x, y, z]).map_err(CollisionError::World)
}

pub(super) fn check_thick_snow<W: MovementWorld>(
    world: &mut W,
    position: [f64; 3],
    on_ground: bool,
    move_x: i8,
    move_z: i8,
) -> Result<f32, CollisionError<W::Error>> {
    if !on_ground || (move_x == 0 && move_z == 0) {
        return Ok(1.0);
    }
    let (Some(x), Some(y), Some(z)) = (
        checked_floor(position[0]),
        checked_floor(position[1]),
        checked_floor(position[2]),
    ) else {
        return Err(CollisionError::InvalidInput);
    };
    if !(-64..320).contains(&y) {
        return Ok(1.0);
    }
    if world
        .is_thick_snow([x, y, z])
        .map_err(CollisionError::World)?
    {
        Ok(THICK_SNOW_SCALE)
    } else {
        Ok(1.0)
    }
}

pub(super) fn validate_common<E>(
    state: PhysicsState,
    move_x: i8,
    move_z: i8,
    yaw: f32,
    tuning: &crate::native::contracts::physics::PhysicsTuning,
) -> Result<(), CollisionError<E>> {
    if !(-1..=1).contains(&move_x)
        || !(-1..=1).contains(&move_z)
        || !yaw.is_finite()
        || !tuning.is_finite()
        || !state.position.into_iter().all(f32::is_finite)
        || !state.velocity.into_iter().all(f32::is_finite)
    {
        return Err(CollisionError::InvalidInput);
    }
    Ok(())
}

fn fluid_jump_out<W: MovementWorld>(
    world: &mut W,
    pos: [f32; 3],
    old_y: f64,
    width: f64,
    height: f64,
    vel: &mut [f64; 3],
) -> Result<(), CollisionError<W::Error>> {
    let half = width / 2.0;
    let [px, py, pz] = pos.map(f64::from);
    let dy = vel[1] + f64::from(0.6_f32) - py + old_y;
    let probe = CollisionBox::new(
        [px - half + vel[0], py + dy, pz - half + vel[2]],
        [px + half + vel[0], py + height + dy, pz + half + vel[2]],
    );
    if !box_collides_world(world, probe)? && !box_contains_fluid(world, probe)? {
        vel[1] = WATER_EXIT_VY;
    }
    Ok(())
}

pub(super) type TravelOutcome = ([f32; 3], bool, [bool; 3], bool, bool);

pub(super) struct WaterTravelInput {
    pub pos: [f32; 3],
    pub on_ground: bool,
    pub step_height: f32,
    pub width: f64,
    pub height: f64,
    pub input: [f32; 2],
    pub yaw_sin: f64,
    pub yaw_cos: f64,
    pub sprinting: bool,
    pub fluid_drag: f32,
    pub gravity_tick: f64,
}

pub(super) struct AirTravelInput {
    pub pos: [f32; 3],
    pub on_ground: bool,
    pub step_height: f32,
    pub width: f64,
    pub height: f64,
    pub input: [f32; 2],
    pub yaw_sin: f64,
    pub yaw_cos: f64,
    pub walk_speed: f32,
    pub snow_scale: f32,
    pub sprinting: bool,
    pub sprint_mult: f32,
    pub gravity_tick: f64,
    pub edge_backoff: bool,
    pub fall_distance: f64,
    pub on_climbable: bool,
    pub jump: bool,
    pub sneak_key: bool,
}

pub(super) fn travel_water<W: MovementWorld>(
    world: &mut W,
    vel: &mut [f64; 3],
    t: WaterTravelInput,
) -> Result<TravelOutcome, CollisionError<W::Error>> {
    let falling = vel[1] <= 0.0;
    let old_y = f64::from(t.pos[1]);
    let slowdown = if t.sprinting {
        WATER_SPRINT_DRAG
    } else {
        t.fluid_drag
    };
    move_relative(vel, t.input, WATER_ACCEL, t.yaw_sin, t.yaw_cos);
    let disp = [vel[0] as f32, vel[1] as f32, vel[2] as f32];
    let col =
        resolve_move_world_with_height(world, t.pos, disp, t.on_ground, t.step_height, t.height)?;
    for (v, clipped) in vel.iter_mut().zip(col.clipped) {
        if clipped {
            *v = 0.0;
        }
    }
    let horizontal_collision = col.clipped[0] || col.clipped[2];
    vel[0] *= f64::from(slowdown);
    vel[1] *= f64::from(WATER_VERTICAL_DRAG);
    vel[2] *= f64::from(slowdown);
    if t.gravity_tick != 0.0 && !t.sprinting {
        vel[1] = if falling
            && (vel[1] - 0.005).abs() >= TINY_VELOCITY
            && (vel[1] - t.gravity_tick / 16.0).abs() < TINY_VELOCITY
        {
            -TINY_VELOCITY
        } else {
            vel[1] - t.gravity_tick / 16.0
        };
    }
    if horizontal_collision {
        fluid_jump_out(world, col.position, old_y, t.width, t.height, vel)?;
    }
    Ok((
        col.position,
        col.on_ground,
        col.clipped,
        col.used_step,
        col.hit_unknown,
    ))
}

pub(super) fn travel_air<W: MovementWorld>(
    world: &mut W,
    vel: &mut [f64; 3],
    t: AirTravelInput,
) -> Result<TravelOutcome, CollisionError<W::Error>> {
    let friction = if t.on_ground { GROUND_FRICTION } else { 1.0 };
    let base_speed = BASE_WALK_ATTRIBUTE
        * (t.walk_speed / REF_WALK_SPEED)
        * t.snow_scale
        * if t.sprinting { t.sprint_mult } else { 1.0 };
    let speed = if t.on_ground {
        base_speed * (FRICTION_SCALE / (friction * friction * friction))
    } else if t.sprinting {
        AIR_SPEED * t.sprint_mult
    } else {
        AIR_SPEED
    };
    move_relative(vel, t.input, speed, t.yaw_sin, t.yaw_cos);
    if t.on_climbable {
        vel[0] = vel[0].clamp(-CLIMB_HORIZONTAL_MAX, CLIMB_HORIZONTAL_MAX);
        vel[2] = vel[2].clamp(-CLIMB_HORIZONTAL_MAX, CLIMB_HORIZONTAL_MAX);
        vel[1] = vel[1].max(CLIMB_DESCEND_MAX);
        if t.jump {
            vel[1] = CLIMB_ASCEND_SPEED;
        } else if t.sneak_key {
            vel[1] = vel[1].max(0.0);
        }
    }
    let disp = if t.edge_backoff {
        back_off_from_edge(
            world,
            EdgeBackoffInput {
                position: t.pos.map(f64::from),
                width: t.width,
                displacement: *vel,
                on_ground: t.on_ground,
                step_height: f64::from(t.step_height),
                fall_distance: t.fall_distance,
                query_budget: EDGE_BACKOFF_QUERY_BUDGET,
            },
        )?
    } else {
        *vel
    };
    let disp_f32 = [disp[0] as f32, disp[1] as f32, disp[2] as f32];
    let col = resolve_move_world_with_height(
        world,
        t.pos,
        disp_f32,
        t.on_ground,
        t.step_height,
        t.height,
    )?;
    for axis in 0..3 {
        if col.clipped[axis] {
            vel[axis] = 0.0;
        } else if axis != 1 && disp[axis] != vel[axis] {
            vel[axis] = disp[axis];
        }
    }
    let on_ground_after = if col.on_ground {
        true
    } else if t.on_ground && disp_f32[1] == 0.0 {
        let pos_d = col.position.map(f64::from);
        let half = t.width / 2.0;
        let probe = CollisionBox::new(
            [pos_d[0] - half, pos_d[1] - 1.0e-4, pos_d[2] - half],
            [pos_d[0] + half, pos_d[1], pos_d[2] + half],
        );
        box_collides_world(world, probe)?
    } else {
        false
    };
    if t.on_climbable {
        if col.clipped[0] || col.clipped[2] || t.jump {
            vel[1] = CLIMB_ASCEND_SPEED;
        } else if t.sneak_key {
            vel[1] = 0.0;
        } else {
            vel[1] = (vel[1] - t.gravity_tick).max(CLIMB_DESCEND_MAX);
        }
    } else {
        vel[1] -= t.gravity_tick;
    }
    let h_drag = f64::from(friction * AIR_DRAG);
    let v_drag = f64::from(VERTICAL_DRAG);
    vel[0] *= h_drag;
    vel[2] *= h_drag;
    if !t.on_climbable {
        vel[1] *= v_drag;
    }
    Ok((
        col.position,
        on_ground_after,
        col.clipped,
        col.used_step,
        col.hit_unknown,
    ))
}

pub fn step_player_world<W: MovementWorld>(
    world: &mut W,
    input: &PlayerMoveInput,
) -> Result<PlayerMoveResult, CollisionError<W::Error>> {
    validate_common(
        input.state,
        input.move_x,
        input.move_z,
        input.yaw,
        &input.tuning,
    )?;
    if !input.pitch.is_finite()
        || !input.standing_eye_height.is_finite()
        || input.standing_eye_height <= 0.0
        || !input.fall_distance.is_finite()
    {
        return Err(CollisionError::InvalidInput);
    }

    let mut loc = input.locomotion;
    let pos_f64 = input.state.position.map(f64::from);
    let mut vel = input.state.velocity.map(f64::from);
    let width = f64::from(loc.pose.width());
    let height = f64::from(loc.pose.height());
    let eye_h = f64::from(loc.pose.eye_height(input.standing_eye_height));

    let immersion =
        sample_fluid_immersion(world, input.state.position, width, height, eye_h, true)?;
    apply_water_current(&mut vel, true, &immersion);
    let in_water = immersion.in_water;
    let feet_wet = feet_in_water(world, pos_f64)?;
    let on_climbable = !in_water && feet_climbable(world, pos_f64)?;

    update_swimming(&mut loc, in_water, immersion.eye_in_water, feet_wet);
    update_local_crouching(world, pos_f64, input.sneak_key, &mut loc)?;
    let moving_slowly = loc.local_crouching
        || (loc.pose == crate::native::contracts::physics::MovePose::Swimming && !in_water);
    tick_sprint(
        &mut loc,
        SprintTickInput {
            move_z: input.move_z,
            sprint_key: input.sprint_key,
            sneak_key: input.sneak_key,
            slow_item: input.slow_item,
            hunger: input.hunger,
            on_ground: input.state.on_ground,
            in_water,
            eye_in_water: immersion.eye_in_water,
        },
    );
    loc.was_touching_water = in_water;

    if input.sneak_key && in_water {
        vel[1] -= WATER_JUMP_IMPULSE;
    }

    loc.no_jump_delay = loc.no_jump_delay.saturating_sub(1);
    drop_tiny_velocity(&mut vel);

    let yaw_rad = f64::from(input.yaw);
    let yaw_sin = yaw_rad.sin();
    let yaw_cos = yaw_rad.cos();
    let dt = f64::from(input.tuning.fixed_delta_seconds);
    let gravity_tick = f64::from(input.tuning.gravity) * dt * dt;

    if !input.jump {
        loc.no_jump_delay = 0;
    } else if on_climbable {
        // Climbing handles jump ascent directly without firing the normal jump impulse.
    } else if in_water && !(input.state.on_ground && immersion.fluid_height <= 0.4) {
        vel[1] += WATER_JUMP_IMPULSE;
    } else if (input.state.on_ground || (in_water && immersion.fluid_height <= 0.4))
        && loc.no_jump_delay == 0
    {
        let jump_power = f64::from(input.tuning.jump_speed * input.tuning.fixed_delta_seconds);
        if jump_power > 1.0e-5 {
            vel[1] = vel[1].max(jump_power);
            if loc.sprinting {
                vel[0] += -yaw_sin * SPRINT_JUMP_IMPULSE;
                vel[2] += -yaw_cos * SPRINT_JUMP_IMPULSE;
            }
        }
        loc.no_jump_delay = NO_JUMP_DELAY_TICKS;
    }

    if loc.swimming {
        let look_y = f64::from(input.pitch).sin();
        let near_surface_pos = [
            checked_floor(pos_f64[0]).ok_or(CollisionError::InvalidInput)?,
            checked_floor(pos_f64[1] + 0.9).ok_or(CollisionError::InvalidInput)?,
            checked_floor(pos_f64[2]).ok_or(CollisionError::InvalidInput)?,
        ];
        let surface_wet = world
            .fluid_cell(near_surface_pos)
            .map_err(CollisionError::World)?
            .is_some_and(|c| c.is_water);
        if look_y <= 0.0 || input.jump || surface_wet {
            let blend = if look_y < -0.2 { 0.085 } else { 0.06 };
            vel[1] += (look_y - vel[1]) * blend;
        }
    }

    let sneak_mult = moving_slowly.then_some(input.tuning.sneak_speed_multiplier);
    let moved_input = modify_input(input.move_x, input.move_z, input.slow_item, sneak_mult);
    let snow_scale = check_thick_snow(
        world,
        pos_f64,
        input.state.on_ground,
        input.move_x,
        input.move_z,
    )?;

    let (next_pos, on_ground, clipped, used_step, hit_unknown) = if in_water {
        travel_water(
            world,
            &mut vel,
            WaterTravelInput {
                pos: input.state.position,
                on_ground: input.state.on_ground,
                step_height: input.tuning.step_height,
                width,
                height,
                input: moved_input,
                yaw_sin,
                yaw_cos,
                sprinting: loc.sprinting,
                fluid_drag: input.tuning.fluid_horizontal_drag,
                gravity_tick,
            },
        )?
    } else {
        travel_air(
            world,
            &mut vel,
            AirTravelInput {
                pos: input.state.position,
                on_ground: input.state.on_ground,
                step_height: input.tuning.step_height,
                width,
                height,
                input: moved_input,
                yaw_sin,
                yaw_cos,
                walk_speed: input.tuning.walk_speed,
                snow_scale,
                sprinting: loc.sprinting,
                sprint_mult: input.tuning.sprint_speed_multiplier,
                gravity_tick,
                edge_backoff: input.sneak_key && !loc.swimming && !on_climbable,
                fall_distance: f64::from(input.fall_distance.max(0.0)),
                on_climbable,
                jump: input.jump,
                sneak_key: input.sneak_key,
            },
        )?
    };

    let on_climbable_after =
        on_climbable || (!in_water && feet_climbable(world, next_pos.map(f64::from))?);
    loc.horizontal_collision = clipped[0] || clipped[2];
    let next_vel = [vel[0] as f32, vel[1] as f32, vel[2] as f32];
    if !next_pos.into_iter().all(f32::is_finite) || !next_vel.into_iter().all(f32::is_finite) {
        return Err(CollisionError::InvalidInput);
    }

    update_player_pose(world, next_pos.map(f64::from), input.sneak_key, &mut loc)?;

    Ok(PlayerMoveResult {
        state: PhysicsState {
            position: next_pos,
            velocity: next_vel,
            on_ground,
        },
        locomotion: loc,
        body_in_fluid: in_water,
        eye_in_fluid: immersion.eye_in_water,
        on_climbable: on_climbable_after,
        clipped,
        used_step,
        hit_unknown,
    })
}
