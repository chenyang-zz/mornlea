use std::ops::ControlFlow;

use engine::native::contracts::KernelError;
use engine::native::contracts::raycast::{Ray, RayCursor, RayFace, RayTraversalError, RaycastOp};
use engine::native::raycast::{NativeRaycast, traverse_ray, traverse_ray_limited};

#[test]
fn test_input_validation() {
    // Valid ray
    let ray = Ray {
        origin: [0.0; 3],
        direction: [1.0, 0.0, 0.0],
        maximum: 10.0,
    };
    assert!(RayCursor::try_new(ray).is_ok());

    // zero direction
    let ray = Ray {
        origin: [0.0; 3],
        direction: [0.0; 3],
        maximum: 10.0,
    };
    assert_eq!(
        RayCursor::try_new(ray).unwrap_err(),
        KernelError::InvalidInput
    );

    // nonfinite origin
    let ray = Ray {
        origin: [f32::NAN, 0.0, 0.0],
        direction: [1.0; 3],
        maximum: 10.0,
    };
    assert_eq!(
        RayCursor::try_new(ray).unwrap_err(),
        KernelError::InvalidInput
    );
    let ray = Ray {
        origin: [0.0, f32::INFINITY, 0.0],
        direction: [1.0; 3],
        maximum: 10.0,
    };
    assert_eq!(
        RayCursor::try_new(ray).unwrap_err(),
        KernelError::InvalidInput
    );

    // nonfinite direction
    let ray = Ray {
        origin: [0.0; 3],
        direction: [1.0, f32::NAN, 0.0],
        maximum: 10.0,
    };
    assert_eq!(
        RayCursor::try_new(ray).unwrap_err(),
        KernelError::InvalidInput
    );

    // negative max
    let ray = Ray {
        origin: [0.0; 3],
        direction: [1.0; 3],
        maximum: -5.0,
    };
    assert_eq!(
        RayCursor::try_new(ray).unwrap_err(),
        KernelError::InvalidInput
    );

    // zero max
    let ray = Ray {
        origin: [0.0; 3],
        direction: [1.0; 3],
        maximum: 0.0,
    };
    assert_eq!(
        RayCursor::try_new(ray).unwrap_err(),
        KernelError::InvalidInput
    );

    // nonfinite max
    let ray = Ray {
        origin: [0.0; 3],
        direction: [1.0; 3],
        maximum: f32::INFINITY,
    };
    assert_eq!(
        RayCursor::try_new(ray).unwrap_err(),
        KernelError::InvalidInput
    );
}

#[test]
fn test_repeated_call_on_done() {
    let ray = Ray {
        origin: [0.0; 3],
        direction: [1.0, 0.0, 0.0],
        maximum: 0.5,
    };
    let mut cursor = RayCursor::try_new(ray).unwrap();
    let provider = NativeRaycast;

    let batch = provider.next_batch(&mut cursor).unwrap();
    assert!(batch.is_done());

    let empty_batch = provider.next_batch(&mut cursor).unwrap();
    assert!(empty_batch.is_done());
    assert!(empty_batch.records().is_empty());
}

#[test]
fn test_negative_floor() {
    let ray = Ray {
        origin: [-0.25, 0.0, 0.0],
        direction: [-1.0, 0.0, 0.0],
        maximum: 1.0,
    };
    let mut cursor = RayCursor::try_new(ray).unwrap();
    let provider = NativeRaycast;

    let batch = provider.next_batch(&mut cursor).unwrap();
    assert_eq!(batch.records()[0].cell, [-1, 0, 0]);
    assert_eq!(batch.records()[0].face, RayFace::Origin);
}

#[test]
fn test_strict_priority() {
    let comp = 1.0 / (3.0_f32).sqrt();
    let ray = Ray {
        origin: [0.5; 3],
        direction: [comp; 3],
        maximum: 1.0,
    };
    let mut cursor = RayCursor::try_new(ray).unwrap();
    let provider = NativeRaycast;

    let batch = provider.next_batch(&mut cursor).unwrap();
    assert_eq!(batch.records()[1].cell, [1, 0, 0]);
    assert_eq!(batch.records()[2].cell, [1, 1, 0]);
    assert_eq!(batch.records()[3].cell, [1, 1, 1]);
}

