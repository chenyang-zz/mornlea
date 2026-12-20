//! World-aware target classification and shared raycast walks for
//! authoritative interactions.

use domain::{BlockPos, Dimension};
pub use engine::native::contracts::raycast::{
    RayBlockMode, RayError, RayFace, RayFluidMode, RayHit, RayShape, RayTraversalError, RayWorld,
    WorldRayHit,
};
pub use engine::native::raycast::{
    clip_boxes, clip_world, look_direction, normalized_direction, ray_distance_squared,
    ray_segment, traverse_blocks,
};

use super::contracts::BlockObservation;
use super::state::{AuthorityRayReader, AuthorityReadView};

pub const DEFAULT_MAX_RAY_VISITS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetRayHit {
    pub observed: BlockObservation,
    pub face: RayFace,
    pub location: [f64; 3],
    pub inside: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetRayError {
    InvalidRay,
    Unobserved,
    VisitLimit,
}

/// Classify whether a cell has a non-empty outline shape.
pub fn target_block(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
    block: u16,
) -> bool {
    !world::block_ray_shape(block, RayBlockMode::Outline, || {
        view.block(
            dimension,
            BlockPos::new(pos.x(), pos.y().saturating_sub(1), pos.z()),
        )
    })
    .is_empty()
}

struct AuthorityRayWorld<'a, 'b> {
    reader: &'b mut AuthorityRayReader<'a>,
}

impl RayWorld for AuthorityRayWorld<'_, '_> {
    type Error = TargetRayError;
    type Block = BlockObservation;

    fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
        let pos = BlockPos::new(cell[0], cell[1], cell[2]);
        self.reader
            .observation(pos)
            .ok_or(TargetRayError::Unobserved)
    }

    fn block_shape(
        &mut self,
        block: Self::Block,
        _cell: [i32; 3],
        mode: RayBlockMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(self.reader.block_shape(block.pos, block.block, mode))
    }

    fn fluid_shape(
        &mut self,
        block: Self::Block,
        _cell: [i32; 3],
        mode: RayFluidMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(self.reader.fluid_shape(block.pos, block.block, mode))
    }
}

/// Clips a finite double-precision segment against the authority world view
/// using Horizon block and fluid shapes.
pub fn cast_world_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    start: [f64; 3],
    end: [f64; 3],
    blocks: RayBlockMode,
    fluids: RayFluidMode,
    max_visits: usize,
) -> Result<Option<TargetRayHit>, TargetRayError> {
    let mut reader = AuthorityRayReader::new(view, dimension);
    let mut ray_world = AuthorityRayWorld {
        reader: &mut reader,
    };
    match clip_world(&mut ray_world, start, end, blocks, fluids, max_visits) {
        Ok(hit) => Ok(hit.map(|found| TargetRayHit {
            observed: found.block,
            face: found.hit.face,
            location: found.hit.location,
            inside: found.hit.inside,
        })),
        Err(RayError::World(err)) => Err(err),
        Err(RayError::Traversal(RayTraversalError::VisitLimit)) => Err(TargetRayError::VisitLimit),
        Err(RayError::Traversal(RayTraversalError::NonFinite)) => Err(TargetRayError::InvalidRay),
    }
}

/// Walks the Horizon-aligned outline ray with a selectable fluid mode.
pub fn cast_target_ray_with_fluid(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
    fluids: RayFluidMode,
) -> Result<Option<TargetRayHit>, TargetRayError> {
    let (start, end) = ray_segment(origin, direction, reach).ok_or(TargetRayError::InvalidRay)?;
    cast_world_ray(
        view,
        dimension,
        start,
        end,
        RayBlockMode::Outline,
        fluids,
        DEFAULT_MAX_RAY_VISITS,
    )
}

