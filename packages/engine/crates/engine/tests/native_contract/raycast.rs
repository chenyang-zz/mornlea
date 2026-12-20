use std::ops::ControlFlow;

use engine::native::contracts::raycast::{
    RayBlockMode, RayBox, RayError, RayFace, RayFluidMode, RayShape, RayTraversalError, RayWorld,
};
use engine::native::raycast::{
    clip_boxes, clip_world, look_direction, normalized_direction, ray_distance_squared,
    ray_segment, traverse_blocks,
};

#[test]
fn ray_segment_rejects_invalid_inputs_and_builds_unit_end() {
    assert!(ray_segment([0.0; 3], [0.0; 3], 5.0).is_none());
    assert!(ray_segment([f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], 5.0).is_none());
    assert!(ray_segment([0.0; 3], [1.0, f32::INFINITY, 0.0], 5.0).is_none());
    assert!(ray_segment([0.0; 3], [1.0, 0.0, 0.0], 0.0).is_none());
    assert!(ray_segment([0.0; 3], [1.0, 0.0, 0.0], -1.0).is_none());
    assert!(ray_segment([0.0; 3], [1.0, 0.0, 0.0], f32::INFINITY).is_none());

    let (start, end) = ray_segment([1.0, 2.0, 3.0], [3.0, 4.0, 0.0], 5.0).unwrap();
    assert_eq!(start, [1.0, 2.0, 3.0]);
    assert!((end[0] - 4.0).abs() < 1e-12);
    assert!((end[1] - 6.0).abs() < 1e-12);
    assert!((end[2] - 3.0).abs() < 1e-12);
    assert!((ray_distance_squared(start, end) - 25.0).abs() < 1e-11);
}

#[test]
fn traverse_blocks_contract_covers_negative_floor_ties_and_limits() {
    let mut visited = Vec::new();
    traverse_blocks([-0.25, 0.5, 0.5], [-2.25, 0.5, 0.5], 10, |cell| {
        visited.push(cell);
        ControlFlow::<()>::Continue(())
    })
    .unwrap();
    assert_eq!(visited, vec![[-1, 0, 0], [-2, 0, 0], [-3, 0, 0]]);

    let mut diagonal = Vec::new();
    traverse_blocks([0.5, 0.5, 0.5], [1.5, 1.5, 1.5], 10, |cell| {
        diagonal.push(cell);
        ControlFlow::<()>::Continue(())
    })
    .unwrap();
    assert_eq!(diagonal, vec![[0, 0, 0], [0, 0, 1], [0, 1, 1], [1, 1, 1]]);

    assert_eq!(
        traverse_blocks([0.5; 3], [10.5, 0.5, 0.5], 3, |_| {
            ControlFlow::<()>::Continue(())
        }),
        Err(RayTraversalError::VisitLimit)
    );
    assert_eq!(
        traverse_blocks([f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], 3, |_| {
            ControlFlow::<()>::Continue(())
        }),
        Err(RayTraversalError::NonFinite)
    );
}

#[test]
fn ray_shape_and_clip_boxes_contract() {
    assert!(RayShape::Empty.is_empty());
    assert!(RayShape::Empty.as_slice().is_empty());
    let single = RayShape::Box(RayBox::UNIT);
    assert!(!single.is_empty());
    assert_eq!(single.as_slice(), &[RayBox::UNIT]);

    let door_slab = [RayBox::new([0.0, 0.0, 13.0 / 16.0], [1.0, 1.0, 1.0])];
    assert!(clip_boxes(&door_slab, [0.5, 0.5, -1.0], [0.5, 0.5, 0.5], [0, 0, 0]).is_none());
    let hit = clip_boxes(&door_slab, [0.5, 0.5, -1.0], [0.5, 0.5, 1.5], [0, 0, 0]).unwrap();
    assert_eq!(hit.face, RayFace::NegZ);
    assert!(!hit.inside);
    assert!((hit.location[2] - 13.0 / 16.0).abs() < 1e-12);
}

#[test]
fn clip_world_contract_with_look_direction() {
    struct SingleBlockWorld;
    impl RayWorld for SingleBlockWorld {
        type Error = ();
        type Block = u16;
        fn block(&mut self, cell: [i32; 3]) -> Result<u16, ()> {
            Ok(if cell == [0, 0, -3] { 2 } else { 0 })
        }
        fn block_shape(
            &mut self,
            block: u16,
            _cell: [i32; 3],
            _mode: RayBlockMode,
        ) -> Result<RayShape, ()> {
            Ok(if block == 2 {
                RayShape::Box(RayBox::UNIT)
            } else {
                RayShape::Empty
            })
        }
        fn fluid_shape(
            &mut self,
            _block: u16,
            _cell: [i32; 3],
            _mode: RayFluidMode,
        ) -> Result<RayShape, ()> {
            Ok(RayShape::Empty)
        }
    }

    let dir = normalized_direction(look_direction(0.0, 0.0)).unwrap();
    let (start, end) = ray_segment([0.5, 0.5, 0.5], dir, 5.0).unwrap();
    let hit = clip_world(
        &mut SingleBlockWorld,
        start,
        end,
        RayBlockMode::Outline,
        RayFluidMode::None,
        64,
    )
    .unwrap()
    .unwrap();
    assert_eq!(hit.block, 2);
    assert_eq!(hit.hit.cell, [0, 0, -3]);
    assert_eq!(hit.hit.face, RayFace::PosZ);

    let err = clip_world(
        &mut SingleBlockWorld,
        start,
        end,
        RayBlockMode::Outline,
        RayFluidMode::None,
        1,
    );
    assert_eq!(err, Err(RayError::Traversal(RayTraversalError::VisitLimit)));
}
