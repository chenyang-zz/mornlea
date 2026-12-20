use domain::{BlockPos, Dimension, LookAngles, RejectReason};

use super::{ToolFailure, WORLD_MAX_Y, WORLD_MIN_Y, trusted};
use crate::core::contracts::{ActorKey, ActorLifecycle, BlockObservation};
use crate::core::interaction::{
    DEFAULT_MAX_RAY_VISITS, RayBlockMode, RayError, RayFace, RayFluidMode, RayShape, RayWorld,
    clip_world, look_direction, ray_segment,
};
use crate::core::state::{AuthorityRayReader, AuthorityReadView};

#[derive(Clone, Copy)]
pub(super) struct RayHit {
    pub(super) observed: BlockObservation,
    pub(super) face: RayFace,
}

struct ToolRayWorld<'a, 'b> {
    reader: &'b mut AuthorityRayReader<'a>,
}

impl RayWorld for ToolRayWorld<'_, '_> {
    type Error = ToolFailure;
    type Block = Option<BlockObservation>;

    fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
        let pos = BlockPos::new(cell[0], cell[1], cell[2]);
        // Source world reads outside height are immutable air, without mutation observations.
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&pos.y()) {
            return Ok(None);
        }
        self.reader
            .observation(pos)
            .map(Some)
            .ok_or(ToolFailure::Refused(RejectReason::ChunkNotReady))
    }

    fn block_shape(
        &mut self,
        block: Self::Block,
        _cell: [i32; 3],
        mode: RayBlockMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(match block {
            Some(observed) => self.reader.block_shape(observed.pos, observed.block, mode),
            None => RayShape::Empty,
        })
    }

    fn fluid_shape(
        &mut self,
        block: Self::Block,
        _cell: [i32; 3],
        mode: RayFluidMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(match block {
            Some(observed) => self.reader.fluid_shape(observed.pos, observed.block, mode),
            None => RayShape::Empty,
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
        position[1] + tunables.eye_height(),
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
            Some(observed) => Ok((
                dimension,
                RayHit {
                    observed,
                    face: found.hit.face,
                },
            )),
            None => Err(ToolFailure::Refused(RejectReason::NoTarget)),
        },
        Ok(None) => Err(ToolFailure::Refused(RejectReason::NoTarget)),
        Err(RayError::World(err)) => Err(err),
        Err(RayError::Traversal(_)) => Err(ToolFailure::Refused(RejectReason::InvalidRay)),
    }
}
