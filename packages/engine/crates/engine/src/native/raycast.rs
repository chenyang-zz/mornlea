use std::ops::ControlFlow;

use crate::native::contracts::KernelError;
use crate::native::contracts::raycast::{
    Ray, RayBatch, RayCursor, RayFace, RayRecord, RayTraversalError, RaycastOp,
};
use crate::raycast::{
    RaycastCursor, RaycastInput, advance_raycast, walk_raycast, walk_raycast_limited,
};

/// Unit look vector for yaw and pitch in radians. Round each trigonometric result before multiplication.
pub fn look_direction(yaw: f32, pitch: f32) -> [f32; 3] {
    let cos_pitch = f64::from(pitch).cos() as f32;
    [
        -(f64::from(yaw).sin() as f32) * cos_pitch,
        f64::from(pitch).sin() as f32,
        -(f64::from(yaw).cos() as f32) * cos_pitch,
    ]
}

/// Rejects non-finite vectors and lengths below 1e-6.
pub fn normalized_direction(direction: [f32; 3]) -> Option<[f32; 3]> {
    if direction.iter().any(|component| !component.is_finite()) {
        return None;
    }
    let length = f64::from(direction[0])
        .hypot(f64::from(direction[1]))
        .hypot(f64::from(direction[2]));
    if length < 1e-6 {
        return None;
    }
    let inverse = (1.0 / length) as f32;
    Some(direction.map(|component| component * inverse))
}

/// Walks a validated ray cell by cell with zero batch buffer until `visit`
/// breaks or the ray exceeds `ray.maximum`.
#[inline]
pub fn traverse_ray<T>(
    ray: Ray,
    visit: impl FnMut(RayRecord) -> ControlFlow<T>,
) -> Result<Option<T>, KernelError> {
    ray.validate()?;
    let mut cursor = RaycastCursor::start(&RaycastInput {
        origin: ray.origin,
        direction: ray.direction,
        maximum: ray.maximum,
    });
    Ok(walk_raycast(&mut cursor, ray.maximum, true, visit))
}

/// Walks a validated ray with an explicit cell-visit ceiling. Completing on
/// exactly `max_visits` cells returns `Ok(None)`; crossing to a
/// `(max_visits + 1)`-th cell returns `Err(RayTraversalError::VisitLimit)`
/// without invoking `visit` on that cell.
#[inline]
pub fn traverse_ray_limited<T>(
    ray: Ray,
    max_visits: usize,
    visit: impl FnMut(RayRecord) -> ControlFlow<T>,
) -> Result<Option<T>, RayTraversalError> {
    ray.validate()
        .map_err(|_| RayTraversalError::InvalidInput)?;
    let mut cursor = RaycastCursor::start(&RaycastInput {
        origin: ray.origin,
        direction: ray.direction,
        maximum: ray.maximum,
    });
    walk_raycast_limited(&mut cursor, ray.maximum, max_visits, visit)
}

/// Stateless provider; the caller owns complete DDA continuation.
pub struct NativeRaycast;

