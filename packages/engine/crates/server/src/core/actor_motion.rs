use domain::{Dimension, LocomotionState, PlayerPose};
use engine::native::contracts::CollisionError;
use engine::native::contracts::collision::PLAYER_WIDTH;
use engine::native::contracts::physics::{
    MobMoveInput, MobMoveResult, MoveLocomotion, MovePose, PlayerMoveInput, PlayerMoveResult,
};
use engine::native::physics::{
    FluidImmersion, sample_fluid_immersion, step_mob_world, step_player_world,
};

use super::contracts::{ActorKey, ServerError};
use super::state::{AuthorityCollisionReader, AuthorityReadView};

pub(crate) const DEFAULT_BODY_HEIGHT: f32 = 1.8;

pub(crate) fn pose_to_engine(pose: PlayerPose) -> MovePose {
    match pose {
        PlayerPose::Standing => MovePose::Standing,
        PlayerPose::Crouching => MovePose::Crouching,
        PlayerPose::Swimming => MovePose::Swimming,
    }
}

pub(crate) fn pose_from_engine(pose: MovePose) -> PlayerPose {
    match pose {
        MovePose::Standing => PlayerPose::Standing,
        MovePose::Crouching => PlayerPose::Crouching,
        MovePose::Swimming => PlayerPose::Swimming,
    }
}

pub(crate) fn locomotion_to_engine(state: LocomotionState) -> MoveLocomotion {
    MoveLocomotion {
        pose: pose_to_engine(state.pose),
        sprinting: state.sprinting,
        swimming: state.swimming,
        local_crouching: state.local_crouching,
        was_touching_water: state.was_touching_water,
        horizontal_collision: state.horizontal_collision,
        previous_forward: state.previous_forward,
        previous_shift: state.previous_shift,
        no_jump_delay: state.no_jump_delay,
        sprint_trigger: state.sprint_trigger,
    }
}

pub(crate) fn locomotion_from_engine(state: MoveLocomotion) -> LocomotionState {
    LocomotionState {
        pose: pose_from_engine(state.pose),
        sprinting: state.sprinting,
        swimming: state.swimming,
        local_crouching: state.local_crouching,
        was_touching_water: state.was_touching_water,
        horizontal_collision: state.horizontal_collision,
        previous_forward: state.previous_forward,
        previous_shift: state.previous_shift,
        no_jump_delay: state.no_jump_delay,
        sprint_trigger: state.sprint_trigger,
    }
}

pub(crate) fn step_player(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    input: PlayerMoveInput,
) -> Result<PlayerMoveResult, ServerError> {
    let mut reader = AuthorityCollisionReader::new(view, dimension);
    step_player_world(&mut reader, &input).map_err(|err| match err {
        CollisionError::InvalidInput => ServerError::InvalidInput { field: "actor" },
        CollisionError::World(never) => match never {},
    })
}

pub(crate) fn step_mob(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    input: MobMoveInput,
) -> Result<MobMoveResult, ServerError> {
    let mut reader = AuthorityCollisionReader::new(view, dimension);
    step_mob_world(&mut reader, &input).map_err(|err| match err {
        CollisionError::InvalidInput => ServerError::InvalidInput { field: "actor" },
        CollisionError::World(never) => match never {},
    })
}

pub(crate) fn submersion_state(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
    height: f32,
    eye_height: f32,
) -> Result<FluidImmersion, ServerError> {
    let mut reader = AuthorityCollisionReader::new(view, dimension);
    sample_fluid_immersion(
        &mut reader,
        position,
        PLAYER_WIDTH,
        f64::from(height),
        f64::from(eye_height),
        false,
    )
    .map_err(|err| match err {
        CollisionError::InvalidInput => ServerError::InvalidInput { field: "actor" },
        CollisionError::World(never) => match never {},
    })
}

pub(crate) fn actor_eye_height(
    view: &AuthorityReadView<'_>,
    actor: ActorKey,
    standing_eye: f32,
) -> f32 {
    if matches!(actor, ActorKey::Player(_))
        && let Some(runtime) = view.runtime(actor)
    {
        return runtime.locomotion.pose.eye_height(standing_eye);
    }
    standing_eye
}

pub(crate) fn actor_body_height(view: &AuthorityReadView<'_>, actor: ActorKey) -> f32 {
    if matches!(actor, ActorKey::Player(_))
        && let Some(runtime) = view.runtime(actor)
    {
        return runtime.locomotion.pose.height();
    }
    DEFAULT_BODY_HEIGHT
}

pub(crate) fn checked_floor(value: f32) -> Result<i32, ServerError> {
    let floored = f64::from(value).floor();
    if !floored.is_finite() || !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&floored) {
        return Err(ServerError::InvalidInput { field: "actor" });
    }
    Ok(floored as i32)
}

pub(crate) fn normalize_yaw(yaw: f32) -> f32 {
    let mut normalized = (f64::from(yaw) + std::f64::consts::PI) % (2.0 * std::f64::consts::PI);
    if normalized < 0.0 {
        normalized += 2.0 * std::f64::consts::PI;
    }
    (normalized - std::f64::consts::PI) as f32
}
