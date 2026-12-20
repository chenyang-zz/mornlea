use std::ops::ControlFlow;

use crate::native::contracts::raycast::{
    RAY_EPSILON, RayBlockMode, RayBox, RayError, RayFace, RayFluidMode, RayHit, RayTraversalError,
    RayWorld, WorldRayHit,
};

#[inline]
pub fn ray_distance_squared(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

#[inline]
fn lerp_point(a: [f64; 3], b: [f64; 3], amount: f64) -> [f64; 3] {
    [
        a[0] + amount * (b[0] - a[0]),
        a[1] + amount * (b[1] - a[1]),
        a[2] + amount * (b[2] - a[2]),
    ]
}

#[inline]
fn floor_to_i32(value: f64) -> i32 {
    let floored = value.floor();
    if floored <= f64::from(i32::MIN) {
        i32::MIN
    } else if floored >= f64::from(i32::MAX) {
        i32::MAX
    } else {
        floored as i32
    }
}

/// Walks cells along a finite double-precision segment in Horizon traversal
/// order (`-1e-7` endpoint lerp, strict `Z > Y > X` tie priority, explicit
/// `max_visits` ceiling) with zero heap allocations.
pub fn traverse_blocks<T>(
    start: [f64; 3],
    end: [f64; 3],
    max_visits: usize,
    mut visit: impl FnMut([i32; 3]) -> ControlFlow<T>,
) -> Result<Option<T>, RayTraversalError> {
    if start.iter().chain(&end).any(|v| !v.is_finite()) {
        return Err(RayTraversalError::NonFinite);
    }
    if start
        .iter()
        .zip(end)
        .all(|(a, b)| a.to_bits() == b.to_bits())
    {
        return Ok(None);
    }
    let finish = lerp_point(end, start, -RAY_EPSILON);
    let origin = lerp_point(start, end, -RAY_EPSILON);
    let delta = [
        finish[0] - origin[0],
        finish[1] - origin[1],
        finish[2] - origin[2],
    ];
    if origin
        .iter()
        .chain(&finish)
        .chain(&delta)
        .any(|v| !v.is_finite())
    {
        return Err(RayTraversalError::NonFinite);
    }
    let mut position = origin.map(floor_to_i32);
    let sign = delta.map(|v| {
        if v == 0.0 {
            0i32
        } else if v > 0.0 {
            1
        } else {
            -1
        }
    });
    // Use f64::MAX rather than infinity so `0.0 * step` yields 0.0 instead of NaN.
    let step = std::array::from_fn::<_, 3, _>(|i| {
        if sign[i] == 0 {
            f64::MAX
        } else {
            f64::from(sign[i]) / delta[i]
        }
    });
    let mut boundary = std::array::from_fn::<_, 3, _>(|i| {
        let value = origin[i];
        let fraction = value - value.floor();
        step[i]
            * if sign[i] > 0 {
                1.0 - fraction
            } else {
                fraction
            }
    });
    let mut visited = 0usize;
    loop {
        if visited == max_visits {
            return Err(RayTraversalError::VisitLimit);
        }
        visited += 1;
        if let ControlFlow::Break(value) = visit(position) {
            return Ok(Some(value));
        }
        if !(boundary[0] <= 1.0 || boundary[1] <= 1.0 || boundary[2] <= 1.0) {
            return Ok(None);
        }
        let axis = if boundary[0] < boundary[1] {
            if boundary[0] < boundary[2] { 0 } else { 2 }
        } else if boundary[1] < boundary[2] {
            1
        } else {
            2
        };
        position[axis] = position[axis].wrapping_add(sign[axis]);
        boundary[axis] += step[axis];
    }
}

fn clip_box_direction(
    local_box: RayBox,
    local_start: [f64; 3],
    delta: [f64; 3],
    best: &mut f64,
) -> Option<RayFace> {
    let mut result = None;
    for i in 0..3 {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        let (plane, face) = if delta[i] > RAY_EPSILON {
            (
                local_box.min[i],
                [RayFace::NegX, RayFace::NegY, RayFace::NegZ][i],
            )
        } else if delta[i] < -RAY_EPSILON {
            (
                local_box.max[i],
                [RayFace::PosX, RayFace::PosY, RayFace::PosZ][i],
            )
        } else {
            continue;
        };
        let t = (plane - local_start[i]) / delta[i];
        let u = local_start[j] + t * delta[j];
        let v = local_start[k] + t * delta[k];
        if 0.0 < t
            && t < *best
            && local_box.min[j] - RAY_EPSILON < u
            && u < local_box.max[j] + RAY_EPSILON
            && local_box.min[k] - RAY_EPSILON < v
            && v < local_box.max[k] + RAY_EPSILON
        {
            *best = t;
            result = Some(face);
        }
    }
    result
}

/// Clips a segment against cell-local boxes using Horizon's nudged inside check
/// (`start + delta * 0.001`) and strict slab entry (`0.0 < t < best`).
pub fn clip_boxes(
    boxes: &[RayBox],
    start: [f64; 3],
    end: [f64; 3],
    cell: [i32; 3],
) -> Option<RayHit> {
    if boxes.is_empty() {
        return None;
    }
    let delta = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let len_sq = delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2];
    if len_sq < RAY_EPSILON {
        return None;
    }
    let nudged = [
        start[0] + delta[0] * 0.001,
        start[1] + delta[1] * 0.001,
        start[2] + delta[2] * 0.001,
    ];
    let local = [
        nudged[0] - f64::from(cell[0]),
        nudged[1] - f64::from(cell[1]),
        nudged[2] - f64::from(cell[2]),
    ];
    if boxes.iter().any(|b| b.contains(local)) {
        return Some(RayHit {
            cell,
            face: RayFace::approximate_nearest(delta).opposite(),
            location: nudged,
            inside: true,
        });
    }
    // Evaluate slab tests in cell-local space so `RAY_EPSILON` is not rounded
    // away near `i32::MIN` / `i32::MAX` world coordinates.
    let local_start = [
        start[0] - f64::from(cell[0]),
        start[1] - f64::from(cell[1]),
        start[2] - f64::from(cell[2]),
    ];
    let mut best = 1.0;
    let mut best_face = None;
    for b in boxes {
        if let Some(face) = clip_box_direction(*b, local_start, delta, &mut best) {
            best_face = Some(face);
        }
    }
    best_face.map(|face| RayHit {
        cell,
        face,
        location: [
            start[0] + delta[0] * best,
            start[1] + delta[1] * best,
            start[2] + delta[2] * best,
        ],
        inside: false,
    })
}

