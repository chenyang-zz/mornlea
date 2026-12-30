use std::cell::Cell;
use std::collections::HashMap;

use super::{FinalResult, resolve_box_move_world, resolve_move_world};
use crate::native::contracts::collision::{
    CellBoxes, CollisionBox, CollisionError, CollisionWorld,
};

struct MapWorld {
    cells: HashMap<[i32; 3], Option<CollisionBox>>,
    unloaded: Vec<[i32; 3]>,
    empty_sections: Vec<([i32; 2], i32)>,
    cell_reads: Cell<usize>,
}

impl MapWorld {
    fn new() -> Self {
        Self {
            cells: HashMap::new(),
            unloaded: Vec::new(),
            empty_sections: Vec::new(),
            cell_reads: Cell::new(0),
        }
    }

    fn set_solid(&mut self, pos: [i32; 3]) {
        self.cells.insert(pos, Some(CollisionBox::UNIT));
    }

    fn set_box(&mut self, pos: [i32; 3], bounds: CollisionBox) {
        self.cells.insert(pos, Some(bounds));
    }

    fn set_unloaded(&mut self, pos: [i32; 3]) {
        self.unloaded.push(pos);
    }

    fn resolve(
        &mut self,
        position: [f32; 3],
        displacement: [f32; 3],
        began_grounded: bool,
        step_height: f32,
    ) -> Result<FinalResult, CollisionError<()>> {
        resolve_move_world(self, position, displacement, began_grounded, step_height)
    }
}

impl CollisionWorld for MapWorld {
    type Error = ();

