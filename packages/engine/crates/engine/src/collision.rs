mod bounds;
use bounds::*;
pub(crate) const PLAYER_WIDTH: f32 = 0.6;
pub(crate) const PLAYER_HEIGHT: f32 = 1.8;
pub(crate) const EPSILON: f32 = 1e-5;
pub(crate) const GROUND_PROBE: f32 = 1e-4;

type Vector = [f32; 3];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Bounds {
    pub minimum: Vector,
    pub maximum: Vector,
}

#[derive(Clone, Copy, Debug, Default)]
struct MoveResult {
    position: Vector,
    clipped: [bool; 3],
    on_ground: bool,
    hit_unknown: bool,
}

pub(crate) trait CollisionCells {
    /// Native views admit each actual read prism before traversal. Legacy byte
    /// callers keep their established admission and panic-to-status boundary.
    fn scan_is_admitted(&self, _minimum: [f32; 3], _maximum: [f32; 3]) -> bool {
        true
    }

    fn loaded(&self, position: [i32; 3]) -> bool;
    fn count(&self, position: [i32; 3]) -> usize;
    fn bounds(&self, position: [i32; 3], index: usize) -> Bounds;
    fn unknown_bounds(&self, position: [i32; 3]) -> Bounds {
        block_bounds(
            position,
            Bounds {
                minimum: [0.0; 3],
                maximum: [1.0; 3],
            },
        )
    }
}

pub(crate) struct CollisionInputData<'a, C: CollisionCells> {
    pub(crate) cells: &'a C,
    pub(crate) position: Vector,
    pub(crate) displacement: Vector,
    pub(crate) began_grounded: bool,
    pub(crate) step_height: f32,
}

pub(crate) struct FinalResult {
    pub position: Vector,
    pub clipped: [bool; 3],
    pub on_ground: bool,
    pub used_step: bool,
    pub hit_unknown: bool,
}
pub(crate) fn resolve_move_and_step<C: CollisionCells>(
    input: &CollisionInputData<'_, C>,
) -> FinalResult {
    let mut ordinary = resolve_move(input);
    let mut used_step = false;
    if (ordinary.clipped[0] || ordinary.clipped[2])
        && (input.began_grounded || ordinary.on_ground)
        && (input.displacement[0] != 0.0 || input.displacement[2] != 0.0)
    {
        let (stepped, accepted) = resolve_step_move(input);
        if accepted
            && horizontal_distance_squared(input.position, stepped.position)
                > horizontal_distance_squared(input.position, ordinary.position)
        {
            ordinary = stepped;
            used_step = true;
        }
    }
    FinalResult {
        position: ordinary.position,
        clipped: ordinary.clipped,
        on_ground: ordinary.on_ground,
        used_step,
        hit_unknown: ordinary.hit_unknown,
    }
}

fn resolve_move<C: CollisionCells>(input: &CollisionInputData<'_, C>) -> MoveResult {
    let mut result = MoveResult {
        position: input.position,
        ..MoveResult::default()
    };
    for axis in [1, 0, 2] {
        let (moved, clipped, hit_unknown) =
            clip_axis(input, result.position, axis, input.displacement[axis]);
        result.position[axis] += moved;
        result.clipped[axis] = clipped;
        result.hit_unknown |= hit_unknown;
        if axis == 1 && clipped && input.displacement[axis] < 0.0 {
            result.on_ground = true;
        }
    }

    let (_, supported, hit_unknown) = clip_axis(input, result.position, 1, -GROUND_PROBE);
    result.on_ground = supported;
    result.hit_unknown |= hit_unknown;
    result
}

fn resolve_step_move<C: CollisionCells>(input: &CollisionInputData<'_, C>) -> (MoveResult, bool) {
    let mut result = MoveResult {
        position: input.position,
        ..MoveResult::default()
    };
    let (rise, rise_clipped, rise_unknown) =
        clip_axis(input, result.position, 1, input.step_height);
    result.position[1] += rise;
    result.clipped[1] = rise_clipped;
    result.hit_unknown = rise_unknown;
    if result.hit_unknown {
        return (result, false);
    }

    for axis in [0, 2] {
        let (moved, clipped, hit_unknown) =
            clip_axis(input, result.position, axis, input.displacement[axis]);
        result.position[axis] += moved;
        result.clipped[axis] = clipped;
        result.hit_unknown |= hit_unknown;
    }
    if result.hit_unknown {
        return (result, false);
    }

    let down = -(rise + 0_f32.max(-input.displacement[1]));
    let (moved, clipped, hit_unknown) = clip_axis(input, result.position, 1, down);
    result.position[1] += moved;
    result.clipped[1] |= clipped;
    result.hit_unknown |= hit_unknown;
    if result.hit_unknown {
        return (result, false);
    }

    let (_, on_ground, hit_unknown) = clip_axis(input, result.position, 1, -GROUND_PROBE);
    result.on_ground = on_ground;
    result.hit_unknown |= hit_unknown;
    if result.hit_unknown || !result.on_ground {
        return (result, false);
    }
    let (clear, hit_unknown) = bounds_are_collision_free(input, result.position);
    if !clear || hit_unknown {
        result.hit_unknown |= hit_unknown;
        return (result, false);
    }
    (result, true)
}

fn player_bounds(position: Vector) -> Bounds {
    let half_width = PLAYER_WIDTH / 2.0;
    Bounds {
        minimum: [
            position[0] - half_width,
            position[1],
            position[2] - half_width,
        ],
        maximum: [
            position[0] + half_width,
            position[1] + PLAYER_HEIGHT,
            position[2] + half_width,
        ],
    }
}

fn next_after(value: f32, toward: f32) -> f32 {
    if value == toward {
        return toward;
    }
    if value == 0.0 {
        return if toward > 0.0 {
            f32::from_bits(1)
        } else {
            f32::from_bits(0x8000_0001)
        };
    }
    let bits = value.to_bits();
    if (toward > value) == (value > 0.0) {
        f32::from_bits(bits + 1)
    } else {
        f32::from_bits(bits - 1)
    }
}

#[cfg(test)]
#[path = "collision_tests.rs"]
mod tests;
