//! Bounded numerical views borrow the confirmed owner anew at each actual position.

use super::*;
use crate::runtime_data;
use crate::session::WorldBlockCursor;
use engine::native::contracts::collision::{CellBoxes, CollisionError, CollisionWorld};

#[derive(Clone, Copy)]
pub(super) enum BorrowedEnvironment<'a> {
    Grid(StepEnvironment<'a>),
    World(&'a WorldConfirmed, Dimension),
}

impl BorrowedEnvironment<'_> {
    pub(super) fn step(
        self,
        state: PhysicsState,
        control: &PlayerControl,
    ) -> Result<(PhysicsState, [bool; 3], bool, bool), ClientError> {
        let map_error = |error| match error {
            KernelError::InvalidInput => ClientError::InvalidInput,
            _ => ClientError::Internal,
        };
        let result = match self {
            Self::Grid(environment) => {
                let fluid = environment.body_in_fluid();
                let motion = PreparedMotion::try_new(
                    state,
                    physics_controls(control, fluid),
                    F1_DEFAULT_TUNING,
                )
                .map_err(map_error)?;
                motion.resolve(*environment.grid()).map_err(map_error)?
            }
            Self::World(world, dimension) => {
                let mut cursor = world.block_cursor(dimension);
                let fluid = body_in_fluid(&mut cursor, state.position)?;
                let motion = PreparedMotion::try_new(
                    state,
                    physics_controls(control, fluid),
                    F1_DEFAULT_TUNING,
                )
                .map_err(map_error)?;
                let sweep = motion.sweep();
                validate_sweep_bounds(
                    state.position,
                    [sweep.minimum, sweep.maximum],
                    F1_DEFAULT_TUNING.step_height,
                )?;
                motion
                    .resolve_world(&mut ClientCollisionWorld { cursor })
                    .map_err(|error| match error {
                        CollisionError::InvalidInput => ClientError::InvalidInput,
                        CollisionError::World(client_error) => client_error,
                    })?
            }
        };
        Ok((
            result.state,
            result.clipped,
            result.used_step,
            result.hit_unknown,
        ))
    }

    pub(super) fn target(
        self,
        origin: [f32; 3],
        look: LookAngles,
        revision: ConfirmedRevision,
    ) -> Result<Option<RayTarget>, ClientError> {
        match self {
            Self::Grid(environment) => ray_target_grid(origin, look, revision, environment.grid()),
            Self::World(world, dimension) => {
                ray_target_world(origin, look, revision, world.block_cursor(dimension))
            }
        }
    }

    pub(super) fn block(self, position: BlockPos) -> Option<u16> {
        match self {
            Self::World(world, dimension) => world.block_at(dimension, position),
            Self::Grid(_) => None,
        }
    }
}

fn checked_integer(value: f64) -> Result<i32, ClientError> {
    if !value.is_finite() || value < f64::from(i32::MIN) || value > f64::from(i32::MAX) {
        return Err(ClientError::InvalidInput);
    }
    Ok(value as i32)
}

fn validate_sweep_bounds(
    position: [f32; 3],
    sweep: [[f32; 3]; 2],
    step_height: f32,
) -> Result<(), ClientError> {
    let lower = [
        f64::from(position[0]) + f64::from(sweep[0][0]) - 0.3,
        f64::from(position[1]) + f64::from(sweep[0][1]),
        f64::from(position[2]) + f64::from(sweep[0][2]) - 0.3,
    ];
    let upper = [
        f64::from(position[0]) + f64::from(sweep[1][0]) + 0.3,
        f64::from(position[1]) + f64::from(sweep[1][1]) + 1.8 + f64::from(step_height),
        f64::from(position[2]) + f64::from(sweep[1][2]) + 0.3,
    ];
    let mut count = 1u64;
    for axis in 0..3 {
        let min = checked_integer(lower[axis].floor() - 1.0)?;
        let max = checked_integer(upper[axis].floor() + 1.0)?;
        let length = i64::from(max) - i64::from(min) + 1;
        let dim = u32::try_from(length).map_err(|_| ClientError::Capacity)?;
        count = count
            .checked_mul(u64::from(dim))
            .ok_or(ClientError::Capacity)?;
    }
    if count == 0 || count > 4096 {
        return Err(ClientError::Capacity);
    }
    Ok(())
}

struct ClientCollisionWorld<'a> {
    cursor: WorldBlockCursor<'a>,
}

impl CollisionWorld for ClientCollisionWorld<'_> {
    type Error = ClientError;

    fn cell(&mut self, pos: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error> {
        let Some(block) = self.cursor.block_at(BlockPos::new(pos[0], pos[1], pos[2])) else {
            return Ok(CellBoxes::Unloaded);
        };
        let bounds = runtime_data::block_collision_box(block, || {
            let below_y = pos[1].checked_sub(1)?;
            self.cursor.block_at(BlockPos::new(pos[0], below_y, pos[2]))
        })?;
        Ok(match bounds {
            Some(bounds) => CellBoxes::One(bounds),
            None => CellBoxes::Empty,
        })
    }

    fn section_is_empty(&mut self, chunk: [i32; 2], section_y: i32) -> bool {
        self.cursor.section_is_empty(chunk, section_y)
    }
}

fn body_in_fluid(
    cursor: &mut WorldBlockCursor<'_>,
    position: [f32; 3],
) -> Result<bool, ClientError> {
    // Match float32 body bounds, excluding cells touched with zero volume.
    let lower = [position[0] - 0.3, position[1], position[2] - 0.3];
    let upper = [position[0] + 0.3, position[1] + 1.8, position[2] + 0.3];
    let mut minimum = [0; 3];
    let mut maximum = [0; 3];
    for axis in 0..3 {
        minimum[axis] = checked_integer(f64::from(lower[axis]).floor())?;
        let ceiling = checked_integer(f64::from(upper[axis]).ceil())?;
        maximum[axis] = (i64::from(ceiling) - 1).max(i64::from(minimum[axis])) as i32;
    }
    for y in minimum[1]..=maximum[1] {
        for x in minimum[0]..=maximum[0] {
            for z in minimum[2]..=maximum[2] {
                if cursor
                    .block_at(BlockPos::new(x, y, z))
                    .is_some_and(runtime_data::is_water)
                {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
