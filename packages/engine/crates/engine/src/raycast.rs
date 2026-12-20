use std::ops::ControlFlow;

use crate::native::contracts::raycast::{RayFace, RayRecord, RayTraversalError};

pub(crate) const RAYCAST_INPUT_BYTES: usize = 40;
pub(crate) const RAYCAST_CURSOR_BYTES: usize = 64;
pub(crate) const RAYCAST_RECORD_BYTES: usize = 20;
pub(crate) const RAYCAST_RECORD_CAPACITY: usize = 64;
pub(crate) const RAYCAST_OUTPUT_BYTES: usize = RAYCAST_RECORD_BYTES * RAYCAST_RECORD_CAPACITY;

pub(crate) struct RaycastBatch {
    pub(crate) cursor: [u8; RAYCAST_CURSOR_BYTES],
    pub(crate) output: [u8; RAYCAST_OUTPUT_BYTES],
    pub(crate) count: usize,
    pub(crate) done: bool,
}

type Vector = [f32; 3];

pub(crate) struct RaycastInput {
    pub(crate) origin: Vector,
    pub(crate) direction: Vector,
    pub(crate) maximum: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RaycastCursor {
    pub(crate) state: u8,
    pub(crate) cell: [i32; 3],
    pub(crate) step: [i32; 3],
    pub(crate) delta: Vector,
    pub(crate) maximum: Vector,
}

impl RaycastInput {
    fn decode(bytes: &[u8]) -> Self {
        Self {
            origin: [read_f32(bytes, 8), read_f32(bytes, 12), read_f32(bytes, 16)],
            direction: [
                read_f32(bytes, 20),
                read_f32(bytes, 24),
                read_f32(bytes, 28),
            ],
            maximum: read_f32(bytes, 32),
        }
    }
}

impl RaycastCursor {
    fn decode(bytes: &[u8]) -> Self {
        Self {
            state: bytes[8],
            cell: [
                read_i32(bytes, 12),
                read_i32(bytes, 16),
                read_i32(bytes, 20),
            ],
            step: [
                read_i32(bytes, 24),
                read_i32(bytes, 28),
                read_i32(bytes, 32),
            ],
            delta: [
                read_f32(bytes, 36),
                read_f32(bytes, 40),
                read_f32(bytes, 44),
            ],
            maximum: [
                read_f32(bytes, 48),
                read_f32(bytes, 52),
                read_f32(bytes, 56),
            ],
        }
    }

    pub(crate) fn start(input: &RaycastInput) -> Self {
        #[cfg(test)]
        work::initialized();
        let mut cursor = Self {
            state: 1,
            cell: input.origin.map(floor_to_i32),
            step: [0; 3],
            delta: [0.0; 3],
            maximum: [0.0; 3],
        };
        for axis in 0..3 {
            let component = input.direction[axis];
            if component > 0.0 {
                cursor.step[axis] = 1;
                cursor.delta[axis] = 1.0 / component;
                let boundary = cursor.cell[axis].wrapping_add(1) as f32;
                cursor.maximum[axis] = (boundary - input.origin[axis]) / component;
            } else if component < 0.0 {
                cursor.step[axis] = -1;
                cursor.delta[axis] = -1.0 / component;
                let boundary = cursor.cell[axis] as f32;
                cursor.maximum[axis] = (boundary - input.origin[axis]) / component;
            } else {
                cursor.delta[axis] = f32::INFINITY;
                cursor.maximum[axis] = f32::INFINITY;
            }
        }
        cursor
    }

