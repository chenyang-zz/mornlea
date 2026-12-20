//! Fixed-step player velocity integration and movement target helpers.

type Vector = [f32; 3];

// Match `stepVectorLength`: round fused sums to f32, sqrt in f64, narrow back.
fn vec3_len(v: Vector) -> f32 {
    let sum = v[2].mul_add(v[2], v[0].mul_add(v[0], v[1] * v[1]));
    ((sum as f64).sqrt()) as f32
}

fn vec3_normalize(v: Vector) -> Vector {
    let l = 1.0f32 / vec3_len(v);
    [v[0] * l, v[1] * l, v[2] * l]
}

fn vec3_scale(v: Vector, c: f32) -> Vector {
    [v[0] * c, v[1] * c, v[2] * c]
}

fn move_toward(current: Vector, target: Vector, maximum_delta: f32) -> Vector {
    let delta = [
        target[0] - current[0],
        target[1] - current[1],
        target[2] - current[2],
    ];
    let length = vec3_len(delta);
    if length <= maximum_delta {
        return target;
    }
    let scale = maximum_delta / length;
    [
        current[0] + delta[0] * scale,
        current[1] + delta[1] * scale,
        current[2] + delta[2] * scale,
    ]
}

pub fn movement_target(
    move_x: i8,
    move_z: i8,
    walk_speed: f32,
    yaw_sin: f32,
    yaw_cos: f32,
) -> Vector {
    let forward = [-yaw_sin, 0.0, -yaw_cos];
    let right = [yaw_cos, 0.0, -yaw_sin];
    let intent = [
        right[0] * move_x as f32 + forward[0] * move_z as f32,
        right[1] * move_x as f32 + forward[1] * move_z as f32,
        right[2] * move_x as f32 + forward[2] * move_z as f32,
    ];
    if vec3_len(intent) == 0.0 {
        return [0.0; 3];
    }
    vec3_scale(vec3_normalize(intent), walk_speed)
}

pub(crate) struct IntegrationParams {
    pub(crate) velocity: [f32; 3],
    pub(crate) on_ground: bool,
    pub(crate) jump: bool,
    pub(crate) move_x: i8,
    pub(crate) move_z: i8,
    pub(crate) yaw_sin: f32,
    pub(crate) yaw_cos: f32,
    pub(crate) fixed_delta_seconds: f32,
    pub(crate) walk_speed: f32,
    pub(crate) ground_acceleration: f32,
    pub(crate) ground_deceleration: f32,
    pub(crate) air_acceleration: f32,
    pub(crate) jump_speed: f32,
    pub(crate) gravity: f32,
    pub(crate) terminal_fall_speed: f32,
    pub(crate) body_in_fluid: bool,
    pub(crate) sprinting: bool,
    pub(crate) sneaking: bool,
    pub(crate) fluid_gravity: f32,
    pub(crate) fluid_sink_speed: f32,
    pub(crate) fluid_ascend_speed: f32,
    pub(crate) fluid_horizontal_drag: f32,
    pub(crate) sprint_speed_multiplier: f32,
    pub(crate) sneak_speed_multiplier: f32,
}

pub(crate) fn integrate(input: &IntegrationParams) -> (Vector, Vector) {
    let dt = input.fixed_delta_seconds;
    let mut velocity = input.velocity;
    let sneaking_effective = input.sneaking && input.on_ground && !input.body_in_fluid;
    let effective_walk_speed = if sneaking_effective {
        input.walk_speed * input.sneak_speed_multiplier
    } else if input.sprinting && input.move_z > 0 && input.on_ground && !input.body_in_fluid {
        input.walk_speed * input.sprint_speed_multiplier
    } else {
        input.walk_speed
    };
    let target = movement_target(
        input.move_x,
        input.move_z,
        effective_walk_speed,
        input.yaw_sin,
        input.yaw_cos,
    );
    let mut horizontal = [velocity[0], 0.0, velocity[2]];
    if input.on_ground {
        if vec3_len(target) == 0.0 {
            horizontal = move_toward(horizontal, [0.0; 3], input.ground_deceleration * dt);
        } else {
            horizontal = move_toward(horizontal, target, input.ground_acceleration * dt);
        }
    } else {
        horizontal = move_toward(horizontal, target, input.air_acceleration * dt);
        if vec3_len(horizontal) > input.walk_speed {
            horizontal = vec3_scale(vec3_normalize(horizontal), input.walk_speed);
        }
    }
    if input.body_in_fluid {
        horizontal = vec3_scale(horizontal, input.fluid_horizontal_drag);
    }
    velocity[0] = horizontal[0];
    velocity[2] = horizontal[2];
    if input.body_in_fluid && input.jump {
        velocity[1] = input.fluid_ascend_speed;
    } else if input.on_ground && input.jump {
        velocity[1] = input.jump_speed;
    } else {
        let (gravity, terminal) = if input.body_in_fluid {
            (input.fluid_gravity, input.fluid_sink_speed)
        } else {
            (input.gravity, input.terminal_fall_speed)
        };
        velocity[1] = (velocity[1] - gravity * dt).max(-terminal);
    }
    let displacement = [velocity[0] * dt, velocity[1] * dt, velocity[2] * dt];
    (velocity, displacement)
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;
