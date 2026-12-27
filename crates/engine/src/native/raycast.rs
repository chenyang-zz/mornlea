pub use crate::raycast::{clip_boxes, clip_world, ray_distance_squared, traverse_blocks};

/// Unit look vector for yaw and pitch in radians. Round each trigonometric result before multiplication.
pub fn look_direction(yaw: f32, pitch: f32) -> [f32; 3] {
    let cos_pitch = f64::from(pitch).cos() as f32;
    [
        -(f64::from(yaw).sin() as f32) * cos_pitch,
        f64::from(pitch).sin() as f32,
        -(f64::from(yaw).cos() as f32) * cos_pitch,
    ]
}

/// Rejects non-finite vectors and lengths below 1e-6.
pub fn normalized_direction(direction: [f32; 3]) -> Option<[f32; 3]> {
    if direction.iter().any(|component| !component.is_finite()) {
        return None;
    }
    let length = f64::from(direction[0])
        .hypot(f64::from(direction[1]))
        .hypot(f64::from(direction[2]));
    if length < 1e-6 {
        return None;
    }
    let inverse = (1.0 / length) as f32;
    Some(direction.map(|component| component * inverse))
}

/// Builds a finite double-precision segment from an origin, direction, and positive reach.
pub fn ray_segment(
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Option<([f64; 3], [f64; 3])> {
    if origin.iter().any(|v| !v.is_finite())
        || direction.iter().any(|v| !v.is_finite())
        || !reach.is_finite()
        || reach <= 0.0
    {
        return None;
    }
    let length = f64::from(direction[0])
        .hypot(f64::from(direction[1]))
        .hypot(f64::from(direction[2]));
    if !length.is_finite() || length <= 1e-6 {
        return None;
    }
    let inv = 1.0 / length;
    let reach64 = f64::from(reach);
    let start = origin.map(f64::from);
    let end = [
        start[0] + f64::from(direction[0]) * inv * reach64,
        start[1] + f64::from(direction[1]) * inv * reach64,
        start[2] + f64::from(direction[2]) * inv * reach64,
    ];
    if end.iter().any(|v| !v.is_finite()) {
        return None;
    }
    Some((start, end))
}
