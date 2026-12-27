use std::ops::ControlFlow;

use super::{clip_boxes, clip_world, traverse_blocks};
use crate::native::contracts::raycast::{
    RayBlockMode, RayBox, RayError, RayFace, RayFluidMode, RayShape, RayTraversalError, RayWorld,
};

#[test]
fn traverse_blocks_uses_z_then_y_then_x_corner_priority() {
    let mut visited = Vec::new();
    let result = traverse_blocks([0.5, 0.5, 0.5], [1.5, 1.5, 1.5], 10, |cell| {
        visited.push(cell);
        ControlFlow::<()>::Continue(())
    });
    assert_eq!(result, Ok(None));
    assert_eq!(visited, vec![[0, 0, 0], [0, 0, 1], [0, 1, 1], [1, 1, 1]]);
}

#[test]
fn traverse_blocks_handles_equal_negative_zero_and_non_finite() {
    let mut visits = 0usize;
    assert_eq!(
        traverse_blocks([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], 0, |_| {
            visits += 1;
            ControlFlow::<()>::Continue(())
        }),
        Ok(None)
    );
    assert_eq!(visits, 0);

    let mut neg_zero_visits = 0usize;
    assert_eq!(
        traverse_blocks([-0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 10, |_| {
            neg_zero_visits += 1;
            ControlFlow::<()>::Continue(())
        }),
        Ok(None)
    );
    assert_eq!(neg_zero_visits, 4);

    for (start, end) in [
        ([f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ([0.0, 0.0, 0.0], [f64::INFINITY, 0.0, 0.0]),
        ([f64::NEG_INFINITY, 0.0, 0.0], [1.0, 0.0, 0.0]),
    ] {
        assert_eq!(
            traverse_blocks(start, end, 4, |_| ControlFlow::<()>::Continue(())),
            Err(RayTraversalError::NonFinite)
        );
    }
}

#[test]
fn traverse_blocks_applies_start_lerp_and_zero_sign_finite_step() {
    let mut visited = Vec::new();
    let result = traverse_blocks([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 10, |cell| {
        visited.push(cell);
        ControlFlow::<()>::Continue(())
    });
    assert_eq!(result, Ok(None));
    assert_eq!(
        visited,
        vec![
            [-1, 0, 0],
            [-1, 0, 0],
            [-1, 0, 0],
            [0, 0, 0],
            [1, 0, 0],
            [2, 0, 0]
        ]
    );
}

#[test]
fn traverse_blocks_enforces_visit_limit_and_handles_i32_max_finitely() {
    let mut seen = 0usize;
    assert_eq!(
        traverse_blocks([0.5, 0.5, 0.5], [4.5, 0.5, 0.5], 0, |_| {
            seen += 1;
            ControlFlow::<()>::Continue(())
        }),
        Err(RayTraversalError::VisitLimit)
    );
    assert_eq!(seen, 0);

    let mut exact = 0usize;
    assert_eq!(
        traverse_blocks([0.5, 0.5, 0.5], [4.5, 0.5, 0.5], 5, |_| {
            exact += 1;
            ControlFlow::<()>::Continue(())
        }),
        Ok(None)
    );
    assert_eq!(exact, 5);

    let mut capped = 0usize;
    assert_eq!(
        traverse_blocks([0.5, 0.5, 0.5], [5.5, 0.5, 0.5], 5, |_| {
            capped += 1;
            ControlFlow::<()>::Continue(())
        }),
        Err(RayTraversalError::VisitLimit)
    );
    assert_eq!(capped, 5);

    let mut edge_visits = 0usize;
    assert_eq!(
        traverse_blocks(
            [f64::from(i32::MAX), 0.5, 0.5],
            [f64::from(i32::MAX) + 2.0, 0.5, 0.5],
            16,
            |_| {
                edge_visits += 1;
                ControlFlow::<()>::Continue(())
            }
        ),
        Ok(None)
    );
    assert!(edge_visits > 0 && edge_visits <= 16);
}

#[test]
fn approximate_nearest_matches_horizon_tie_order() {
    assert_eq!(RayFace::approximate_nearest([0.0, 0.0, 0.0]), RayFace::NegY);
    assert_eq!(
        RayFace::approximate_nearest([f64::NAN, 0.0, 0.0]),
        RayFace::NegZ
    );
    assert_eq!(
        RayFace::approximate_nearest([0.0, -1.0, -1.0]),
        RayFace::NegY
    );
    assert_eq!(RayFace::approximate_nearest([0.0, 0.0, 1.0]), RayFace::PosZ);
    assert_eq!(
        RayFace::approximate_nearest([0.0, -0.6428, -0.7660]).opposite(),
        RayFace::PosZ
    );
    assert_eq!(RayFace::approximate_nearest([1.0, 0.0, 0.0]), RayFace::PosX);
    assert_eq!(
        RayFace::approximate_nearest([-1.0, 0.0, 0.0]),
        RayFace::NegX
    );
    assert_eq!(RayFace::approximate_nearest([0.0, 1.0, 0.0]), RayFace::PosY);
    assert_eq!(
        RayFace::approximate_nearest([0.0, -1.0, 0.0]),
        RayFace::NegY
    );
}

#[test]
fn clip_boxes_handles_all_faces_sub_voxel_and_inside_hits() {
    let unit = [RayBox::UNIT];
    for (start, end, expected_face) in [
        ([0.5, 0.5, 0.5], [2.5, 0.5, 0.5], RayFace::NegX),
        ([3.5, 0.5, 0.5], [1.5, 0.5, 0.5], RayFace::PosX),
        ([2.5, -0.5, 0.5], [2.5, 1.5, 0.5], RayFace::NegY),
        ([2.5, 2.5, 0.5], [2.5, 0.5, 0.5], RayFace::PosY),
        ([2.5, 0.5, -1.5], [2.5, 0.5, 1.5], RayFace::NegZ),
        ([2.5, 0.5, 2.5], [2.5, 0.5, -0.5], RayFace::PosZ),
    ] {
        let hit = clip_boxes(&unit, start, end, [2, 0, 0]).unwrap();
        assert_eq!(hit.face, expected_face);
        assert!(!hit.inside);
    }

    let bed = [RayBox::new([0.0, 0.0, 0.0], [1.0, 9.0 / 16.0, 1.0])];
    assert!(clip_boxes(&bed, [0.5, 0.7, -1.0], [0.5, 0.7, 2.0], [0, 0, 0]).is_none());
    let bed_hit = clip_boxes(&bed, [0.5, 0.5, -1.0], [0.5, 0.5, 2.0], [0, 0, 0]).unwrap();
    assert_eq!(bed_hit.face, RayFace::NegZ);
    assert!(!bed_hit.inside);

    let two = [
        RayBox::new([0.0, 0.0, 0.6], [1.0, 1.0, 1.0]),
        RayBox::new([0.0, 0.0, 0.2], [1.0, 1.0, 0.4]),
    ];
    let hit = clip_boxes(&two, [0.5, 0.5, -1.0], [0.5, 0.5, 2.0], [0, 0, 0]).unwrap();
    assert!((hit.location[2] - 0.2).abs() < 1e-12);

    let sapling = [RayBox::new([0.1, 0.0, 0.1], [0.9, 0.8, 0.9])];
    let start = [0.5, 0.07625, 0.5];
    let end = [
        start[0],
        start[1] - 0.642_787_609_686_539_4 * 4.5,
        start[2] - 0.766_044_443_118_978 * 4.5,
    ];
    let inside = clip_boxes(&sapling, start, end, [0, 0, 0]).unwrap();
    assert!(inside.inside);
    assert_eq!(inside.face, RayFace::PosZ);

    assert!(clip_boxes(&unit, [0.5, 0.5, 0.5], [0.5 + 1e-4, 0.5, 0.5], [0, 0, 0]).is_none());

    let edge_hit = clip_boxes(
        &bed,
        [f64::from(i32::MIN), 2.37, 6.5],
        [f64::from(i32::MIN), 2.37, 1.5],
        [i32::MIN, 2, 5],
    )
    .expect("edge bed hit at i32::MIN");
    assert_eq!(edge_hit.face, RayFace::PosZ);
    assert!(!edge_hit.inside);
}

struct TestWorld {
    cells: Vec<([i32; 3], u16)>,
    fail_at: Option<[i32; 3]>,
}

impl RayWorld for TestWorld {
    type Error = &'static str;
    type Block = u16;

    fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
        if self.fail_at == Some(cell) {
            return Err("unobserved");
        }
        Ok(self
            .cells
            .iter()
            .find(|(pos, _)| *pos == cell)
            .map_or(0, |(_, id)| *id))
    }

    fn block_shape(
        &mut self,
        block: Self::Block,
        _cell: [i32; 3],
        _mode: RayBlockMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(match block {
            2 => RayShape::Box(RayBox::UNIT),
            3 => RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 0.5, 1.0])),
            4 => RayShape::Box(RayBox::new([0.0, 0.0, 0.5], [1.0, 1.0, 1.0])),
            _ => RayShape::Empty,
        })
    }

    fn fluid_shape(
        &mut self,
        block: Self::Block,
        _cell: [i32; 3],
        mode: RayFluidMode,
    ) -> Result<RayShape, Self::Error> {
        let shape = match (block, mode) {
            (_, RayFluidMode::None) => RayShape::Empty,
            (27, RayFluidMode::SourceOnly | RayFluidMode::Any | RayFluidMode::Water)
            | (28 | 4, RayFluidMode::Any | RayFluidMode::Water) => {
                RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 8.0 / 9.0, 1.0]))
            }
            (3, RayFluidMode::Any | RayFluidMode::Water) => RayShape::Box(RayBox::UNIT),
            _ => RayShape::Empty,
        };
        Ok(shape)
    }
}

