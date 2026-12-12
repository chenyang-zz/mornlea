//! Authority reads staged blocks only after bounding the integrated sweep.

use domain::{BlockPos, Dimension};
use engine::native::contracts::{
    CollisionCell, CollisionGrid, PhysicsControls, PhysicsResult, PhysicsState, PhysicsTuning,
};
use engine::native::physics::PreparedMotion;

use super::contracts::ServerError;
use super::state::AuthorityReadView;

const HALF_WIDTH: f32 = 0.3;
const PLAYER_HEIGHT: f32 = 1.8;
const COLLISION_EPSILON: f32 = 1e-5;
const GROUND_PROBE: f32 = 1e-4;
const PRISM_MAX_CELLS: u64 = 4096;

pub(crate) enum Body {
    Player,
    Passive,
    Hostile,
    Companion,
}

impl Body {
    pub(crate) fn advance(
        self,
        view: &AuthorityReadView<'_>,
        dimension: Dimension,
        state: PhysicsState,
        controls: PhysicsControls,
        tuning: PhysicsTuning,
    ) -> Result<PhysicsResult, ServerError> {
        let tuning = super::actor_snow::apply_snow_slowdown(
            view,
            dimension,
            state.position,
            state.on_ground,
            [controls.move_x, controls.move_z],
            tuning,
        )?;
        let invariant = match self {
            Self::Player => "player motion step",
            Self::Passive => "passive motion step",
            Self::Hostile => "hostile motion step",
            Self::Companion => "companion motion step",
        };
        let failure = |_| ServerError::Internal { invariant };
        let motion = PreparedMotion::try_new(state, controls, tuning).map_err(failure)?;
        let sweep = motion.sweep();
        let (origin, dimensions) = step_prism(
            state.position,
            sweep.minimum,
            sweep.maximum,
            tuning.step_height,
        )?;
        let cells = prism_cells(view, dimension, origin, dimensions)?;
        let grid = CollisionGrid::try_new(origin, dimensions, &cells).map_err(|_| match self {
            Self::Player | Self::Passive => ServerError::InvalidInput { field: "actor" },
            Self::Hostile => ServerError::Internal {
                invariant: "hostile motion grid",
            },
            Self::Companion => ServerError::Internal {
                invariant: "companion motion grid",
            },
        })?;
        motion.resolve(grid).map_err(failure)
    }
}

pub(crate) fn collision_cell(block: u16) -> Result<CollisionCell, ServerError> {
    world::collision_cell(block).map_err(|_| ServerError::Internal {
        invariant: "player motion grid",
    })
}

pub(crate) fn submersion_flags(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
    eye_height: f32,
) -> Result<(bool, bool), ServerError> {
    let eye_in_fluid = is_fluid_at(
        view,
        dimension,
        BlockPos::new(
            checked_floor(position[0])?,
            checked_floor(position[1] + eye_height)?,
            checked_floor(position[2])?,
        ),
    );
    Ok((submersion_body(view, dimension, position)?, eye_in_fluid))
}

