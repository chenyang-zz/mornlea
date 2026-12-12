use super::{CELL_BYTES, HEADER_BYTES, resolve_collision};

const TEST_CELLS: usize = 64;

struct TestInput {
    bytes: [u8; HEADER_BYTES + TEST_CELLS * CELL_BYTES],
    length: usize,
    origin: [i32; 3],
    dimensions: [u32; 3],
}

impl TestInput {
    fn new(
        position: [f32; 3],
        displacement: [f32; 3],
        began_grounded: bool,
        step_height: f32,
        origin: [i32; 3],
        dimensions: [u32; 3],
    ) -> Self {
        let cells = dimensions
            .into_iter()
            .map(|value| value as usize)
            .product::<usize>();
        assert!(cells <= TEST_CELLS);
        let mut input = Self {
            bytes: [0; HEADER_BYTES + TEST_CELLS * CELL_BYTES],
            length: HEADER_BYTES + cells * CELL_BYTES,
            origin,
            dimensions,
        };
        input.bytes[0..4].copy_from_slice(b"MGC1");
        input.bytes[4..8].copy_from_slice(&1_u32.to_le_bytes());
        for (index, value) in position.into_iter().enumerate() {
            input.put_f32(8 + index * 4, value);
        }
        for (index, value) in displacement.into_iter().enumerate() {
            input.put_f32(20 + index * 4, value);
        }
        input.bytes[32] = u8::from(began_grounded);
        input.put_f32(36, step_height);
        for (index, value) in origin.into_iter().enumerate() {
            input.bytes[40 + index * 4..44 + index * 4].copy_from_slice(&value.to_le_bytes());
        }
        for (index, value) in dimensions.into_iter().enumerate() {
            input.bytes[52 + index * 4..56 + index * 4].copy_from_slice(&value.to_le_bytes());
        }
        for cell in input.bytes[HEADER_BYTES..input.length].chunks_exact_mut(CELL_BYTES) {
            cell[0] = 1;
        }
        input
    }

    fn set_full_cube(&mut self, position: [i32; 3], loaded: bool) {
        let offset = self.cell_offset(position);
        self.bytes[offset] = u8::from(loaded);
        self.bytes[offset + 1] = u8::from(loaded);
        if loaded {
            for (index, value) in [0.0_f32, 0.0, 0.0, 1.0, 1.0, 1.0].into_iter().enumerate() {
                self.put_f32(offset + 4 + index * 4, value);
            }
        }
    }

    fn set_half_block(&mut self, position: [i32; 3]) {
        let offset = self.cell_offset(position);
        self.bytes[offset] = 1;
        self.bytes[offset + 1] = 1;
        for (index, value) in [0.0_f32, 0.0, 0.0, 1.0, 0.5, 1.0].into_iter().enumerate() {
            self.put_f32(offset + 4 + index * 4, value);
        }
    }

    fn set_unknown(&mut self, position: [i32; 3]) {
        let offset = self.cell_offset(position);
        self.bytes[offset] = 0;
        self.bytes[offset + 1] = 0;
    }

    fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.length]
    }

    fn cell_offset(&self, position: [i32; 3]) -> usize {
        let x = (position[0] - self.origin[0]) as usize;
        let y = (position[1] - self.origin[1]) as usize;
        let z = (position[2] - self.origin[2]) as usize;
        HEADER_BYTES
            + ((y * self.dimensions[0] as usize + x) * self.dimensions[2] as usize + z) * CELL_BYTES
    }

    fn put_f32(&mut self, offset: usize, value: f32) {
        self.bytes[offset..offset + 4].copy_from_slice(&value.to_bits().to_le_bytes());
    }
}

struct RejectingScan {
    calls: std::cell::Cell<usize>,
}

impl super::CollisionCells for RejectingScan {
    fn scan_is_admitted(&self, _minimum: [f32; 3], _maximum: [f32; 3]) -> bool {
        self.calls.set(self.calls.get() + 1);
        false
    }
    fn loaded(&self, _position: [i32; 3]) -> bool {
        panic!("rejected scan read a cell")
    }
    fn count(&self, _position: [i32; 3]) -> usize {
        panic!("rejected scan read a box count")
    }
    fn bounds(&self, _position: [i32; 3], _index: usize) -> super::Bounds {
        panic!("rejected scan read bounds")
    }
}

#[test]
fn collision_rejected_scans_never_enter_cell_loops() {
    let cells = RejectingScan {
        calls: std::cell::Cell::new(0),
    };
    let input = super::CollisionInputData {
        cells: &cells,
        position: [0.5, 1.0, 0.5],
        displacement: [1.0, -1.0, 1.0],
        began_grounded: true,
        step_height: 0.6,
    };
    let _ = super::resolve_move_and_step(&input);
    assert!(
        cells.calls.get() > 0 && cells.calls.get() <= 10,
        "solver scan work remains fixed after rejection"
    );
    assert_eq!(
        super::bounds_are_collision_free(&input, input.position),
        (false, false)
    );
}

#[test]
fn collision_resolves_in_y_x_z_order() {
    let mut input = TestInput::new(
        [0.5, 1.2, 0.5],
        [0.5, -0.5, 0.5],
        true,
        0.6,
        [0, 0, 0],
        [2, 4, 2],
    );
    input.set_full_cube([0, 0, 0], true);
    input.set_full_cube([1, 1, 0], true);
    input.set_full_cube([0, 1, 1], true);

    let output = resolve_collision(input.as_slice());

    assert_eq!(
        u32::from_le_bytes(output[0..4].try_into().unwrap()),
        0.7_f32.to_bits()
    );
    assert_eq!(
        u32::from_le_bytes(output[4..8].try_into().unwrap()),
        1.0_f32.to_bits()
    );
    assert_eq!(
        u32::from_le_bytes(output[8..12].try_into().unwrap()),
        0.7_f32.to_bits()
    );
    assert_eq!(&output[12..16], &[7, 1, 0, 0]);
}

#[test]
fn collision_treats_unknown_as_closed() {
    let mut input = TestInput::new(
        [0.5, 1.0, 0.5],
        [0.5, 0.0, 0.0],
        true,
        0.6,
        [0, 0, 0],
        [2, 4, 1],
    );
    input.set_unknown([1, 1, 0]);

    let output = resolve_collision(input.as_slice());

    assert_eq!(
        u32::from_le_bytes(output[0..4].try_into().unwrap()),
        0.7_f32.to_bits()
    );
    assert_eq!(output[12] & 1, 1);
    assert_eq!(output[15], 1);
}

#[test]
fn rejected_step_unknown_does_not_reach_selected_result() {
    let mut input = TestInput::new(
        [0.5, 1.0, 0.5],
        [0.5, 0.0, 0.0],
        true,
        0.6,
        [0, 0, 0],
        [2, 4, 1],
    );
    input.set_full_cube([0, 0, 0], true);
    input.set_full_cube([1, 0, 0], true);
    input.set_half_block([1, 1, 0]);
    input.set_unknown([0, 3, 0]);

    let output = resolve_collision(input.as_slice());

    assert_eq!(output[14], 0);
    assert_eq!(output[15], 0);
}

#[test]
fn next_after_matches_ieee_neighbor_bits() {
    assert_eq!(
        super::next_after(1.0, f32::NEG_INFINITY).to_bits(),
        0x3f7f_ffff
    );
    assert_eq!(super::next_after(1.0, f32::INFINITY).to_bits(), 0x3f80_0001);
    assert_eq!(
        super::next_after(0.0, f32::NEG_INFINITY).to_bits(),
        0x8000_0001
    );
}