#[test]
fn clip_world_handles_fluid_modes_distance_tie_and_errors() {
    let mut world = TestWorld {
        cells: vec![([0, 0, 1], 27), ([0, 0, 2], 2)],
        fail_at: None,
    };
    let none = clip_world(
        &mut world,
        [0.5, 0.5, 0.0],
        [0.5, 0.5, 4.0],
        RayBlockMode::Outline,
        RayFluidMode::None,
        16,
    )
    .unwrap()
    .unwrap();
    assert_eq!(none.block, 2);
    assert_eq!(none.hit.cell, [0, 0, 2]);

    let source = clip_world(
        &mut world,
        [0.5, 0.5, 0.0],
        [0.5, 0.5, 4.0],
        RayBlockMode::Outline,
        RayFluidMode::SourceOnly,
        16,
    )
    .unwrap()
    .unwrap();
    assert_eq!(source.block, 27);
    assert_eq!(source.hit.cell, [0, 0, 1]);

    world.cells = vec![([0, 0, 1], 28), ([0, 0, 2], 2)];
    let flowing_skip = clip_world(
        &mut world,
        [0.5, 0.5, 0.0],
        [0.5, 0.5, 4.0],
        RayBlockMode::Outline,
        RayFluidMode::SourceOnly,
        16,
    )
    .unwrap()
    .unwrap();
    assert_eq!(flowing_skip.hit.cell, [0, 0, 2]);

    let flowing_hit = clip_world(
        &mut world,
        [0.5, 0.5, 0.0],
        [0.5, 0.5, 4.0],
        RayBlockMode::Outline,
        RayFluidMode::Any,
        16,
    )
    .unwrap()
    .unwrap();
    assert_eq!(flowing_hit.hit.cell, [0, 0, 1]);

    let mut tie_world = TestWorld {
        cells: vec![([0, 0, 1], 3)],
        fail_at: None,
    };
    let tie = clip_world(
        &mut tie_world,
        [0.5, 1.0, 0.5],
        [0.5, 0.0, 1.5],
        RayBlockMode::Outline,
        RayFluidMode::Water,
        16,
    )
    .unwrap()
    .unwrap();
    assert_eq!(tie.hit.face, RayFace::PosY);
    assert!((tie.hit.location[1] - 0.5).abs() < 1e-12);
    assert!((tie.hit.location[2] - 1.0).abs() < 1e-12);

    let mut nearer_fluid_world = TestWorld {
        cells: vec![([0, 0, 1], 4)],
        fail_at: None,
    };
    let nearer_fluid = clip_world(
        &mut nearer_fluid_world,
        [0.5, 0.5, 0.0],
        [0.5, 0.5, 4.0],
        RayBlockMode::Outline,
        RayFluidMode::Water,
        16,
    )
    .unwrap()
    .unwrap();
    assert_eq!(nearer_fluid.hit.face, RayFace::NegZ);
    assert!((nearer_fluid.hit.location[2] - 1.0).abs() < 1e-12);

    tie_world.fail_at = Some([0, 0, 1]);
    assert_eq!(
        clip_world(
            &mut tie_world,
            [0.5, 0.5, 0.0],
            [0.5, 0.5, 4.0],
            RayBlockMode::Outline,
            RayFluidMode::None,
            16,
        ),
        Err(RayError::World("unobserved"))
    );
}