    fn encode(&self) -> [u8; RAYCAST_CURSOR_BYTES] {
        let mut bytes = [0_u8; RAYCAST_CURSOR_BYTES];
        bytes[0..4].copy_from_slice(b"MRC1");
        bytes[4..8].copy_from_slice(&1_u32.to_le_bytes());
        bytes[8] = self.state;
        for (axis, value) in self.cell.into_iter().enumerate() {
            bytes[12 + axis * 4..16 + axis * 4].copy_from_slice(&value.to_le_bytes());
        }
        for (axis, value) in self.step.into_iter().enumerate() {
            bytes[24 + axis * 4..28 + axis * 4].copy_from_slice(&value.to_le_bytes());
        }
        for (axis, value) in self.delta.into_iter().enumerate() {
            bytes[36 + axis * 4..40 + axis * 4].copy_from_slice(&value.to_bits().to_le_bytes());
        }
        for (axis, value) in self.maximum.into_iter().enumerate() {
            bytes[48 + axis * 4..52 + axis * 4].copy_from_slice(&value.to_bits().to_le_bytes());
        }
        bytes
    }
}

pub(crate) fn raycast_cursor_overflow_is_valid(
    input_bytes: &[u8],
    axis: usize,
    maximum: f32,
) -> bool {
    let input = RaycastInput::decode(input_bytes);
    let initial = RaycastCursor::start(&input);
    maximum == f32::NEG_INFINITY && initial.maximum[axis] == f32::NEG_INFINITY
        || maximum.is_nan()
            && initial.maximum[axis] == f32::NEG_INFINITY
            && initial.delta[axis] == f32::INFINITY
}

/// Walks the DDA cell by cell without a batch buffer, preserving exact f32
/// arithmetic, strict XYZ tie priority, and wrapping i32 cell updates.
#[inline]
pub(crate) fn walk_raycast<T>(
    cursor: &mut RaycastCursor,
    maximum: f32,
    emit_origin: bool,
    mut visit: impl FnMut(RayRecord) -> ControlFlow<T>,
) -> Option<T> {
    if cursor.state == 2 {
        return None;
    }
    if emit_origin
        && let ControlFlow::Break(value) = visit(RayRecord {
            cell: cursor.cell,
            face: RayFace::Origin,
            distance: 0.0,
        })
    {
        return Some(value);
    }
    loop {
        let mut axis = 0;
        if cursor.maximum[1] < cursor.maximum[axis] {
            axis = 1;
        }
        if cursor.maximum[2] < cursor.maximum[axis] {
            axis = 2;
        }
        let distance = cursor.maximum[axis];
        if distance > maximum {
            cursor.state = 2;
            return None;
        }
        #[cfg(test)]
        work::advanced();
        cursor.cell[axis] = cursor.cell[axis].wrapping_add(cursor.step[axis]);
        cursor.maximum[axis] += cursor.delta[axis];
        if let ControlFlow::Break(value) = visit(RayRecord {
            cell: cursor.cell,
            face: entry_ray_face(axis, cursor.step[axis]),
            distance,
        }) {
            return Some(value);
        }
    }
}

/// Walks the DDA with an explicit visit ceiling. A ray ending at exactly
/// `max_visits` cells completes as `Ok(None)`; a crossing to cell
/// `max_visits + 1` returns `Err(VisitLimit)` without invoking `visit`.
#[inline]
pub(crate) fn walk_raycast_limited<T>(
    cursor: &mut RaycastCursor,
    maximum: f32,
    max_visits: usize,
    mut visit: impl FnMut(RayRecord) -> ControlFlow<T>,
) -> Result<Option<T>, RayTraversalError> {
    let mut visited = 0usize;
    match walk_raycast(cursor, maximum, true, |record| {
        if visited == max_visits {
            return ControlFlow::Break(Err(RayTraversalError::VisitLimit));
        }
        visited += 1;
        match visit(record) {
            ControlFlow::Continue(()) => ControlFlow::Continue(()),
            ControlFlow::Break(value) => ControlFlow::Break(Ok(value)),
        }
    }) {
        Some(outcome) => outcome.map(Some),
        None => Ok(None),
    }
}

/// Advances one bounded DDA batch from retained state without checking past
/// the 64th emitted cell.
pub(crate) fn advance_raycast(
    cursor: &mut RaycastCursor,
    maximum: f32,
    emit_origin: bool,
    mut emit: impl FnMut(RayRecord),
) -> usize {
    let mut count = 0;
    walk_raycast(cursor, maximum, emit_origin, |record| {
        emit(record);
        count += 1;
        if count == RAYCAST_RECORD_CAPACITY {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    count
}

pub(crate) fn raycast_batch(input_bytes: &[u8], cursor_bytes: &[u8]) -> RaycastBatch {
    let input = RaycastInput::decode(input_bytes);
    let fresh = cursor_bytes[8] == 0;
    let mut cursor = if fresh {
        RaycastCursor::start(&input)
    } else {
        RaycastCursor::decode(cursor_bytes)
    };
    let mut output = [0_u8; RAYCAST_OUTPUT_BYTES];
    let mut slot = 0;
    let count = advance_raycast(&mut cursor, input.maximum, fresh, |record| {
        write_record(
            &mut output,
            slot,
            record.cell,
            record.face as u8,
            record.distance,
        );
        slot += 1;
    });
    RaycastBatch {
        cursor: cursor.encode(),
        output,
        count,
        done: cursor.state == 2,
    }
}

fn write_record(
    output: &mut [u8; RAYCAST_OUTPUT_BYTES],
    index: usize,
    block: [i32; 3],
    face: u8,
    distance: f32,
) {
    let offset = index * RAYCAST_RECORD_BYTES;
    for (axis, value) in block.into_iter().enumerate() {
        output[offset + axis * 4..offset + axis * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    output[offset + 12] = face;
    output[offset + 16..offset + 20].copy_from_slice(&distance.to_bits().to_le_bytes());
}

#[inline]
fn entry_ray_face(axis: usize, step: i32) -> RayFace {
    if step > 0 {
        [RayFace::NegX, RayFace::NegY, RayFace::NegZ][axis]
    } else {
        [RayFace::PosX, RayFace::PosY, RayFace::PosZ][axis]
    }
}

fn floor_to_i32(value: f32) -> i32 {
    let floored = value.floor();
    if !(-2_147_483_648.0..2_147_483_648.0).contains(&floored) {
        i32::MIN
    } else {
        floored as i32
    }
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
#[path = "raycast_tests.rs"]
mod tests;

#[cfg(test)]
pub(crate) mod work {
    use std::cell::Cell;
    thread_local! { static COUNTS: Cell<(usize, usize)> = const { Cell::new((0, 0)) }; }
    pub(crate) fn initialized() {
        COUNTS.with(|c| {
            let (starts, advances) = c.get();
            c.set((starts + 1, advances));
        });
    }
    pub(crate) fn advanced() {
        COUNTS.with(|c| {
            let (starts, advances) = c.get();
            c.set((starts, advances + 1));
        });
    }
    pub(crate) fn take() -> (usize, usize) {
        COUNTS.with(|c| c.replace((0, 0)))
    }
}
