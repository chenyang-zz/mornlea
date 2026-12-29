use crate::native::contracts::collision::{CollisionError, PLAYER_WIDTH};
use crate::native::contracts::physics::{MobMoveInput, MobMoveResult, MovementWorld, PhysicsState};
use crate::step::fluid::{apply_water_current, sample_fluid_immersion};
use crate::step::input::{drop_tiny_velocity, modify_input};
use crate::step::travel::{
    AirTravelInput, WATER_JUMP_IMPULSE, WaterTravelInput, check_thick_snow, travel_air,
    travel_water, validate_common,
};

pub fn step_mob_world<W: MovementWorld>(
    world: &mut W,
    input: &MobMoveInput,
) -> Result<MobMoveResult, CollisionError<W::Error>> {
    validate_common(
        input.state,
        input.move_x,
        input.move_z,
        input.yaw,
        &input.tuning,
    )?;
    if !input.eye_height.is_finite()
        || !input.height.is_finite()
        || input.height <= 0.0
        || input.eye_height < 0.0
    {
        return Err(CollisionError::InvalidInput);
    }
    let pos_f64 = input.state.position.map(f64::from);
    let mut vel = input.state.velocity.map(f64::from);
    let width = PLAYER_WIDTH;
    let height = f64::from(input.height);
    let immersion = sample_fluid_immersion(
        world,
        input.state.position,
        width,
        height,
        f64::from(input.eye_height),
        true,
    )?;
    apply_water_current(&mut vel, false, &immersion);
    let in_water = immersion.in_water;

    drop_tiny_velocity(&mut vel);
    let yaw_rad = f64::from(input.yaw);
    let yaw_sin = yaw_rad.sin();
    let yaw_cos = yaw_rad.cos();
    let dt = f64::from(input.tuning.fixed_delta_seconds);
    let gravity_tick = f64::from(input.tuning.gravity) * dt * dt;

    if input.jump {
        if in_water && !(input.state.on_ground && immersion.fluid_height <= 0.4) {
            vel[1] += WATER_JUMP_IMPULSE;
        } else if input.state.on_ground || (in_water && immersion.fluid_height <= 0.4) {
            let jump_power = f64::from(input.tuning.jump_speed * input.tuning.fixed_delta_seconds);
            if jump_power > 1.0e-5 {
                vel[1] = vel[1].max(jump_power);
            }
        }
    }

    let moved_input = modify_input(input.move_x, input.move_z, false, None);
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
                sprinting: false,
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
                sprinting: false,
                sprint_mult: input.tuning.sprint_speed_multiplier,
                gravity_tick,
                edge_backoff: false,
                fall_distance: 0.0,
                on_climbable: false,
                jump: false,
                sneak_key: false,
            },
        )?
    };

    let next_vel = [vel[0] as f32, vel[1] as f32, vel[2] as f32];
    if !next_pos.into_iter().all(f32::is_finite) || !next_vel.into_iter().all(f32::is_finite) {
        return Err(CollisionError::InvalidInput);
    }

    Ok(MobMoveResult {
        state: PhysicsState {
            position: next_pos,
            velocity: next_vel,
            on_ground,
        },
        body_in_fluid: in_water,
        eye_in_fluid: immersion.eye_in_water,
        clipped,
        used_step,
        hit_unknown,
    })
}