/// Walks a finite segment against `world`, returning the closest hit across
/// block and fluid shapes. Solid hits win exact distance ties.
pub fn clip_world<W: RayWorld>(
    world: &mut W,
    start: [f64; 3],
    end: [f64; 3],
    blocks: RayBlockMode,
    fluids: RayFluidMode,
    max_visits: usize,
) -> Result<Option<WorldRayHit<W::Block>>, RayError<W::Error>> {
    let outcome = traverse_blocks(start, end, max_visits, |cell| {
        let mut query = || -> Result<Option<WorldRayHit<W::Block>>, W::Error> {
            let block = world.block(cell)?;
            let block_shape = world.block_shape(block, cell, blocks)?;
            let solid = clip_boxes(block_shape.as_slice(), start, end, cell);
            let liquid = if fluids == RayFluidMode::None {
                None
            } else {
                let fluid_shape = world.fluid_shape(block, cell, fluids)?;
                clip_boxes(fluid_shape.as_slice(), start, end, cell)
            };
            let solid_dist =
                solid.map_or(f64::MAX, |hit| ray_distance_squared(start, hit.location));
            let liquid_dist =
                liquid.map_or(f64::MAX, |hit| ray_distance_squared(start, hit.location));
            let chosen = if solid_dist <= liquid_dist {
                solid
            } else {
                liquid
            };
            Ok(chosen.map(|hit| WorldRayHit { block, hit }))
        };
        match query() {
            Ok(Some(hit)) => ControlFlow::Break(Ok(hit)),
            Ok(None) => ControlFlow::Continue(()),
            Err(err) => ControlFlow::Break(Err(err)),
        }
    })
    .map_err(RayError::Traversal)?;
    match outcome {
        Some(Ok(hit)) => Ok(Some(hit)),
        Some(Err(err)) => Err(RayError::World(err)),
        None => Ok(None),
    }
}

#[cfg(test)]
#[path = "raycast_tests.rs"]
mod tests;
