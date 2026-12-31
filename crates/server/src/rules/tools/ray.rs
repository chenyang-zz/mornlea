use domain::{BlockPos, Dimension, LookAngles, RejectReason};

use super::{ToolFailure, trusted};
use crate::core::contracts::{ActorKey, ActorLifecycle, BlockObservation};
use crate::core::interaction::{
    DEFAULT_MAX_RAY_VISITS, RayBlockMode, RayError, RayFace, RayFluidMode, RayShape, RayWorld,
    clip_world, look_direction, ray_segment,
};
use crate::core::state::{AuthorityRayReader, AuthorityReadView, RayCell};

#[derive(Clone, Copy)]
enum ToolCell {
    Observed(BlockObservation),
    OutOfBoundsAir,
}

#[derive(Clone, Copy)]
pub(super) struct RayHit {
    pub(super) observed: BlockObservation,
    pub(super) face: RayFace,
    pub(super) inside: bool,
}

struct ToolRayWorld<'a, 'b> {
    reader: &'b mut AuthorityRayReader<'a>,
}

impl RayWorld for ToolRayWorld<'_, '_> {
    type Error = ToolFailure;
    type Block = ToolCell;

    fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
        let pos = BlockPos::new(cell[0], cell[1], cell[2]);
        match self.reader.cell(pos) {
            RayCell::Observed(observed) => Ok(ToolCell::Observed(observed)),
            RayCell::OutOfBounds => Ok(ToolCell::OutOfBoundsAir),
            RayCell::Unobserved => Err(ToolFailure::Refused(RejectReason::ChunkNotReady)),
        }
    }

    fn block_shape(
        &mut self,
        block: Self::Block,
        _cell: [i32; 3],
        mode: RayBlockMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(match block {
            ToolCell::Observed(observed) => {
                self.reader.block_shape(observed.pos, observed.block, mode)
            }
            ToolCell::OutOfBoundsAir => RayShape::Empty,
        })
    }

    fn fluid_shape(
        &mut self,
        block: Self::Block,
        _cell: [i32; 3],
        mode: RayFluidMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(match block {
            ToolCell::Observed(observed) => {
                self.reader.fluid_shape(observed.pos, observed.block, mode)
            }
            ToolCell::OutOfBoundsAir => RayShape::Empty,
        })
    }
}

pub(super) fn cast_ray(
    view: &AuthorityReadView<'_>,
    actor: ActorKey,
    look: LookAngles,
    fluid_mode: RayFluidMode,
) -> Result<(Dimension, RayHit), ToolFailure> {
    let record = view
        .actor(actor)
        .filter(|record| record.lifecycle == ActorLifecycle::Active)
        .ok_or(ToolFailure::Refused(RejectReason::PlayerNotReady))?;
    let dimension = record.dimension;
    let tunables = view
        .environment()
        .ok_or_else(|| trusted("tool environment"))?
        .tunables;
    let position = record.motion.position().get();
    let origin = [
        position[0],
        position[1]
            + crate::core::actor_motion::actor_eye_height(view, actor, tunables.eye_height()),
        position[2],
    ];
    let (start, end) = ray_segment(
        origin,
        look_direction(look.yaw(), look.pitch()),
        tunables.interaction_reach(),
    )
    .ok_or(ToolFailure::Refused(RejectReason::InvalidRay))?;
    let mut reader = AuthorityRayReader::new(view, dimension);
    let mut ray_world = ToolRayWorld {
        reader: &mut reader,
    };
    match clip_world(
        &mut ray_world,
        start,
        end,
        RayBlockMode::Outline,
        fluid_mode,
        DEFAULT_MAX_RAY_VISITS,
    ) {
        Ok(Some(found)) => match found.block {
            ToolCell::Observed(observed) => Ok((
                dimension,
                RayHit {
                    observed,
                    face: found.hit.face,
                    inside: found.hit.inside,
                },
            )),
            ToolCell::OutOfBoundsAir => Err(ToolFailure::Refused(RejectReason::NoTarget)),
        },
        Ok(None) => Err(ToolFailure::Refused(RejectReason::NoTarget)),
        Err(RayError::World(err)) => Err(err),
        Err(RayError::Traversal(_)) => Err(ToolFailure::Refused(RejectReason::InvalidRay)),
    }
}

pub(super) fn cast_block_distance(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Result<Option<f64>, ToolFailure> {
    let (start, end) = ray_segment(origin, direction, reach)
        .ok_or(ToolFailure::Refused(RejectReason::InvalidRay))?;
    let mut reader = AuthorityRayReader::new(view, dimension);
    let mut ray_world = ToolRayWorld {
        reader: &mut reader,
    };
    match clip_world(
        &mut ray_world,
        start,
        end,
        RayBlockMode::Outline,
        RayFluidMode::None,
        DEFAULT_MAX_RAY_VISITS,
    ) {
        Ok(Some(found)) => Ok(Some(
            crate::core::interaction::ray_distance_squared(start, found.hit.location).sqrt(),
        )),
        Ok(None) => Ok(None),
        Err(RayError::World(err)) => Err(err),
        Err(RayError::Traversal(_)) => Err(ToolFailure::Refused(RejectReason::InvalidRay)),
    }
}