#[test]
fn test_exact_endpoint() {
    let ray = Ray {
        origin: [0.0, 0.5, 0.5],
        direction: [1.0, 0.0, 0.0],
        maximum: 6.0,
    };
    let mut cursor = RayCursor::try_new(ray).unwrap();
    let provider = NativeRaycast;

    let batch = provider.next_batch(&mut cursor).unwrap();
    assert!(batch.is_done());
    assert_eq!(batch.records().len(), 7);
    assert_eq!(batch.records()[6].cell, [6, 0, 0]);
    assert_eq!(batch.records()[6].distance, 6.0);
}

#[test]
fn test_multi_batch_continuation() {
    let ray = Ray {
        origin: [0.5; 3],
        direction: [1.0, 0.0, 0.0],
        maximum: 70.0,
    };
    let mut cursor = RayCursor::try_new(ray).unwrap();
    let provider = NativeRaycast;

    let batch1 = provider.next_batch(&mut cursor).unwrap();
    assert_eq!(batch1.records().len(), 64);
    assert!(!batch1.is_done());

    let batch2 = provider.next_batch(&mut cursor).unwrap();
    assert_eq!(batch2.records().len(), 7);
    assert!(batch2.is_done());
    assert_eq!(batch2.records()[6].cell, [70, 0, 0]);
}

#[test]
fn retained_batch_is_independent_of_later_cursor_advances() {
    let ray = Ray {
        origin: [0.5; 3],
        direction: [1.0, 0.0, 0.0],
        maximum: 200.0,
    };
    let mut cursor = RayCursor::try_new(ray).unwrap();
    let first = NativeRaycast.next_batch(&mut cursor).unwrap();
    let first_before = first;
    for _ in 0..4 {
        NativeRaycast.next_batch(&mut cursor).unwrap();
    }
    assert_eq!(first, first_before);
    assert_eq!(first.records()[63].cell, [63, 0, 0]);
    assert_eq!(first.records()[63].distance.to_bits(), 62.5_f32.to_bits());
}

#[test]
fn traverse_ray_limited_enforces_exact_visit_boundary() {
    let exact_five = Ray {
        origin: [0.5; 3],
        direction: [1.0, 0.0, 0.0],
        maximum: 4.0,
    };

    let mut zero_visits = 0usize;
    assert_eq!(
        traverse_ray_limited(exact_five, 0, |_| {
            zero_visits += 1;
            ControlFlow::<()>::Continue(())
        }),
        Err(RayTraversalError::VisitLimit)
    );
    assert_eq!(zero_visits, 0);

    let mut five_visits = 0usize;
    assert_eq!(
        traverse_ray_limited(exact_five, 5, |_| {
            five_visits += 1;
            ControlFlow::<()>::Continue(())
        }),
        Ok(None)
    );
    assert_eq!(five_visits, 5);

    let mut capped_visits = 0usize;
    assert_eq!(
        traverse_ray_limited(
            Ray {
                maximum: 5.0,
                ..exact_five
            },
            5,
            |_| {
                capped_visits += 1;
                ControlFlow::<()>::Continue(())
            }
        ),
        Err(RayTraversalError::VisitLimit)
    );
    assert_eq!(capped_visits, 5);

    let mut break_visits = 0usize;
    let found = traverse_ray_limited(
        Ray {
            maximum: 5.0,
            ..exact_five
        },
        5,
        |record| {
            break_visits += 1;
            if break_visits == 5 {
                ControlFlow::Break(record.cell)
            } else {
                ControlFlow::Continue(())
            }
        },
    );
    assert_eq!(found, Ok(Some([4, 0, 0])));
    assert_eq!(break_visits, 5);

    let mut invalid_visits = 0usize;
    assert_eq!(
        traverse_ray_limited(
            Ray {
                direction: [0.0; 3],
                ..exact_five
            },
            5,
            |_| {
                invalid_visits += 1;
                ControlFlow::<()>::Continue(())
            }
        ),
        Err(RayTraversalError::InvalidInput)
    );
    assert_eq!(invalid_visits, 0);

    assert_eq!(
        traverse_ray(
            Ray {
                maximum: f32::NAN,
                ..exact_five
            },
            |_| ControlFlow::<()>::Continue(())
        ),
        Err(KernelError::InvalidInput)
    );
}
