use super::{Bounds, CollisionCells, CollisionInputData, FinalResult, resolve_move_and_step};

struct TestGrid {
    origin: [i32; 3],
    dimensions: [u32; 3],
    cells: Vec<(bool, Option<Bounds>)>,
}

impl TestGrid {
    fn new(origin: [i32; 3], dimensions: [u32; 3]) -> Self {
        let count = dimensions.iter().map(|&d| d as usize).product();
        Self {
            origin,
            dimensions,
            cells: vec![(true, None); count],
        }
    }

    fn index(&self, position: [i32; 3]) -> usize {
        let x = (position[0] - self.origin[0]) as usize;
        let y = (position[1] - self.origin[1]) as usize;
        let z = (position[2] - self.origin[2]) as usize;
        (y * self.dimensions[0] as usize + x) * self.dimensions[2] as usize + z
    }

    fn set_full_cube(&mut self, position: [i32; 3], loaded: bool) {
        let idx = self.index(position);
        self.cells[idx] = if loaded {
            (
                true,
                Some(super::block_bounds(
                    position,
                    Bounds {
                        minimum: [0.0; 3],
                        maximum: [1.0; 3],
                    },
                )),
            )
        } else {
            (false, None)
        };
    }

    fn set_half_block(&mut self, position: [i32; 3]) {
        let idx = self.index(position);
        self.cells[idx] = (
            true,
            Some(super::block_bounds(
                position,
                Bounds {
                    minimum: [0.0; 3],
                    maximum: [1.0, 0.5, 1.0],
                },
            )),
        );
    }

    fn set_unknown(&mut self, position: [i32; 3]) {
        let idx = self.index(position);
        self.cells[idx] = (false, None);
    }

    fn resolve(
        &self,
        position: [f32; 3],
        displacement: [f32; 3],
        began_grounded: bool,
        step_height: f32,
    ) -> FinalResult {
        let input = CollisionInputData {
            cells: self,
            position,
            displacement,
            began_grounded,
            step_height,
        };
        resolve_move_and_step(&input)
    }
}

impl CollisionCells for TestGrid {
    fn loaded(&self, position: [i32; 3]) -> bool {
        self.cells[self.index(position)].0
    }

    fn count(&self, position: [i32; 3]) -> usize {
        usize::from(self.cells[self.index(position)].1.is_some())
    }

    fn bounds(&self, position: [i32; 3], _index: usize) -> Bounds {
        self.cells[self.index(position)].1.expect("cell box")
    }
}

struct RejectingScan {
    calls: std::cell::Cell<usize>,
}

impl CollisionCells for RejectingScan {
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
    fn bounds(&self, _position: [i32; 3], _index: usize) -> Bounds {
        panic!("rejected scan read bounds")
    }
}

#[test]
fn collision_rejected_scans_never_enter_cell_loops() {
    let cells = RejectingScan {
        calls: std::cell::Cell::new(0),
    };
    let input = CollisionInputData {
        cells: &cells,
        position: [0.5, 1.0, 0.5],
        displacement: [1.0, -1.0, 1.0],
        began_grounded: true,
        step_height: 0.6,
    };
    let _ = resolve_move_and_step(&input);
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
    let mut grid = TestGrid::new([0, 0, 0], [2, 4, 2]);
    grid.set_full_cube([0, 0, 0], true);
    grid.set_full_cube([1, 1, 0], true);
    grid.set_full_cube([0, 1, 1], true);

    let result = grid.resolve([0.5, 1.2, 0.5], [0.5, -0.5, 0.5], true, 0.6);

    assert_eq!(result.position[0].to_bits(), 0.7_f32.to_bits());
    assert_eq!(result.position[1].to_bits(), 1.0_f32.to_bits());
    assert_eq!(result.position[2].to_bits(), 0.7_f32.to_bits());
    assert_eq!(result.clipped, [true, true, true]);
    assert!(result.on_ground);
    assert!(!result.used_step);
    assert!(!result.hit_unknown);
}

#[test]
fn collision_treats_unknown_as_closed() {
    let mut grid = TestGrid::new([0, 0, 0], [2, 4, 1]);
    grid.set_unknown([1, 1, 0]);

    let result = grid.resolve([0.5, 1.0, 0.5], [0.5, 0.0, 0.0], true, 0.6);

    assert_eq!(result.position[0].to_bits(), 0.7_f32.to_bits());
    assert!(result.clipped[0]);
    assert!(result.hit_unknown);
}

#[test]
fn rejected_step_unknown_does_not_reach_selected_result() {
    let mut grid = TestGrid::new([0, 0, 0], [2, 4, 1]);
    grid.set_full_cube([0, 0, 0], true);
    grid.set_full_cube([1, 0, 0], true);
    grid.set_half_block([1, 1, 0]);
    grid.set_unknown([0, 3, 0]);

    let result = grid.resolve([0.5, 1.0, 0.5], [0.5, 0.0, 0.0], true, 0.6);

    assert!(!result.used_step);
    assert!(!result.hit_unknown);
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