/// Walks the Horizon-aligned outline ray ignoring fluids.
pub fn cast_target_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Result<Option<TargetRayHit>, TargetRayError> {
    cast_target_ray_with_fluid(
        view,
        dimension,
        origin,
        direction,
        reach,
        RayFluidMode::None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::contracts::{BlockWrite, ChunkKey, ServerLimits, SystemRule};
    use crate::core::generation::ChunkGenerator;
    use crate::core::state::{AuthorityState, TickContext};
    use crate::core::world::ReadyChunk;
    use domain::ChunkPos;
    use domain::mining::{BED_FOOT_SOUTH, DOOR_LOWER_FIRST, DOOR_UPPER};

    #[test]
    fn cast_target_ray_aligns_with_horizon_shapes_fluids_and_errors() {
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
        let solid = BlockPos::new(3, 121, 4);
        let bed = BlockPos::new(2, 121, 4);
        let behind_bed = BlockPos::new(2, 121, 5);
        let water_source = BlockPos::new(1, 121, 6);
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
            BlockWrite::try_new(
                ctx.read().observation(Dimension::OVERWORLD, bed).unwrap(),
                BED_FOOT_SOUTH,
            )
            .unwrap(),
            BlockWrite::try_new(
                ctx.read()
                    .observation(Dimension::OVERWORLD, behind_bed)
                    .unwrap(),
                2,
            )
            .unwrap(),
            BlockWrite::try_new(
                ctx.read()
                    .observation(Dimension::OVERWORLD, water_source)
                    .unwrap(),
                27,
            )
            .unwrap(),
        ];
        ctx.transaction()
            .try_system(SystemRule::Fluid, writes)
            .unwrap();

        let view = ctx.read();
        // Open doorway center passes along +Z past open DOOR_UPPER to solid behind.
        let center_hit = cast_target_ray(
            &view,
            Dimension::OVERWORLD,
            [3.5, 121.5, 0.5],
            [0.0, 0.0, 1.0],
            8.0,
        )
        .unwrap()
        .unwrap();
        assert_eq!(center_hit.observed.pos, solid);
        assert_eq!(center_hit.face, RayFace::NegZ);

        // Aiming at the open door leaf slab (x in 13/16..1.0) hits DOOR_UPPER.
        let leaf_hit = cast_target_ray(
            &view,
            Dimension::OVERWORLD,
            [3.9, 121.5, 0.5],
            [0.0, 0.0, 1.0],
            4.0,
        )
        .unwrap()
        .unwrap();
        assert_eq!(leaf_hit.observed.pos, open_high);

        // Ray above 9/16 bed misses bed and hits stone behind; ray at 0.5 hits bed.
        let over_bed = cast_target_ray(
            &view,
            Dimension::OVERWORLD,
            [2.5, 121.7, 2.5],
            [0.0, 0.0, 1.0],
            5.0,
        )
        .unwrap()
        .unwrap();
        assert_eq!(over_bed.observed.pos, behind_bed);
        let on_bed = cast_target_ray(
            &view,
            Dimension::OVERWORLD,
            [2.5, 121.5, 2.5],
            [0.0, 0.0, 1.0],
            5.0,
        )
        .unwrap()
        .unwrap();
        assert_eq!(on_bed.observed.pos, bed);

        // Fluid mode SourceOnly hits water source; None passes through.
        assert_eq!(
            cast_target_ray_with_fluid(
                &view,
                Dimension::OVERWORLD,
                [1.5, 121.5, 4.5],
                [0.0, 0.0, 1.0],
                4.0,
                RayFluidMode::SourceOnly,
            )
            .unwrap()
            .unwrap()
            .observed
            .pos,
            water_source
        );
        assert_eq!(
            cast_target_ray_with_fluid(
                &view,
                Dimension::OVERWORLD,
                [1.5, 121.5, 4.5],
                [0.0, 0.0, 1.0],
                4.0,
                RayFluidMode::None,
            ),
            Ok(None)
        );

        // Inside start returns inside: true with opposite cardinal face.
        let inside = cast_target_ray(
            &view,
            Dimension::OVERWORLD,
            [3.5, 121.5, 4.5],
            [-1.0, 0.0, 0.0],
            4.0,
        )
        .unwrap()
        .unwrap();
        assert!(inside.inside);
        assert_eq!(inside.observed.pos, solid);
        assert_eq!(inside.face, RayFace::PosX);

        // Unobserved chunk, invalid ray, invalid reach, and visit limit.
        assert_eq!(
            cast_target_ray(
                &view,
                Dimension::OVERWORLD,
                [0.5, 121.5, 2.5],
                [-1.0, 0.0, 0.0],
                5.0
            ),
            Err(TargetRayError::Unobserved)
        );
        assert_eq!(
            cast_target_ray(
                &view,
                Dimension::OVERWORLD,
                [0.5, 121.5, 2.5],
                [0.0, 0.0, 0.0],
                5.0
            ),
            Err(TargetRayError::InvalidRay)
        );
        assert_eq!(
            cast_target_ray(
                &view,
                Dimension::OVERWORLD,
                [0.5, 121.5, 2.5],
                [1.0, 0.0, 0.0],
                -1.0
            ),
            Err(TargetRayError::InvalidRay)
        );
        assert_eq!(
            cast_world_ray(
                &view,
                Dimension::OVERWORLD,
                [0.5, 121.5, 2.5],
                [6.5, 121.5, 2.5],
                RayBlockMode::Outline,
                RayFluidMode::None,
                1,
            ),
            Err(TargetRayError::VisitLimit)
        );
    }
}
