mod scan;

use crate::native::contracts::collision::{
    COLLISION_EPSILON, CollisionBox, CollisionError, CollisionResult, CollisionWorld,
    PLAYER_HEIGHT, PLAYER_WIDTH,
};
use scan::{
    InlineColliders, TaggedBox, box_collides, collect_colliders, collect_step_heights,
    slab_hits_collider,
};

const STEP_DOWN_PAD: f64 = 1.0e-5_f32 as f64;

#[derive(Clone, Copy, Debug)]
struct SweepOutcome {
    resolved: [f64; 3],
    clipped: [bool; 3],
    hit_unknown: bool,
    horiz_dist_sq: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FinalResult {
    pub position: [f32; 3],
    pub clipped: [bool; 3],
    pub on_ground: bool,
    pub used_step: bool,
    pub hit_unknown: bool,
}

#[inline]
fn centered_box(position: [f64; 3], width: f64, height: f64) -> CollisionBox {
    let half_width = width / 2.0;
    CollisionBox::new(
        [
            position[0] - half_width,
            position[1],
            position[2] - half_width,
        ],
        [
            position[0] + half_width,
            position[1] + height,
            position[2] + half_width,
        ],
    )
}

#[inline]
fn axis_order(movement: [f64; 3]) -> [usize; 3] {
    if movement[0].abs() < movement[2].abs() {
        [1, 2, 0]
    } else {
        [1, 0, 2]
    }
}

#[inline]
fn collide_box(axis: usize, entity: CollisionBox, collider: CollisionBox, amount: f64) -> f64 {
    if amount.abs() < COLLISION_EPSILON {
        return 0.0;
    }
    let p = (axis + 1) % 3;
    let q = (axis + 2) % 3;
    if entity.minimum[p] + COLLISION_EPSILON >= collider.maximum[p]
        || entity.maximum[p] - COLLISION_EPSILON < collider.minimum[p]
    {
        return amount;
    }
    if entity.minimum[q] + COLLISION_EPSILON >= collider.maximum[q]
        || entity.maximum[q] - COLLISION_EPSILON < collider.minimum[q]
    {
        return amount;
    }
    if amount > 0.0 {
        let v_max = entity.maximum[axis] - COLLISION_EPSILON;
        if v_max < collider.minimum[axis] && v_max < collider.maximum[axis] {
            let distance = collider.minimum[axis] - entity.maximum[axis];
            if distance >= -COLLISION_EPSILON {
                return amount.min(distance);
            }
        }
    } else if amount < 0.0 && entity.minimum[axis] + COLLISION_EPSILON >= collider.maximum[axis] {
        let distance = collider.maximum[axis] - entity.minimum[axis];
        if distance <= COLLISION_EPSILON {
            return amount.max(distance);
        }
    }
    amount
}

fn resolve_axes(start: CollisionBox, movement: [f64; 3], colliders: &[TaggedBox]) -> SweepOutcome {
    if colliders.is_empty() {
        return SweepOutcome {
            resolved: movement,
            clipped: [false; 3],
            hit_unknown: false,
            horiz_dist_sq: movement[0] * movement[0] + movement[2] * movement[2],
        };
    }
    let mut resolved = [0.0; 3];
    let mut clipped = [false; 3];
    let mut hit_unknown = false;
    let mut moved_box = start;

    for axis in axis_order(movement) {
        let requested = movement[axis];
        if requested == 0.0 {
            continue;
        }
        if requested.abs() < COLLISION_EPSILON {
            continue;
        }
        let mut best_moved = requested;
        let mut axis_clipped = false;
        let mut axis_unknown = false;
        for collider in colliders {
            let raw = collide_box(axis, moved_box, collider.bounds, requested);
            if raw == requested {
                continue;
            }
            let effective = if raw.abs() < COLLISION_EPSILON {
                0.0
            } else {
                raw
            };
            if !axis_clipped {
                axis_clipped = true;
                best_moved = effective;
                axis_unknown = collider.unknown;
            } else {
                let closer = if requested > 0.0 {
                    effective < best_moved
                } else {
                    effective > best_moved
                };
                if closer {
                    best_moved = effective;
                    axis_unknown = collider.unknown;
                } else if effective == best_moved {
                    axis_unknown |= collider.unknown;
                }
            }
        }
        resolved[axis] = best_moved;
        clipped[axis] = axis_clipped;
        hit_unknown |= axis_unknown;
        if best_moved != 0.0 {
            moved_box.minimum[axis] += best_moved;
            moved_box.maximum[axis] += best_moved;
        }
    }

    SweepOutcome {
        resolved,
        clipped,
        hit_unknown,
        horiz_dist_sq: resolved[0] * resolved[0] + resolved[2] * resolved[2],
    }
}

#[inline]
fn round_up_f32(target: f64) -> f32 {
    let narrowed = target as f32;
    if !narrowed.is_finite() {
        return narrowed;
    }
    if f64::from(narrowed) < target {
        narrowed.next_up()
    } else {
        narrowed
    }
}

#[inline]
fn round_down_f32(target: f64) -> f32 {
    let narrowed = target as f32;
    if !narrowed.is_finite() {
        return narrowed;
    }
    if f64::from(narrowed) > target {
        narrowed.next_down()
    } else {
        narrowed
    }
}

struct NarrowInput {
    scanned: CollisionBox,
    origin: [f32; 3],
    resolved: [f64; 3],
    requested: [f64; 3],
    clipped: [bool; 3],
    on_ground: bool,
    used_step: bool,
    step_hit_ceiling: bool,
    width: f64,
    height: f64,
}

fn narrow_position<W: CollisionWorld>(
    world: &mut W,
    colliders: &[TaggedBox],
    input: NarrowInput,
) -> Result<[f32; 3], ()> {
    let NarrowInput {
        scanned,
        origin,
        resolved,
        requested,
        clipped,
        on_ground,
        used_step,
        step_hit_ceiling,
        width,
        height,
    } = input;
    let mut cur_pos = [0.0f64; 3];
    for axis in 0..3 {
        let target = f64::from(origin[axis]) + resolved[axis];
        if !target.is_finite() {
            return Err(());
        }
        cur_pos[axis] = target;
    }
    let mut out = [0.0f32; 3];
    for axis in axis_order(requested) {
        let target = cur_pos[axis];
        if resolved[axis] == 0.0 && !(axis == 1 && (on_ground || used_step)) {
            out[axis] = origin[axis];
            cur_pos[axis] = f64::from(origin[axis]);
            continue;
        }
        let safe = if axis == 1 && used_step {
            if step_hit_ceiling {
                round_down_f32(target)
            } else {
                round_up_f32(target)
            }
        } else if axis == 1 && on_ground {
            round_up_f32(target)
        } else if requested[axis] > 0.0 {
            round_down_f32(target)
        } else if requested[axis] < 0.0 {
            round_up_f32(target)
        } else {
            target as f32
        };
        if !safe.is_finite() {
            return Err(());
        }
        let chosen =
            if clipped[axis] || (axis == 1 && (on_ground || used_step)) || requested[axis] == 0.0 {
                safe
            } else {
                let nearest = target as f32;
                if !nearest.is_finite() {
                    return Err(());
                }
                let positive = requested[axis] > 0.0;
                let overshot = if positive {
                    f64::from(nearest) > target
                } else {
                    f64::from(nearest) < target
                };
                if !overshot {
                    nearest
                } else {
                    let cur_box = centered_box(cur_pos, width, height);
                    let mut next_pos = cur_pos;
                    next_pos[axis] = f64::from(nearest);
                    let next_box = centered_box(next_pos, width, height);
                    let p = (axis + 1) % 3;
                    let q = (axis + 2) % 3;
                    let mut min = [0.0f64; 3];
                    let mut max = [0.0f64; 3];
                    min[p] = cur_box.minimum[p] + COLLISION_EPSILON;
                    max[p] = cur_box.maximum[p] - COLLISION_EPSILON;
                    min[q] = cur_box.minimum[q] + COLLISION_EPSILON;
                    max[q] = cur_box.maximum[q] - COLLISION_EPSILON;
                    if positive {
                        min[axis] = cur_box.maximum[axis];
                        max[axis] = next_box.maximum[axis];
                    } else {
                        min[axis] = next_box.minimum[axis];
                        max[axis] = cur_box.minimum[axis];
                    }
                    let slab = CollisionBox::new(min, max);
                    if slab_hits_collider(world, slab, axis, positive, scanned, colliders) {
                        safe
                    } else {
                        nearest
                    }
                }
            };
        out[axis] = chosen;
        cur_pos[axis] = f64::from(chosen);
    }
    Ok(out)
}

pub(crate) fn box_collides_world<W: CollisionWorld>(
    world: &mut W,
    bounds: CollisionBox,
) -> Result<bool, CollisionError<W::Error>> {
    box_collides(world, bounds)
}

pub(crate) fn resolve_move_world<W: CollisionWorld>(
    world: &mut W,
    position: [f32; 3],
    displacement: [f32; 3],
    began_grounded: bool,
    step_height: f32,
) -> Result<FinalResult, CollisionError<W::Error>> {
    resolve_move_world_with_height(
        world,
        position,
        displacement,
        began_grounded,
        step_height,
        PLAYER_HEIGHT,
    )
}

pub(crate) fn resolve_move_world_with_height<W: CollisionWorld>(
    world: &mut W,
    position: [f32; 3],
    displacement: [f32; 3],
    began_grounded: bool,
    step_height: f32,
    height: f64,
) -> Result<FinalResult, CollisionError<W::Error>> {
    if !step_height.is_finite()
        || !height.is_finite()
        || height <= 0.0
        || !position.into_iter().chain(displacement).all(f32::is_finite)
    {
        return Err(CollisionError::InvalidInput);
    }
    if displacement == [0.0, 0.0, 0.0] {
        return Ok(FinalResult {
            position,
            clipped: [false; 3],
            on_ground: false,
            used_step: false,
            hit_unknown: false,
        });
    }

    let pos_f64 = position.map(f64::from);
    let movement = displacement.map(f64::from);
    let entity_box = centered_box(pos_f64, PLAYER_WIDTH, height);
    let mut colliders = InlineColliders::new();
    let mut scanned =
        collect_colliders(world, entity_box.expand_towards(movement), &mut colliders)?;
    let ordinary = resolve_axes(entity_box, movement, colliders.as_slice());
    let landed = ordinary.clipped[1] && movement[1] < 0.0;

    let mut final_resolved = ordinary.resolved;
    let mut final_clipped = ordinary.clipped;
    let mut final_unknown = ordinary.hit_unknown;
    let mut used_step = false;
    let mut step_hit_ceiling = false;

    if step_height > 0.0
        && (landed || began_grounded)
        && (ordinary.clipped[0] || ordinary.clipped[2])
    {
        let step_box = if landed {
            entity_box.translate([0.0, ordinary.resolved[1], 0.0])
        } else {
            entity_box
        };
        let mut query = step_box.expand_towards([movement[0], f64::from(step_height), movement[2]]);
        if !landed {
            query = query.expand_towards([0.0, -STEP_DOWN_PAD, 0.0]);
        }
        scanned = collect_colliders(world, query, &mut colliders)?;
        let heights = collect_step_heights(
            step_box,
            colliders.as_slice(),
            step_height,
            ordinary.resolved[1] as f32,
        );
        for &height in heights.as_slice() {
            let candidate = resolve_axes(
                step_box,
                [movement[0], f64::from(height), movement[2]],
                colliders.as_slice(),
            );
            if !candidate.hit_unknown && candidate.horiz_dist_sq > ordinary.horiz_dist_sq {
                let total_y = candidate.resolved[1] + (step_box.minimum[1] - entity_box.minimum[1]);
                final_resolved = [candidate.resolved[0], total_y, candidate.resolved[2]];
                final_clipped = [
                    candidate.clipped[0],
                    total_y != movement[1] || candidate.clipped[1],
                    candidate.clipped[2],
                ];
                final_unknown = false;
                used_step = true;
                step_hit_ceiling = candidate.clipped[1];
                break;
            }
        }
    }

    let on_ground = movement[1] < 0.0 && final_clipped[1];
    let final_position = narrow_position(
        world,
        colliders.as_slice(),
        NarrowInput {
            scanned,
            origin: position,
            resolved: final_resolved,
            requested: movement,
            clipped: final_clipped,
            on_ground,
            used_step,
            step_hit_ceiling,
            width: PLAYER_WIDTH,
            height,
        },
    )
    .map_err(|()| CollisionError::InvalidInput)?;

    Ok(FinalResult {
        position: final_position,
        clipped: final_clipped,
        on_ground,
        used_step,
        hit_unknown: final_unknown,
    })
}

pub(crate) fn resolve_box_move_world<W: CollisionWorld>(
    world: &mut W,
    position: [f32; 3],
    displacement: [f32; 3],
    width: f64,
    height: f64,
) -> Result<CollisionResult, CollisionError<W::Error>> {
    if !width.is_finite()
        || width <= 0.0
        || !height.is_finite()
        || height <= 0.0
        || !position.into_iter().chain(displacement).all(f32::is_finite)
    {
        return Err(CollisionError::InvalidInput);
    }
    if displacement == [0.0, 0.0, 0.0] {
        return Ok(CollisionResult {
            position,
            clipped: [false; 3],
            on_ground: false,
            used_step: false,
            hit_unknown: false,
        });
    }

    let pos_f64 = position.map(f64::from);
    let movement = displacement.map(f64::from);
    let entity_box = centered_box(pos_f64, width, height);
    let mut colliders = InlineColliders::new();
    let scanned = collect_colliders(world, entity_box.expand_towards(movement), &mut colliders)?;
    let ordinary = resolve_axes(entity_box, movement, colliders.as_slice());
    let on_ground = movement[1] < 0.0 && ordinary.clipped[1];
    let final_position = narrow_position(
        world,
        colliders.as_slice(),
        NarrowInput {
            scanned,
            origin: position,
            resolved: ordinary.resolved,
            requested: movement,
            clipped: ordinary.clipped,
            on_ground,
            used_step: false,
            step_hit_ceiling: false,
            width,
            height,
        },
    )
    .map_err(|()| CollisionError::InvalidInput)?;

    Ok(CollisionResult {
        position: final_position,
        clipped: ordinary.clipped,
        on_ground,
        used_step: false,
        hit_unknown: ordinary.hit_unknown,
    })
}

#[cfg(test)]
#[path = "collision_tests.rs"]
mod tests;