pub(crate) fn submersion_body(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> Result<bool, ServerError> {
    let minimum = [
        checked_floor(position[0] - HALF_WIDTH)?,
        checked_floor(position[1])?,
        checked_floor(position[2] - HALF_WIDTH)?,
    ];
    let maximum = [
        fluid_upper(position[0] + HALF_WIDTH, minimum[0])?,
        fluid_upper(position[1] + PLAYER_HEIGHT, minimum[1])?,
        fluid_upper(position[2] + HALF_WIDTH, minimum[2])?,
    ];
    for y in minimum[1]..=maximum[1] {
        for x in minimum[0]..=maximum[0] {
            for z in minimum[2]..=maximum[2] {
                if is_fluid_at(view, dimension, BlockPos::new(x, y, z)) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

fn is_fluid_at(view: &AuthorityReadView<'_>, dimension: Dimension, pos: BlockPos) -> bool {
    view.observation(dimension, pos)
        .is_some_and(|observed| (27..=34).contains(&observed.block))
}

fn fluid_upper(maximum: f32, lower: i32) -> Result<i32, ServerError> {
    Ok(checked_ceil(maximum)?
        .checked_sub(1)
        .ok_or(ServerError::InvalidInput { field: "actor" })?
        .max(lower))
}

pub(crate) fn checked_floor(value: f32) -> Result<i32, ServerError> {
    let floored = f64::from(value).floor();
    if !floored.is_finite() || !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&floored) {
        return Err(ServerError::InvalidInput { field: "actor" });
    }
    Ok(floored as i32)
}

fn checked_ceil(value: f32) -> Result<i32, ServerError> {
    let ceiling = f64::from(value).ceil();
    if !ceiling.is_finite() || !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&ceiling) {
        return Err(ServerError::InvalidInput { field: "actor" });
    }
    Ok(ceiling as i32)
}

fn step_prism(
    position: [f32; 3],
    sweep_min: [f32; 3],
    sweep_max: [f32; 3],
    step_height: f32,
) -> Result<([i32; 3], [u32; 3]), ServerError> {
    let minimum = [
        position[0] + sweep_min[0] - HALF_WIDTH - COLLISION_EPSILON,
        position[1] + 0.0f32.min(sweep_min[1]).min(step_height) - GROUND_PROBE - COLLISION_EPSILON,
        position[2] + sweep_min[2] - HALF_WIDTH - COLLISION_EPSILON,
    ];
    let maximum = [
        position[0] + sweep_max[0] + HALF_WIDTH + COLLISION_EPSILON,
        position[1] + 0.0f32.max(sweep_max[1]).max(step_height) + PLAYER_HEIGHT + COLLISION_EPSILON,
        position[2] + sweep_max[2] + HALF_WIDTH + COLLISION_EPSILON,
    ];
    let origin = [
        checked_floor(minimum[0])?,
        checked_floor(minimum[1])?,
        checked_floor(minimum[2])?,
    ];
    let end = [
        checked_floor(maximum[0])?,
        checked_floor(maximum[1])?,
        checked_floor(maximum[2])?,
    ];
    let mut dimensions = [0u32; 3];
    let mut cells: u64 = 1;
    for axis in 0..3 {
        let span = i64::from(end[axis]) - i64::from(origin[axis]) + 1;
        if span <= 0 || span > u64::from(u32::MAX) as i64 {
            return Err(ServerError::InvalidInput { field: "actor" });
        }
        if i64::from(origin[axis]) + span - 1 > i64::from(i32::MAX) {
            return Err(ServerError::InvalidInput { field: "actor" });
        }
        dimensions[axis] = span as u32;
        cells *= span as u64;
        if cells > PRISM_MAX_CELLS {
            return Err(ServerError::InvalidInput { field: "actor" });
        }
    }
    Ok((origin, dimensions))
}

fn prism_cells(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [i32; 3],
    dimensions: [u32; 3],
) -> Result<Vec<CollisionCell>, ServerError> {
    let total = u64::from(dimensions[0]) * u64::from(dimensions[1]) * u64::from(dimensions[2]);
    let mut cells = Vec::new();
    cells
        .try_reserve_exact(total as usize)
        .map_err(|_| ServerError::InvalidInput { field: "actor" })?;
    for y in 0..dimensions[1] {
        for x in 0..dimensions[0] {
            for z in 0..dimensions[2] {
                let pos = BlockPos::new(
                    origin[0] + x as i32,
                    origin[1] + y as i32,
                    origin[2] + z as i32,
                );
                match view.live_collision_block(dimension, pos) {
                    None => cells.push(CollisionCell::default()),
                    Some(block) => cells.push(collision_cell(block)?),
                }
            }
        }
    }
    Ok(cells)
}
