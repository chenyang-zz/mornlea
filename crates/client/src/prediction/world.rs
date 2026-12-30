use super::*;
use crate::runtime_data;
use crate::session::WorldBlockCursor;
use engine::native::contracts::collision::{CellBoxes, CollisionError, CollisionWorld};
use engine::native::contracts::physics::{FluidCellInfo, MovementWorld, PlayerMoveResult};

fn pose_to_engine(pose: PlayerPose) -> MovePose {
    match pose {
        PlayerPose::Standing => MovePose::Standing,
        PlayerPose::Crouching => MovePose::Crouching,
        PlayerPose::Swimming => MovePose::Swimming,
    }
}

fn pose_from_engine(pose: MovePose) -> PlayerPose {
    match pose {
        MovePose::Standing => PlayerPose::Standing,
        MovePose::Crouching => PlayerPose::Crouching,
        MovePose::Swimming => PlayerPose::Swimming,
    }
}

pub(super) fn locomotion_to_engine(state: LocomotionState) -> MoveLocomotion {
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

pub(super) fn locomotion_from_engine(state: MoveLocomotion) -> LocomotionState {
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

pub(super) struct StepInput {
    pub(super) state: PhysicsState,
    pub(super) locomotion: LocomotionState,
    pub(super) fall_distance: f32,
    pub(super) hunger: u8,
    pub(super) bow_drawing: bool,
}

#[derive(Clone, Copy)]
pub(super) struct BorrowedEnvironment<'a> {
    world: &'a WorldConfirmed,
    dimension: Dimension,
}

impl<'a> BorrowedEnvironment<'a> {
    pub(super) fn new(world: &'a WorldConfirmed, dimension: Dimension) -> Self {
        Self { world, dimension }
    }

    pub(super) fn step(
        self,
        step: StepInput,
        control: &PlayerControl,
    ) -> Result<(PlayerMoveResult, LocomotionState, f32), ClientError> {
        let mut movement_world = ClientMovementWorld {
            cursor: self.world.block_cursor(self.dimension),
        };
        let fall_distance = if step.state.on_ground {
            0.0
        } else {
            step.fall_distance.max(0.0)
        };
        let input = PlayerMoveInput {
            state: step.state,
            locomotion: locomotion_to_engine(step.locomotion),
            move_x: control.movement().move_x,
            move_z: control.movement().move_z,
            jump: control.movement().jump,
            sprint_key: control.actions().sprinting,
            sneak_key: control.actions().sneaking,
            slow_item: control.actions().eating || step.bow_drawing,
            yaw: control.look().yaw(),
            pitch: control.look().pitch(),
            hunger: step.hunger,
            standing_eye_height: DEFAULT_EYE_HEIGHT,
            fall_distance,
            tuning: PhysicsTuning::HORIZON_DEFAULT,
        };
        let result =
            step_player_world(&mut movement_world, &input).map_err(|error| match error {
                CollisionError::InvalidInput => ClientError::InvalidInput,
                CollisionError::World(client_error) => client_error,
            })?;
        let next_locomotion = locomotion_from_engine(result.locomotion);
        let next_fall_distance = if result.on_climbable {
            0.0
        } else {
            domain::survival::advance_fall_distance(
                step.fall_distance,
                result.state.position[1] - step.state.position[1],
                result.state.on_ground,
                result.body_in_fluid,
            )
            .0
        };
        Ok((result, next_locomotion, next_fall_distance))
    }

    fn fluid_immersion(
        self,
        position: [f32; 3],
        pose: PlayerPose,
    ) -> Result<engine::native::physics::FluidImmersion, ClientError> {
        let mut movement_world = ClientMovementWorld {
            cursor: self.world.block_cursor(self.dimension),
        };
        let move_pose = pose_to_engine(pose);
        engine::native::physics::sample_fluid_immersion(
            &mut movement_world,
            position,
            f64::from(move_pose.width()),
            f64::from(move_pose.height()),
            f64::from(move_pose.eye_height(DEFAULT_EYE_HEIGHT)),
            false,
        )
        .map_err(|error| match error {
            CollisionError::InvalidInput => ClientError::InvalidInput,
            CollisionError::World(client_error) => client_error,
        })
    }

    pub(super) fn body_in_fluid(
        self,
        position: [f32; 3],
        pose: PlayerPose,
    ) -> Result<bool, ClientError> {
        Ok(self.fluid_immersion(position, pose)?.in_water)
    }

    pub(super) fn eye_in_water(
        self,
        position: [f32; 3],
        pose: PlayerPose,
    ) -> Result<bool, ClientError> {
        Ok(self.fluid_immersion(position, pose)?.eye_in_water)
    }

    pub(super) fn target(
        self,
        origin: [f32; 3],
        look: LookAngles,
        revision: ConfirmedRevision,
    ) -> Result<Option<RayTarget>, ClientError> {
        ray_target_world(
            origin,
            look,
            revision,
            self.world.block_cursor(self.dimension),
        )
    }

    pub(super) fn block(self, position: BlockPos) -> Option<u16> {
        self.world.block_at(self.dimension, position)
    }
}

struct ClientMovementWorld<'a> {
    cursor: WorldBlockCursor<'a>,
}

impl CollisionWorld for ClientMovementWorld<'_> {
    type Error = ClientError;

    fn cell(&mut self, pos: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error> {
        let Some(block) = self.cursor.block_at(BlockPos::new(pos[0], pos[1], pos[2])) else {
            return Ok(CellBoxes::Unloaded);
        };
        runtime_data::block_collision_boxes(block)
    }

    fn section_is_empty(&mut self, chunk: [i32; 2], section_y: i32) -> bool {
        self.cursor.section_is_empty(chunk, section_y)
    }
}

impl MovementWorld for ClientMovementWorld<'_> {
    fn fluid_cell(&mut self, pos: [i32; 3]) -> Result<Option<FluidCellInfo>, Self::Error> {
        let Some(block) = self.cursor.block_at(BlockPos::new(pos[0], pos[1], pos[2])) else {
            return Ok(None);
        };
        let above_is_water = block == ::world::WATER_FALLING_BLOCK
            && pos[1]
                .checked_add(1)
                .and_then(|y| self.cursor.block_at(BlockPos::new(pos[0], y, pos[2])))
                .is_some_and(::world::is_water);
        Ok(Some(::world::water_cell_info(block, above_is_water)))
    }

    fn section_has_fluid(&mut self, chunk: [i32; 2], section_y: i32) -> bool {
        self.cursor.section_has_fluid(chunk, section_y)
    }

    fn is_thick_snow(&mut self, pos: [i32; 3]) -> Result<bool, Self::Error> {
        Ok(self
            .cursor
            .block_at(BlockPos::new(pos[0], pos[1], pos[2]))
            .is_some_and(::world::is_thick_snow))
    }

    fn is_climbable(&mut self, pos: [i32; 3]) -> Result<bool, Self::Error> {
        let Some(block) = self.cursor.block_at(BlockPos::new(pos[0], pos[1], pos[2])) else {
            return Ok(false);
        };
        let below = pos[1]
            .checked_sub(1)
            .and_then(|y| self.cursor.block_at(BlockPos::new(pos[0], y, pos[2])))
            .unwrap_or(0);
        Ok(::world::is_climbable_at(block, below))
    }
}