    fn cell(&mut self, pos: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error> {
        self.cell_reads.set(self.cell_reads.get() + 1);
        if self.unloaded.contains(&pos) {
            return Ok(CellBoxes::Unloaded);
        }
        match self.cells.get(&pos).copied().flatten() {
            Some(b) => Ok(CellBoxes::One(b)),
            None => Ok(CellBoxes::Empty),
        }
    }

    fn section_is_empty(&mut self, chunk: [i32; 2], section_y: i32) -> bool {
        self.empty_sections.contains(&(chunk, section_y))
    }
}

#[test]
fn axis_order_prefers_larger_horizontal_displacement() {
    let mut world = MapWorld::new();
    world.set_solid([0, 0, 0]);
    world.set_solid([1, 1, 1]);

    let x_first = world
        .resolve([0.5, 1.0, 0.5], [0.5, -0.08, 0.4], true, 0.0)
        .unwrap();
    assert_eq!(x_first.position[0], 1.0);
    assert!(x_first.position[2] <= 0.7);
    assert_eq!(x_first.clipped, [false, true, true]);
    assert!(x_first.on_ground);

    let z_first = world
        .resolve([0.5, 1.0, 0.5], [0.4, -0.08, 0.5], true, 0.0)
        .unwrap();
    assert_eq!(z_first.position[2], 1.0);
    assert!(z_first.position[0] <= 0.7);
    assert_eq!(z_first.clipped, [true, true, false]);
    assert!(z_first.on_ground);
}

#[test]
fn pure_horizon_grounding_handles_zero_dy_and_cliff_edge() {
    let mut world = MapWorld::new();
    world.set_solid([0, 0, 0]);

    let flat_zero = world
        .resolve([0.5, 1.0, 0.5], [0.1, 0.0, 0.0], true, 0.6)
        .unwrap();
    assert!(!flat_zero.on_ground);
    assert!(!flat_zero.clipped[1]);

    let cliff = world
        .resolve([0.9, 1.0, 0.5], [0.5, -0.08, 0.0], true, 0.6)
        .unwrap();
    assert_eq!(cliff.position[1], 1.0);
    assert!(cliff.clipped[1]);
    assert!(cliff.on_ground);

    let falling = world
        .resolve(cliff.position, [0.0, -0.08, 0.0], cliff.on_ground, 0.6)
        .unwrap();
    assert!(!falling.on_ground);
    assert!(falling.position[1] < 1.0);
}

#[test]
fn step_up_uses_landed_height_and_respects_low_ceiling() {
    let mut world = MapWorld::new();
    for x in 0..=2 {
        world.set_solid([x, 0, 0]);
    }
    world.set_box(
        [1, 1, 0],
        CollisionBox::new([0.0, 0.0, 0.0], [1.0, 0.5, 1.0]),
    );

    let stepped = world
        .resolve([0.5, 1.05, 0.5], [0.5, -0.2, 0.0], false, 0.6)
        .unwrap();
    assert!(stepped.used_step);
    assert_eq!(stepped.position[1], 1.5);
    assert_eq!(stepped.position[0], 1.0);
    assert!(stepped.on_ground);

    world.set_solid([1, 3, 0]);
    let blocked = world
        .resolve([0.5, 1.05, 0.5], [0.5, -0.2, 0.0], false, 0.6)
        .unwrap();
    assert!(!blocked.used_step);
    assert_eq!(blocked.position[1], 1.0);
    assert!(blocked.clipped[0]);
}

#[test]
fn rejected_step_unknown_does_not_leak_into_result() {
    let mut world = MapWorld::new();
    world.set_solid([0, 0, 0]);
    world.set_solid([1, 0, 0]);
    world.set_box(
        [1, 1, 0],
        CollisionBox::new([0.0, 0.0, 0.0], [1.0, 0.5, 1.0]),
    );
    world.set_unloaded([0, 3, 0]);

    let result = world
        .resolve([0.5, 1.0, 0.5], [0.5, 0.0, 0.0], true, 0.6)
        .unwrap();
    assert!(!result.used_step);
    assert!(!result.hit_unknown);
}

#[test]
fn unknown_flag_is_order_independent_against_closer_solid_and_ties() {
    let mut world = MapWorld::new();
    world.set_solid([1, 1, 0]);
    world.set_unloaded([2, 1, 0]);
    let solid_closer = world
        .resolve([0.5, 1.0, 0.5], [2.0, 0.0, 0.0], false, 0.0)
        .unwrap();
    assert!(solid_closer.clipped[0]);
    assert!(!solid_closer.hit_unknown);

    let mut tied = MapWorld::new();
    tied.set_solid([1, 1, 0]);
    tied.set_unloaded([1, 2, 0]);
    let res = tied
        .resolve([0.5, 1.0, 0.5], [1.0, 0.0, 0.0], false, 0.0)
        .unwrap();
    assert!(res.clipped[0]);
    assert!(res.hit_unknown);
}

#[test]
fn large_coordinate_multi_tick_wall_push_never_penetrates() {
    for wall_x in [17i32, 10_000i32] {
        let mut world = MapWorld::new();
        for y in 0..=3 {
            world.set_solid([wall_x, y, 0]);
        }
        let mut pos = [wall_x as f32 - 0.5, 1.0, 0.5];
        for tick in 0..1000 {
            let res = world.resolve(pos, [0.25, 0.0, 0.0], false, 0.0).unwrap();
            let max_x = f64::from(res.position[0]) + 0.3;
            assert!(
                max_x <= f64::from(wall_x),
                "wall_x={wall_x} tick={tick}: max_x={max_x} penetrated wall"
            );
            pos = res.position;
        }
    }
}

#[test]
fn section_is_empty_skips_reads_without_changing_result() {
    let mut plain = MapWorld::new();
    plain.set_solid([0, 0, 0]);
    let expected = plain
        .resolve([0.5, 17.0, 0.5], [2.0, -0.5, 0.0], false, 0.6)
        .unwrap();

    let mut skipped = MapWorld::new();
    skipped.set_solid([0, 0, 0]);
    skipped.empty_sections.push(([0, 0], 1));
    let actual = skipped
        .resolve([0.5, 17.0, 0.5], [2.0, -0.5, 0.0], false, 0.6)
        .unwrap();

    assert_eq!(actual, expected);
    assert!(
        skipped.cell_reads.get() < plain.cell_reads.get(),
        "empty section skip should reduce cell reads ({} vs {})",
        skipped.cell_reads.get(),
        plain.cell_reads.get()
    );
}

#[test]
fn unclipped_quantization_never_rounds_into_colliders() {
    let cases = [
        (
            vec![[18, 1, 0], [18, 2, 0]],
            [17.699_999_f32, 1.0, 0.5],
            [0.000_001_f32, 0.0, 0.0],
            [0.25_f32, 0.0, 0.0],
            0usize,
            0.3_f64,
            18.0_f64,
        ),
        (
            vec![[-19, 1, 0], [-19, 2, 0]],
            [-17.699_999_f32, 1.0, 0.5],
            [-0.000_001_f32, 0.0, 0.0],
            [-0.25_f32, 0.0, 0.0],
            0usize,
            -0.3_f64,
            -18.0_f64,
        ),
        (
            vec![[0, 20, 0]],
            [0.5_f32, 18.199_999_f32, 0.5],
            [0.0_f32, 0.000_001_f32, 0.0],
            [0.0_f32, 0.25_f32, 0.0],
            1usize,
            1.8_f64,
            20.0_f64,
        ),
    ];
    for (solids, start, nudge, push, axis, extent, wall) in cases {
        let mut world = MapWorld::new();
        for pos in solids {
            world.set_solid(pos);
        }
        let first = world.resolve(start, nudge, false, 0.0).unwrap();
        assert!(!first.clipped[axis]);
        let edge_first = f64::from(first.position[axis]) + extent;
        if extent > 0.0 {
            assert!(edge_first <= wall, "first edge {edge_first} > {wall}");
        } else {
            assert!(edge_first >= wall, "first edge {edge_first} < {wall}");
        }
        let second = world.resolve(first.position, push, false, 0.0).unwrap();
        assert!(second.clipped[axis]);
        let edge_second = f64::from(second.position[axis]) + extent;
        if extent > 0.0 {
            assert!(edge_second <= wall, "second edge {edge_second} > {wall}");
        } else {
            assert!(edge_second >= wall, "second edge {edge_second} < {wall}");
        }
    }

    let mut corner = MapWorld::new();
    corner.set_solid([18, 1, 18]);
    corner.set_solid([18, 2, 18]);
    let first = corner
        .resolve(
            [17.699_999_f32, 1.0, 17.699_999_f32],
            [0.000_001_f32, 0.0, 0.000_001_f32],
            false,
            0.0,
        )
        .unwrap();
    assert!(!first.clipped[0] && !first.clipped[2]);
    assert!(
        f64::from(first.position[0]) + 0.3 <= 18.0 || f64::from(first.position[2]) + 0.3 <= 18.0
    );
    let second = corner
        .resolve(first.position, [0.25_f32, 0.0, 0.25_f32], false, 0.0)
        .unwrap();
    assert!(second.clipped[0] || second.clipped[2]);
    assert!(
        f64::from(second.position[0]) + 0.3 <= 18.0 || f64::from(second.position[2]) + 0.3 <= 18.0
    );
}

#[test]
fn tall_collider_in_cell_below_blocks_entity_up_to_one_and_a_half_blocks() {
    let mut world = MapWorld::new();
    world.set_box(
        [1, 0, 0],
        CollisionBox::new([0.0, 0.0, 0.0], [1.0, 1.5, 1.0]),
    );

    let blocked = world
        .resolve([0.5, 1.25, 0.5], [0.6, 0.0, 0.0], false, 0.0)
        .unwrap();
    assert!(blocked.clipped[0]);
    assert!(blocked.position[0] <= 0.7 + 1e-5);

    let cleared = world
        .resolve([0.5, 1.5, 0.5], [0.6, 0.0, 0.0], false, 0.0)
        .unwrap();
    assert!(!cleared.clipped[0]);
    assert!((cleared.position[0] - 1.1).abs() < 1e-5);

    let landed = world
        .resolve([1.5, 1.8, 0.5], [0.0, -0.5, 0.0], false, 0.0)
        .unwrap();
    assert!(landed.on_ground);
    assert!((landed.position[1] - 1.5).abs() < 1e-5);
}

#[test]
fn resolve_box_move_world_handles_falling_cube_surfaces_and_validation() {
    let size = f64::from(0.98_f32);

    let mut full = MapWorld::new();
    full.set_solid([0, 0, 0]);
    let on_full =
        resolve_box_move_world(&mut full, [0.5, 1.4, 0.5], [0.0, -0.6, 0.0], size, size).unwrap();
    assert_eq!(on_full.position, [0.5, 1.0, 0.5]);
    assert_eq!(on_full.clipped, [false, true, false]);
    assert!(on_full.on_ground);
    assert!(!on_full.used_step);
    assert!(!on_full.hit_unknown);

    let mut slab = MapWorld::new();
    slab.set_box(
        [0, 0, 0],
        CollisionBox::new([0.0, 0.0, 0.0], [1.0, 0.5, 1.0]),
    );
    let on_slab =
        resolve_box_move_world(&mut slab, [0.5, 0.9, 0.5], [0.0, -0.6, 0.0], size, size).unwrap();
    assert_eq!(on_slab.position, [0.5, 0.5, 0.5]);
    assert_eq!(on_slab.clipped, [false, true, false]);
    assert!(on_slab.on_ground);

    let mut carpet = MapWorld::new();
    carpet.set_box(
        [0, 0, 0],
        CollisionBox::new([0.0, 0.0, 0.0], [1.0, 1.0 / 16.0, 1.0]),
    );
    let on_carpet =
        resolve_box_move_world(&mut carpet, [0.5, 0.5, 0.5], [0.0, -0.6, 0.0], size, size).unwrap();
    assert_eq!(on_carpet.position, [0.5, 1.0 / 16.0, 0.5]);
    assert_eq!(on_carpet.clipped, [false, true, false]);
    assert!(on_carpet.on_ground);

    let mut torch_cell = MapWorld::new();
    torch_cell.cells.insert([0, 0, 0], None);
    let through_torch = resolve_box_move_world(
        &mut torch_cell,
        [0.5, 1.0, 0.5],
        [0.0, -0.4, 0.0],
        size,
        size,
    )
    .unwrap();
    assert!((through_torch.position[1] - 0.6).abs() < 1e-6);
    assert_eq!(through_torch.clipped, [false; 3]);
    assert!(!through_torch.on_ground);

    let mut air = MapWorld::new();
    let free =
        resolve_box_move_world(&mut air, [0.5, 10.0, 0.5], [0.0, -0.25, 0.0], size, size).unwrap();
    assert_eq!(free.position, [0.5, 9.75, 0.5]);
    assert_eq!(free.clipped, [false; 3]);
    assert!(!free.on_ground);

    assert_eq!(
        resolve_box_move_world(&mut air, [0.5, 1.0, 0.5], [0.0, -0.1, 0.0], 0.0, size),
        Err(CollisionError::InvalidInput)
    );
    assert_eq!(
        resolve_box_move_world(&mut air, [0.5, 1.0, 0.5], [0.0, -0.1, 0.0], size, -1.0),
        Err(CollisionError::InvalidInput)
    );
    assert_eq!(
        resolve_box_move_world(&mut air, [0.5, 1.0, 0.5], [0.0, -0.1, 0.0], f64::NAN, size),
        Err(CollisionError::InvalidInput)
    );
    assert_eq!(
        resolve_box_move_world(
            &mut air,
            [f32::INFINITY, 1.0, 0.5],
            [0.0, -0.1, 0.0],
            size,
            size
        ),
        Err(CollisionError::InvalidInput)
    );
}