impl RaycastOp for NativeRaycast {
    fn next_batch(&self, cursor: &mut RayCursor) -> Result<RayBatch, KernelError> {
        let fresh = cursor.continuation.is_none();
        let inner = cursor.continuation.get_or_insert_with(|| {
            RaycastCursor::start(&RaycastInput {
                origin: cursor.ray.origin,
                direction: cursor.ray.direction,
                maximum: cursor.ray.maximum,
            })
        });
        let mut records = [RayRecord {
            cell: [0; 3],
            face: RayFace::Origin,
            distance: 0.0,
        }; 64];
        let mut slot = 0;
        let count = advance_raycast(inner, cursor.ray.maximum, fresh, |record| {
            records[slot] = record;
            slot += 1;
        });
        let done = inner.state == 2;
        RayBatch::from_parts(records, count, done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raycast_late_batches_have_bounded_advance_work() {
        let mut cursor = RayCursor::try_new(Ray {
            origin: [0.5; 3],
            direction: [1.0, 0.0, 0.0],
            maximum: 100_000.0,
        })
        .unwrap();
        crate::raycast::work::take();
        for batch_index in 0..1024 {
            let batch = NativeRaycast.next_batch(&mut cursor).unwrap();
            let (starts, advances) = crate::raycast::work::take();
            assert_eq!(
                starts,
                usize::from(batch_index == 0),
                "continuation must retain its DDA state"
            );
            assert!(
                advances <= 64,
                "one batch performed {advances} advances at history batch {batch_index}"
            );
            assert_eq!(batch.records().len(), 64);
            assert_eq!(batch.records()[63].cell, [63 + batch_index * 64, 0, 0]);
            assert!(!batch.is_done());
        }
    }

    #[test]
    fn traverse_ray_stops_immediately_on_break() {
        crate::raycast::work::take();
        let mut seen = 0usize;
        let hit = traverse_ray(
            Ray {
                origin: [0.5; 3],
                direction: [1.0, 0.0, 0.0],
                maximum: 200.0,
            },
            |record| {
                seen += 1;
                if seen == 5 {
                    ControlFlow::Break(record)
                } else {
                    ControlFlow::Continue(())
                }
            },
        )
        .unwrap()
        .unwrap();
        let (starts, advances) = crate::raycast::work::take();
        assert_eq!(starts, 1);
        assert_eq!(
            advances, 4,
            "origin plus 4 advances, no trailing batch work"
        );
        assert_eq!(hit.cell, [4, 0, 0]);
        assert_eq!(hit.face, RayFace::NegX);
        assert_eq!(hit.distance.to_bits(), 3.5_f32.to_bits());
    }

    #[test]
    fn traverse_ray_matches_batched_stream_on_deterministic_and_edge_rays() {
        let mut rays = vec![
            Ray {
                origin: [-0.25, -1.75, -2.5],
                direction: [-1.0, 0.0, 0.0],
                maximum: 6.5,
            },
            Ray {
                origin: [0.5; 3],
                direction: [1.0 / 3.0_f32.sqrt(); 3],
                maximum: 5.0,
            },
            Ray {
                origin: [0.0, 0.5, 0.5],
                direction: [1.0, 0.0, 0.0],
                maximum: 6.0,
            },
            Ray {
                origin: [6.0 - f32::from_bits(6.0_f32.to_bits() + 1), 0.5, 0.5],
                direction: [1.0, 0.0, 0.0],
                maximum: 6.0,
            },
            Ray {
                origin: [i32::MIN as f32, 0.5, 0.5],
                direction: [-1.0, 0.0, 0.0],
                maximum: 2.0,
            },
            Ray {
                origin: [i32::MAX as f32, 0.5, 0.5],
                direction: [1.0, 0.0, 0.0],
                maximum: 2.0,
            },
        ];
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next_f32 = |lo: f32, hi: f32| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let u = (state >> 40) as f32 / (1u32 << 24) as f32;
            lo + (hi - lo) * u
        };
        for _ in 0..240 {
            let origin = [
                next_f32(-100.0, 100.0),
                next_f32(-64.0, 320.0),
                next_f32(-100.0, 100.0),
            ];
            let yaw = next_f32(-std::f32::consts::PI, std::f32::consts::PI);
            let pitch = next_f32(-1.5, 1.5);
            let Some(direction) = normalized_direction(look_direction(yaw, pitch)) else {
                continue;
            };
            let maximum = next_f32(0.05, 80.0);
            rays.push(Ray {
                origin,
                direction,
                maximum,
            });
        }

        for (index, ray) in rays.into_iter().enumerate() {
            // In f32, i32::MAX rounds up to 2^31 and saturates the boundary
            // arithmetic, so index 5 never terminates on the preserved f32 DDA.
            let record_limit = if index == 5 { 256 } else { usize::MAX };
            let mut batched = Vec::new();
            let mut cursor = RayCursor::try_new(ray).unwrap();
            let mut batch_done = false;
            loop {
                let batch = NativeRaycast.next_batch(&mut cursor).unwrap();
                batched.extend_from_slice(batch.records());
                if batch.is_done() {
                    batch_done = true;
                    break;
                }
                if batched.len() >= record_limit {
                    batched.truncate(record_limit);
                    break;
                }
            }
            let mut streamed = Vec::new();
            let result = traverse_ray(ray, |record| {
                streamed.push(record);
                if streamed.len() >= record_limit {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
            .unwrap();
            assert_eq!(result.is_none(), batch_done);
            assert_eq!(streamed.len(), batched.len());
            for (s, b) in streamed.iter().zip(&batched) {
                assert_eq!(s.cell, b.cell);
                assert_eq!(s.face, b.face);
                assert_eq!(s.distance.to_bits(), b.distance.to_bits());
            }
        }
    }
}
