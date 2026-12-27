const TINY_VELOCITY: f64 = 0.003;
const SLOW_ITEM_SCALE: f32 = 0.2;
const INPUT_SCALE: f32 = 0.98;

pub fn movement_target(
    move_x: i8,
    move_z: i8,
    walk_speed: f32,
    yaw_sin: f32,
    yaw_cos: f32,
) -> [f32; 3] {
    let forward = [-yaw_sin, 0.0, -yaw_cos];
    let right = [yaw_cos, 0.0, -yaw_sin];
    let intent = [
        right[0] * move_x as f32 + forward[0] * move_z as f32,
        0.0,
        right[2] * move_x as f32 + forward[2] * move_z as f32,
    ];
    let len_sq = intent[0].mul_add(intent[0], intent[2] * intent[2]);
    let len = f64::from(len_sq).sqrt() as f32;
    if len == 0.0 {
        return [0.0; 3];
    }
    let scale = walk_speed / len;
    [intent[0] * scale, 0.0, intent[2] * scale]
}

fn vec2_len(v: [f32; 2]) -> f32 {
    f64::from(v[0] * v[0] + v[1] * v[1]).sqrt() as f32
}

pub(super) fn modify_input(
    move_x: i8,
    move_z: i8,
    slow_item: bool,
    sneak_multiplier: Option<f32>,
) -> [f32; 2] {
    let raw = [f32::from(move_x), f32::from(move_z)];
    let mag = vec2_len(raw);
    if mag < 1.0e-4 {
        return [0.0, 0.0];
    }
    let mut v = [(raw[0] / mag) * INPUT_SCALE, (raw[1] / mag) * INPUT_SCALE];
    if slow_item {
        v[0] *= SLOW_ITEM_SCALE;
        v[1] *= SLOW_ITEM_SCALE;
    }
    if let Some(m) = sneak_multiplier {
        v[0] *= m;
        v[1] *= m;
    }
    let out_mag = vec2_len(v);
    if out_mag <= 0.0 {
        return v;
    }
    let unit = [v[0] / out_mag, v[1] / out_mag];
    let x = unit[0].abs();
    let y = unit[1].abs();
    let ratio = if y > x { x / y } else { y / x };
    let distance = f64::from(1.0 + ratio * ratio).sqrt() as f32;
    let speed = out_mag * distance;
    let clamped = if speed.is_nan() || speed < 1.0 {
        speed
    } else {
        1.0
    };
    [unit[0] * clamped, unit[1] * clamped]
}

pub(super) fn move_relative(
    vel: &mut [f64; 3],
    input: [f32; 2],
    speed: f32,
    yaw_sin: f64,
    yaw_cos: f64,
) {
    let rx = f64::from(input[0]);
    let rz = f64::from(input[1]);
    let len_sq = rx * rx + rz * rz;
    if len_sq < 1.0e-7 {
        return;
    }
    let (nx, nz) = if len_sq > 1.0 {
        let inv = 1.0 / len_sq.sqrt();
        (rx * inv, rz * inv)
    } else {
        (rx, rz)
    };
    let s = f64::from(speed);
    let sx = nx * s;
    let sz = nz * s;
    let fwd_x = -yaw_sin;
    let fwd_z = -yaw_cos;
    let right_x = yaw_cos;
    let right_z = -yaw_sin;
    vel[0] += right_x * sx + fwd_x * sz;
    vel[2] += right_z * sx + fwd_z * sz;
}

pub(super) fn drop_tiny_velocity(vel: &mut [f64; 3]) {
    for c in vel.iter_mut() {
        if c.abs() < TINY_VELOCITY {
            *c = 0.0;
        }
    }
}
