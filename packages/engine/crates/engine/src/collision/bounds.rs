use super::*;

pub(super) fn clip_axis<C: CollisionCells>(
    input: &CollisionInputData<'_, C>,
    feet_position: Vector,
    axis: usize,
    requested: f32,
) -> (f32, bool, bool) {
    if requested == 0.0 {
        return (0.0, false, false);
    }

    let player = player_bounds(feet_position);
    let mut minimum = player.minimum;
    let mut maximum = player.maximum;
    if requested < 0.0 {
        minimum[axis] += requested;
    } else {
        maximum[axis] += requested;
    }

    let minimum = minimum.map(|value| value - EPSILON);
    let maximum = maximum.map(|value| value + EPSILON);
    if !input.cells.scan_is_admitted(minimum, maximum) {
        // A rejected native scan must not read cells. Its wrapper discards this
        // blocked placeholder and returns the recorded typed admission error.
        return (0.0, true, false);
    }
    let (minimum_x, maximum_x) = block_range(minimum[0], maximum[0]);
    let (minimum_y, maximum_y) = block_range(minimum[1], maximum[1]);
    let (minimum_z, maximum_z) = block_range(minimum[2], maximum[2]);
    let mut moved = requested;
    let mut was_clipped = false;
    let mut hit_unknown = false;
    for y in i64::from(minimum_y)..=i64::from(maximum_y) {
        for x in i64::from(minimum_x)..=i64::from(maximum_x) {
            for z in i64::from(minimum_z)..=i64::from(maximum_z) {
                let pos = [x as i32, y as i32, z as i32];
                if !input.cells.loaded(pos) {
                    let (candidate, blocks) = clip_against(
                        feet_position,
                        player,
                        axis,
                        moved,
                        input.cells.unknown_bounds(pos),
                    );
                    if blocks {
                        hit_unknown = true;
                        moved = candidate;
                        was_clipped = true;
                    }
                    continue;
                }
                for index in 0..input.cells.count(pos) {
                    let (candidate, blocks) = clip_against(
                        feet_position,
                        player,
                        axis,
                        moved,
                        input.cells.bounds(pos, index),
                    );
                    if blocks {
                        moved = candidate;
                        was_clipped = true;
                    }
                }
            }
        }
    }
    (moved, was_clipped, hit_unknown)
}

pub(super) fn block_bounds(position: [i32; 3], local: Bounds) -> Bounds {
    let offset = [position[0] as f32, position[1] as f32, position[2] as f32];
    Bounds {
        minimum: [
            local.minimum[0] + offset[0],
            local.minimum[1] + offset[1],
            local.minimum[2] + offset[2],
        ],
        maximum: [
            local.maximum[0] + offset[0],
            local.maximum[1] + offset[1],
            local.maximum[2] + offset[2],
        ],
    }
}

pub(super) fn clip_against(
    position: Vector,
    player: Bounds,
    axis: usize,
    requested: f32,
    collider: Bounds,
) -> (f32, bool) {
    if !overlaps_other_axes(player, collider, axis)
        || !endpoint_touches_collider(position, collider, axis, requested)
    {
        return (requested, false);
    }

    if requested > 0.0 {
        let distance = collider.minimum[axis] - player.maximum[axis];
        if distance >= -EPSILON && distance <= requested + EPSILON {
            let candidate = distance.min(requested);
            return (
                safe_collision_distance(position, collider, axis, requested, candidate),
                true,
            );
        }
        return (requested, false);
    }

    let distance = collider.maximum[axis] - player.minimum[axis];
    if distance <= EPSILON && distance >= requested - EPSILON {
        let candidate = distance.max(requested);
        return (
            safe_collision_distance(position, collider, axis, requested, candidate),
            true,
        );
    }
    (requested, false)
}

pub(super) fn endpoint_touches_collider(
    mut position: Vector,
    collider: Bounds,
    axis: usize,
    requested: f32,
) -> bool {
    position[axis] += requested;
    let player = player_bounds(position);
    if requested > 0.0 {
        player.maximum[axis] >= collider.minimum[axis]
    } else {
        player.minimum[axis] <= collider.maximum[axis]
    }
}

pub(super) fn safe_collision_distance(
    position: Vector,
    collider: Bounds,
    axis: usize,
    requested: f32,
    mut distance: f32,
) -> f32 {
    loop {
        let mut final_position = position;
        final_position[axis] += distance;
        let final_bounds = player_bounds(final_position);
        if requested > 0.0 {
            if final_bounds.maximum[axis] <= collider.minimum[axis] {
                return distance;
            }
            distance = next_after(distance, f32::NEG_INFINITY);
            continue;
        }
        if final_bounds.minimum[axis] >= collider.maximum[axis] {
            return distance;
        }
        distance = next_after(distance, f32::INFINITY);
    }
}

pub(super) fn overlaps_other_axes(left: Bounds, right: Bounds, axis: usize) -> bool {
    for other in 0..3 {
        if other == axis {
            continue;
        }
        if left.minimum[other] >= right.maximum[other]
            || left.maximum[other] <= right.minimum[other]
        {
            return false;
        }
    }
    true
}

pub(super) fn bounds_are_collision_free<C: CollisionCells>(
    input: &CollisionInputData<'_, C>,
    position: Vector,
) -> (bool, bool) {
    let player = player_bounds(position);
    if !input.cells.scan_is_admitted(player.minimum, player.maximum) {
        return (false, false);
    }
    let (minimum_x, maximum_x) = block_range(player.minimum[0], player.maximum[0]);
    let (minimum_y, maximum_y) = block_range(player.minimum[1], player.maximum[1]);
    let (minimum_z, maximum_z) = block_range(player.minimum[2], player.maximum[2]);
    for y in i64::from(minimum_y)..=i64::from(maximum_y) {
        for x in i64::from(minimum_x)..=i64::from(maximum_x) {
            for z in i64::from(minimum_z)..=i64::from(maximum_z) {
                let pos = [x as i32, y as i32, z as i32];
                if !input.cells.loaded(pos) {
                    return (false, true);
                }
                for index in 0..input.cells.count(pos) {
                    if bounds_overlap(player, input.cells.bounds(pos, index)) {
                        return (false, false);
                    }
                }
            }
        }
    }
    (true, false)
}

pub(super) fn bounds_overlap(left: Bounds, right: Bounds) -> bool {
    left.minimum[0] < right.maximum[0]
        && left.maximum[0] > right.minimum[0]
        && left.minimum[1] < right.maximum[1]
        && left.maximum[1] > right.minimum[1]
        && left.minimum[2] < right.maximum[2]
        && left.maximum[2] > right.minimum[2]
}

pub(super) fn block_range(minimum: f32, maximum: f32) -> (i32, i32) {
    (minimum.floor() as i32, maximum.floor() as i32)
}

pub(super) fn horizontal_distance_squared(from: Vector, to: Vector) -> f32 {
    let delta_x = to[0] - from[0];
    let delta_z = to[2] - from[2];
    delta_x * delta_x + delta_z * delta_z
}
