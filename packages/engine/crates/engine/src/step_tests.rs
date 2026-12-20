use super::{IntegrationParams, integrate, vec3_len};

fn base_params() -> IntegrationParams {
    IntegrationParams {
        velocity: [0.0, -1.6, 0.0],
        on_ground: true,
        jump: false,
        move_x: 1,
        move_z: 0,
        yaw_sin: 0.0,
        yaw_cos: 1.0,
        fixed_delta_seconds: 0.05,
        walk_speed: 4.3,
        ground_acceleration: 40.0,
        ground_deceleration: 50.0,
        air_acceleration: 8.0,
        jump_speed: 8.4,
        gravity: 32.0,
        terminal_fall_speed: 78.4,
        body_in_fluid: false,
        sprinting: false,
        sneaking: false,
        fluid_gravity: 6.4,
        fluid_sink_speed: 3.0,
        fluid_ascend_speed: 4.0,
        fluid_horizontal_drag: 0.8,
        sprint_speed_multiplier: 1.3,
        sneak_speed_multiplier: 0.3,
    }
}

#[test]
fn vec3_len_matches_go_fma() {
    let delta = [f32::from_bits(0x3f048e4c), 0.0, f32::from_bits(0x4081842c)];
    assert_eq!(vec3_len(delta).to_bits(), 0x40829268);
}

#[test]
fn diagonal_input_accelerates_without_boost() {
    let mut params = base_params();
    params.move_z = 1;
    let (velocity, _) = integrate(&params);
    let horizontal = (velocity[0] * velocity[0] + velocity[2] * velocity[2]).sqrt();
    assert!((horizontal - 2.0).abs() < 1e-5);
}

#[test]
fn sneaking_slows_to_sneak_multiplier() {
    let mut params = base_params();
    params.move_x = 0;
    params.move_z = 1;
    params.sneaking = true;
    let (velocity, _) = integrate(&params);
    assert_eq!(velocity[2].to_bits(), (-(4.3f32 * 0.3f32)).to_bits());
}

#[test]
fn sneaking_takes_priority_over_sprinting() {
    let mut params = base_params();
    params.move_x = 0;
    params.move_z = 1;
    params.sprinting = true;
    params.sneaking = true;
    let (velocity, _) = integrate(&params);
    assert_eq!(velocity[2].to_bits(), (-(4.3f32 * 0.3f32)).to_bits());
}

#[test]
fn jump_uses_jump_speed() {
    let mut params = base_params();
    params.jump = true;
    let (velocity, _) = integrate(&params);
    assert_eq!(velocity[1].to_bits(), 8.4f32.to_bits());
}

#[test]
fn gravity_clamps_to_terminal() {
    let mut params = base_params();
    params.on_ground = false;
    params.velocity[1] = -78.0;
    let (velocity, _) = integrate(&params);
    assert_eq!(velocity[1].to_bits(), (-78.4f32).to_bits());
}

#[test]
fn zero_input_on_ground_decelerates() {
    let mut params = base_params();
    params.move_x = 0;
    params.velocity[0] = 10.0;
    let (velocity, _) = integrate(&params);
    assert_eq!(velocity[0].to_bits(), 7.5f32.to_bits());
}
