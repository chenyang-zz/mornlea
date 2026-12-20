//! Authority advances actors directly against chunk-cached world collision reads.

use domain::{BlockPos, Dimension};
use engine::native::contracts::{
    CollisionError, PhysicsControls, PhysicsResult, PhysicsState, PhysicsTuning,
};
use engine::native::physics::PreparedMotion;

use super::contracts::ServerError;
use super::state::{AuthorityCollisionReader, AuthorityReadView};

const HALF_WIDTH: f32 = 0.3;
const PLAYER_HEIGHT: f32 = 1.8;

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
        let mut reader = AuthorityCollisionReader::new(view, dimension);
        motion.resolve_world(&mut reader).map_err(|err| match err {
            CollisionError::InvalidInput => ServerError::InvalidInput { field: "actor" },
            CollisionError::World(never) => match never {},
        })
    }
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
