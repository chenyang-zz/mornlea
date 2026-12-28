use super::collision::{
    CROUCH_HEIGHT, CollisionError, CollisionWorld, PLAYER_HEIGHT, PLAYER_WIDTH, SWIM_HEIGHT,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsState {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub on_ground: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsTuning {
    pub fixed_delta_seconds: f32,
    pub step_height: f32,
    pub walk_speed: f32,
    pub jump_speed: f32,
    pub gravity: f32,
    pub fluid_horizontal_drag: f32,
    pub sprint_speed_multiplier: f32,
    pub sneak_speed_multiplier: f32,
}

impl PhysicsTuning {
    pub const HORIZON_DEFAULT: Self = Self {
        fixed_delta_seconds: 0.05,
        step_height: 0.6,
        walk_speed: 4.3,
        jump_speed: 8.4,
        gravity: 32.0,
        fluid_horizontal_drag: 0.8,
        sprint_speed_multiplier: 1.3,
        sneak_speed_multiplier: 0.3,
    };

    pub fn is_finite(self) -> bool {
        [
            self.fixed_delta_seconds,
            self.step_height,
            self.walk_speed,
            self.jump_speed,
            self.gravity,
            self.fluid_horizontal_drag,
            self.sprint_speed_multiplier,
            self.sneak_speed_multiplier,
        ]
        .into_iter()
        .all(f32::is_finite)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MovePose {
    #[default]
    Standing,
    Crouching,
    Swimming,
}

impl MovePose {
    pub const fn width(self) -> f32 {
        PLAYER_WIDTH as f32
    }

    pub const fn height(self) -> f32 {
        match self {
            Self::Standing => PLAYER_HEIGHT as f32,
            Self::Crouching => CROUCH_HEIGHT as f32,
            Self::Swimming => SWIM_HEIGHT as f32,
        }
    }

    pub const fn eye_height(self, standing_eye: f32) -> f32 {
        match self {
            Self::Standing => standing_eye,
            Self::Crouching => 1.27,
            Self::Swimming => 0.4,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MoveLocomotion {
    pub pose: MovePose,
    pub sprinting: bool,
    pub swimming: bool,
    pub local_crouching: bool,
    pub was_touching_water: bool,
    pub horizontal_collision: bool,
    pub previous_forward: bool,
    pub previous_shift: bool,
    pub no_jump_delay: u8,
    pub sprint_trigger: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FluidCellInfo {
    pub is_water: bool,
    pub is_source: bool,
    pub is_falling: bool,
    pub own_height: f32,
    pub blocks_flow: bool,
    pub sturdy_down: bool,
    pub solid_wall: bool,
}

impl FluidCellInfo {
    pub const AIR: Self = Self {
        is_water: false,
        is_source: false,
        is_falling: false,
        own_height: 0.0,
        blocks_flow: false,
        sturdy_down: false,
        solid_wall: false,
    };
}

pub trait MovementWorld: CollisionWorld {
    /// Returns `None` when `pos` lies in an unloaded chunk.
    fn fluid_cell(&mut self, pos: [i32; 3]) -> Result<Option<FluidCellInfo>, Self::Error>;

    fn section_has_fluid(&mut self, _chunk: [i32; 2], _section_y: i32) -> bool {
        true
    }

    fn is_thick_snow(&mut self, pos: [i32; 3]) -> Result<bool, Self::Error>;

    /// Reports whether an entity whose feet occupy `pos` can climb there (ladders,
    /// or open trapdoors directly above a matching ladder).
    fn is_climbable(&mut self, _pos: [i32; 3]) -> Result<bool, Self::Error> {
        Ok(false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerMoveInput {
    pub state: PhysicsState,
    pub locomotion: MoveLocomotion,
    pub move_x: i8,
    pub move_z: i8,
    pub jump: bool,
    pub sprint_key: bool,
    pub sneak_key: bool,
    pub slow_item: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub hunger: u8,
    pub standing_eye_height: f32,
    pub fall_distance: f32,
    pub tuning: PhysicsTuning,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerMoveResult {
    pub state: PhysicsState,
    pub locomotion: MoveLocomotion,
    pub body_in_fluid: bool,
    pub eye_in_fluid: bool,
    pub on_climbable: bool,
    pub clipped: [bool; 3],
    pub used_step: bool,
    pub hit_unknown: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobMoveInput {
    pub state: PhysicsState,
    pub move_x: i8,
    pub move_z: i8,
    pub jump: bool,
    pub yaw: f32,
    pub tuning: PhysicsTuning,
    pub eye_height: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobMoveResult {
    pub state: PhysicsState,
    pub body_in_fluid: bool,
    pub eye_in_fluid: bool,
    pub clipped: [bool; 3],
    pub used_step: bool,
    pub hit_unknown: bool,
}

pub type MovementError<E> = CollisionError<E>;
