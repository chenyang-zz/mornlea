mod bounds;
use bounds::*;
const HEADER_BYTES: usize = 64;
const CELL_BYTES: usize = 196;
pub(crate) const PLAYER_WIDTH: f32 = 0.6;
pub(crate) const PLAYER_HEIGHT: f32 = 1.8;
pub(crate) const EPSILON: f32 = 1e-5;
pub(crate) const GROUND_PROBE: f32 = 1e-4;

pub(crate) const COLLISION_STEP_HEIGHT_OFFSET: usize = 36;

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

struct CollisionInput<'a> {
    bytes: &'a [u8],
    position: Vector,
    displacement: Vector,
    began_grounded: bool,
    step_height: f32,
    origin: [i32; 3],
    dimensions: [u32; 3],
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
#[derive(Clone, Copy)]
struct Cell<'a> {
    bytes: &'a [u8],
    position: [i32; 3],
}

impl<'a> CollisionInput<'a> {
    fn decode(bytes: &'a [u8]) -> Self {
        let position = [read_f32(bytes, 8), read_f32(bytes, 12), read_f32(bytes, 16)];
        let displacement = [
            read_f32(bytes, 20),
            read_f32(bytes, 24),
            read_f32(bytes, 28),
        ];
        let began_grounded = bytes[32] == 1;
        let step_height = read_f32(bytes, COLLISION_STEP_HEIGHT_OFFSET);
        let origin = [
            read_i32(bytes, 40),
            read_i32(bytes, 44),
            read_i32(bytes, 48),
        ];
        let dimensions = [
            read_u32(bytes, 52),
            read_u32(bytes, 56),
            read_u32(bytes, 60),
        ];
        Self::from_parts(
            position,
            displacement,
            began_grounded,
            step_height,
            origin,
            dimensions,
            &bytes[HEADER_BYTES..],
        )
    }

    fn from_parts(
        position: Vector,
        displacement: Vector,
        began_grounded: bool,
        step_height: f32,
        origin: [i32; 3],
        dimensions: [u32; 3],
        cells: &'a [u8],
    ) -> Self {
        Self {
            bytes: cells,
            position,
            displacement,
            began_grounded,
            step_height,
            origin,
            dimensions,
        }
    }

    fn cell(&self, position: [i32; 3]) -> Cell<'a> {
        let x = i64::from(position[0]) - i64::from(self.origin[0]);
        let y = i64::from(position[1]) - i64::from(self.origin[1]);
        let z = i64::from(position[2]) - i64::from(self.origin[2]);
        debug_assert!(x >= 0 && x < i64::from(self.dimensions[0]));
        debug_assert!(y >= 0 && y < i64::from(self.dimensions[1]));
        debug_assert!(z >= 0 && z < i64::from(self.dimensions[2]));
        let index = ((y as usize * self.dimensions[0] as usize) + x as usize)
            * self.dimensions[2] as usize
            + z as usize;
        let offset = index * CELL_BYTES;
        Cell {
            bytes: &self.bytes[offset..offset + CELL_BYTES],
            position,
        }
    }
}

impl<'a> CollisionCells for CollisionInput<'a> {
    fn loaded(&self, position: [i32; 3]) -> bool {
        self.cell(position).loaded()
    }
    fn count(&self, position: [i32; 3]) -> usize {
        self.cell(position).count()
    }
    fn bounds(&self, position: [i32; 3], index: usize) -> Bounds {
        self.cell(position).bounds(index)
    }
    fn unknown_bounds(&self, position: [i32; 3]) -> Bounds {
        self.cell(position).unknown_bounds()
    }
}

impl Cell<'_> {
    fn loaded(&self) -> bool {
        self.bytes[0] == 1
    }

    fn count(&self) -> usize {
        self.bytes[1] as usize
    }

    fn bounds(&self, index: usize) -> Bounds {
        let offset = 4 + index * 24;
        let local = Bounds {
            minimum: [
                read_f32(self.bytes, offset),
                read_f32(self.bytes, offset + 4),
                read_f32(self.bytes, offset + 8),
            ],
            maximum: [
                read_f32(self.bytes, offset + 12),
                read_f32(self.bytes, offset + 16),
                read_f32(self.bytes, offset + 20),
            ],
        };
        block_bounds(self.position, local)
    }

    fn unknown_bounds(&self) -> Bounds {
        block_bounds(
            self.position,
            Bounds {
                minimum: [0.0; 3],
                maximum: [1.0; 3],
            },
        )
    }
}

pub(crate) fn resolve_collision(bytes: &[u8]) -> [u8; 16] {
    let input = CollisionInput::decode(bytes);
    resolve_collision_input(input)
}

// 供 Task 5 的 step.rs 零拷贝复用 cells。
pub(crate) fn resolve_collision_parts(
    position: Vector,
    displacement: Vector,
    began_grounded: bool,
    step_height: f32,
    origin: [i32; 3],
    dimensions: [u32; 3],
    cells: &[u8],
) -> [u8; 16] {
    let input = CollisionInput::from_parts(
        position,
        displacement,
        began_grounded,
        step_height,
        origin,
        dimensions,
        cells,
    );
    resolve_collision_input(input)
}

fn resolve_collision_input(input: CollisionInput<'_>) -> [u8; 16] {
    let data = CollisionInputData {
        cells: &input,
        position: input.position,
        displacement: input.displacement,
        began_grounded: input.began_grounded,
        step_height: input.step_height,
    };
    let result = resolve_move_and_step(&data);
    encode_result(
        MoveResult {
            position: result.position,
            clipped: result.clipped,
            on_ground: result.on_ground,
            hit_unknown: result.hit_unknown,
        },
        result.used_step,
    )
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

fn encode_result(result: MoveResult, used_step: bool) -> [u8; 16] {
    let mut output = [0_u8; 16];
    for (axis, value) in result.position.into_iter().enumerate() {
        output[axis * 4..axis * 4 + 4].copy_from_slice(&value.to_bits().to_le_bytes());
    }
    for (axis, clipped) in result.clipped.into_iter().enumerate() {
        if clipped {
            output[12] |= 1 << axis;
        }
    }
    output[13] = u8::from(result.on_ground);
    output[14] = u8::from(used_step);
    output[15] = u8::from(result.hit_unknown);
    output
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("validated range"),
    )
}

fn read_i32(bytes: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("validated range"),
    )
}

fn read_f32(bytes: &[u8], offset: usize) -> f32 {
    f32::from_bits(read_u32(bytes, offset))
}

#[cfg(test)]
#[path = "collision_tests.rs"]
mod tests;
