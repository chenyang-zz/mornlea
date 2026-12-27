use domain::mining::DEFAULT_EYE_HEIGHT;
use domain::{BlockPos, Dimension, LookAngles, PlayerPose};
use engine::native::contracts::raycast::{
    RayBlockMode, RayError, RayFace, RayFluidMode, RayShape, RayWorld,
};
use engine::native::raycast::{clip_world, look_direction, ray_segment};

use crate::presentation::FiniteRay;
use crate::session::{WorldBlockCursor, WorldConfirmed};

const MAX_QUERY_RAY_VISITS: usize = 256;
const CAMERA_BOX_HALF: f64 = 0.1;
const CAMERA_PULLBACK_MARGIN: f32 = 0.05;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TargetedBlock {
    pub pos: BlockPos,
    pub block_id: u16,
    pub face: RayFace,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CrosshairTarget {
    pub block: Option<TargetedBlock>,
    pub fluid_source: Option<BlockPos>,
}

struct QueryRayWorld<'a> {
    cursor: WorldBlockCursor<'a>,
}

impl RayWorld for QueryRayWorld<'_> {
    type Error = ();
    type Block = u16;

    fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
        self.cursor
            .block_at(BlockPos::new(cell[0], cell[1], cell[2]))
            .ok_or(())
    }

    fn block_shape(
        &mut self,
        block: Self::Block,
        cell: [i32; 3],
        mode: RayBlockMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(::world::block_ray_shape(block, mode, || {
            self.cursor
                .block_at(BlockPos::new(cell[0], cell[1].saturating_sub(1), cell[2]))
        }))
    }

    fn fluid_shape(
        &mut self,
        block: Self::Block,
        cell: [i32; 3],
        mode: RayFluidMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(::world::fluid_ray_shape(block, mode, || {
            self.cursor
                .block_at(BlockPos::new(cell[0], cell[1].saturating_add(1), cell[2]))
        }))
    }
}

pub(crate) fn eye_height_for_pose(pose: PlayerPose) -> f32 {
    match pose {
        PlayerPose::Standing => DEFAULT_EYE_HEIGHT,
        PlayerPose::Crouching => 1.27,
        PlayerPose::Swimming => 0.4,
    }
}

pub fn query_crosshair_target(
    world: &WorldConfirmed,
    dimension: Dimension,
    eye: [f32; 3],
    look: LookAngles,
) -> CrosshairTarget {
    let Some((start, end)) = ray_segment(
        eye,
        look_direction(look.yaw(), look.pitch()),
        FiniteRay::MAX_REACH,
    ) else {
        return CrosshairTarget::default();
    };
    let mut block_world = QueryRayWorld {
        cursor: world.block_cursor(dimension),
    };
    let block = match clip_world(
        &mut block_world,
        start,
        end,
        RayBlockMode::Outline,
        RayFluidMode::None,
        MAX_QUERY_RAY_VISITS,
    ) {
        Ok(Some(hit)) => {
            let pos = BlockPos::new(hit.hit.cell[0], hit.hit.cell[1], hit.hit.cell[2]);
            let block_id = world.block_at(dimension, pos).unwrap_or(0);
            Some(TargetedBlock {
                pos,
                block_id,
                face: hit.hit.face,
            })
        }
        Ok(None) | Err(RayError::World(())) | Err(RayError::Traversal(_)) => None,
    };

    let mut fluid_world = QueryRayWorld {
        cursor: world.block_cursor(dimension),
    };
    let fluid_source = match clip_world(
        &mut fluid_world,
        start,
        end,
        RayBlockMode::Outline,
        RayFluidMode::SourceOnly,
        MAX_QUERY_RAY_VISITS,
    ) {
        Ok(Some(hit)) => {
            let pos = BlockPos::new(hit.hit.cell[0], hit.hit.cell[1], hit.hit.cell[2]);
            world
                .block_at(dimension, pos)
                .filter(|&id| ::world::is_water_source(id))
                .map(|_| pos)
        }
        Ok(None) | Err(RayError::World(())) | Err(RayError::Traversal(_)) => None,
    };

    CrosshairTarget {
        block,
        fluid_source,
    }
}

/// Resolves the maximum unobstructed third-person camera distance using Horizon's
/// eight-corner camera box ray sweep against visual block shapes.
pub fn query_camera_pullback(
    world: &WorldConfirmed,
    dimension: Dimension,
    eye: [f32; 3],
    direction: [f32; 3],
    max_distance: f32,
) -> f32 {
    if !max_distance.is_finite() || max_distance <= 0.0 {
        return 0.0;
    }
    let len_sq = f64::from(direction[0]) * f64::from(direction[0])
        + f64::from(direction[1]) * f64::from(direction[1])
        + f64::from(direction[2]) * f64::from(direction[2]);
    if !len_sq.is_finite() || len_sq <= 1e-12 {
        return 0.0;
    }
    let inv = len_sq.sqrt().recip();
    let unit = [
        f64::from(direction[0]) * inv,
        f64::from(direction[1]) * inv,
        f64::from(direction[2]) * inv,
    ];
    let mut best = f64::from(max_distance);
    let mut ray_world = QueryRayWorld {
        cursor: world.block_cursor(dimension),
    };
    for corner in 0..8 {
        let ox = if (corner & 1) == 0 {
            -CAMERA_BOX_HALF
        } else {
            CAMERA_BOX_HALF
        };
        let oy = if (corner & 2) == 0 {
            -CAMERA_BOX_HALF
        } else {
            CAMERA_BOX_HALF
        };
        let oz = if (corner & 4) == 0 {
            -CAMERA_BOX_HALF
        } else {
            CAMERA_BOX_HALF
        };
        let start = [
            f64::from(eye[0]) + ox,
            f64::from(eye[1]) + oy,
            f64::from(eye[2]) + oz,
        ];
        let end = [
            start[0] + unit[0] * best,
            start[1] + unit[1] * best,
            start[2] + unit[2] * best,
        ];
        if let Ok(Some(hit)) = clip_world(
            &mut ray_world,
            start,
            end,
            RayBlockMode::Visual,
            RayFluidMode::None,
            MAX_QUERY_RAY_VISITS,
        ) {
            let dx = hit.hit.location[0] - start[0];
            let dy = hit.hit.location[1] - start[1];
            let dz = hit.hit.location[2] - start[2];
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            if dist.is_finite() && dist < best {
                best = dist;
            }
        }
    }
    ((best as f32) - CAMERA_PULLBACK_MARGIN).clamp(0.0, max_distance)
}
