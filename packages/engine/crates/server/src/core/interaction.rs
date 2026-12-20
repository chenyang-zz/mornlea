//! World-aware target classification and shared raycast walks for
//! authoritative interactions.
use std::ops::ControlFlow;

use domain::{BlockPos, Dimension};
use engine::native::contracts::raycast::{Ray, RayFace};
pub use engine::native::raycast::{
    look_direction, normalized_direction, traverse_ray, traverse_ray_limited,
};

use super::contracts::BlockObservation;
use super::state::{AuthorityRayReader, AuthorityReadView};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetRayHit {
    pub observed: BlockObservation,
    pub face: RayFace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetRayError {
    InvalidRay,
    Unobserved,
}

/// Classify an already observed cell. The caller owns observation/readiness
/// errors; a target is not proof of collision, support or harvestability.
pub fn target_block(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
    block: u16,
) -> bool {
    domain::mining::interaction_target(block, || {
        view.block(
            dimension,
            BlockPos::new(pos.x(), pos.y().saturating_sub(1), pos.z()),
        )
    })
}

/// Walks the zero-buffer ray kernel with a chunk-cached authority reader and
/// returns the first interaction target within `reach`. Any unobserved cell
/// stops the walk with `TargetRayError::Unobserved`.
pub fn cast_target_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Result<Option<TargetRayHit>, TargetRayError> {
    let direction = normalized_direction(direction).ok_or(TargetRayError::InvalidRay)?;
    let mut reader = AuthorityRayReader::new(view, dimension);
    let outcome = traverse_ray(
        Ray {
            origin,
            direction,
            maximum: reach,
        },
        |record| {
            let cell = BlockPos::new(record.cell[0], record.cell[1], record.cell[2]);
            match reader.observation(cell) {
                None => ControlFlow::Break(Err(TargetRayError::Unobserved)),
                Some(observed) if !reader.is_target(cell, observed.block) => {
                    ControlFlow::Continue(())
                }
                Some(observed) => ControlFlow::Break(Ok(TargetRayHit {
                    observed,
                    face: record.face,
                })),
            }
        },
    )
    .map_err(|_| TargetRayError::InvalidRay)?;
    outcome.transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::contracts::{BlockWrite, ChunkKey, ServerLimits, SystemRule};
    use crate::core::generation::ChunkGenerator;
    use crate::core::state::{AuthorityState, TickContext};
    use crate::core::world::ReadyChunk;
    use domain::ChunkPos;
    use domain::mining::{DOOR_LOWER_FIRST, DOOR_UPPER};
    use engine::native::contracts::raycast::{RayCursor, RaycastOp};
    use engine::native::raycast::NativeRaycast;

    fn reference_cast(
        view: &AuthorityReadView<'_>,
        dimension: Dimension,
        origin: [f32; 3],
        direction: [f32; 3],
        reach: f32,
    ) -> Result<Option<TargetRayHit>, TargetRayError> {
        let direction = normalized_direction(direction).ok_or(TargetRayError::InvalidRay)?;
        let mut cursor = RayCursor::try_new(Ray {
            origin,
            direction,
            maximum: reach,
        })
        .map_err(|_| TargetRayError::InvalidRay)?;
        loop {
            let batch = NativeRaycast
                .next_batch(&mut cursor)
                .map_err(|_| TargetRayError::InvalidRay)?;
            for record in batch.records() {
                let cell = BlockPos::new(record.cell[0], record.cell[1], record.cell[2]);
                match view.observation(dimension, cell) {
                    None => return Err(TargetRayError::Unobserved),
                    Some(observed) if !target_block(view, dimension, cell, observed.block) => {}
                    Some(observed) => {
                        return Ok(Some(TargetRayHit {
                            observed,
                            face: record.face,
                        }));
                    }
                }
            }
            if batch.is_done() {
                return Ok(None);
            }
        }
    }

    #[test]
    fn cast_target_ray_matches_batched_reference_across_outcomes() {
        let mut authority = AuthorityState::try_new(
            ServerLimits::try_new(4, 512, 64, 16, 16, 1_048_576).unwrap(),
            12345,
        )
        .unwrap();
        let mut ctx = TickContext::harness_full(&mut authority);
        let mut generator = ChunkGenerator::try_new(12345, true).unwrap();
        for cx in 0..=1 {
            let key = ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(cx, 0),
            };
            ctx.preload_ready_chunk(
                ReadyChunk::try_new(key, 1, 1, generator.generate(key).unwrap()).unwrap(),
            );
        }
        let open_low = BlockPos::new(3, 120, 2);
        let open_high = BlockPos::new(3, 121, 2);
        let solid = BlockPos::new(5, 121, 2);
        let writes = vec![
            BlockWrite::try_new(
                ctx.read()
                    .observation(Dimension::OVERWORLD, open_low)
                    .unwrap(),
                DOOR_LOWER_FIRST + 1,
            )
            .unwrap(),
            BlockWrite::try_new(
                ctx.read()
                    .observation(Dimension::OVERWORLD, open_high)
                    .unwrap(),
                DOOR_UPPER,
            )
            .unwrap(),
            BlockWrite::try_new(
                ctx.read().observation(Dimension::OVERWORLD, solid).unwrap(),
                2,
            )
            .unwrap(),
        ];
        ctx.transaction()
            .try_system(SystemRule::Fluid, writes)
            .unwrap();

        let view = ctx.read();
        let cases = [
            ([0.5, 121.5, 2.5], [1.0, 0.0, 0.0], 8.0), // passes open DOOR_UPPER, hits solid
            ([0.5, 121.5, 2.5], look_direction(-1.5, 0.0), 3.0), // miss in open air
            ([0.5, 121.5, 2.5], [-1.0, 0.0, 0.0], 5.0), // unobserved chunk (-1, 0)
            ([0.5, 121.5, 2.5], [0.0, 0.0, 0.0], 5.0), // invalid ray
            ([0.5, 121.5, 2.5], [1.0, 0.0, 0.0], -1.0), // invalid reach
        ];
        for (origin, direction, reach) in cases {
            assert_eq!(
                cast_target_ray(&view, Dimension::OVERWORLD, origin, direction, reach),
                reference_cast(&view, Dimension::OVERWORLD, origin, direction, reach),
            );
        }
    }
}
