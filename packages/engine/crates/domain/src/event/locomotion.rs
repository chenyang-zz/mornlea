use crate::identity::DomainError;

pub const MAX_NO_JUMP_DELAY: u8 = 10;
pub const MAX_SPRINT_TRIGGER: u8 = 7;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PlayerPose {
    #[default]
    Standing,
    Crouching,
    Swimming,
}

impl PlayerPose {
    pub const fn wire_id(self) -> u8 {
        match self {
            Self::Standing => 0,
            Self::Crouching => 1,
            Self::Swimming => 2,
        }
    }

    pub fn try_from_wire_id(id: u8) -> Result<Self, DomainError> {
        match id {
            0 => Ok(Self::Standing),
            1 => Ok(Self::Crouching),
            2 => Ok(Self::Swimming),
            _ => Err(DomainError::InvalidLocomotionState),
        }
    }

    pub const fn width(self) -> f32 {
        0.6
    }

    pub const fn height(self) -> f32 {
        match self {
            Self::Standing => 1.8,
            Self::Crouching => 1.5,
            Self::Swimming => 0.6,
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
pub struct LocomotionState {
    pub pose: PlayerPose,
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LocomotionStateParts {
    pub pose: PlayerPose,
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

impl LocomotionState {
    pub fn try_new(parts: LocomotionStateParts) -> Result<Self, DomainError> {
        if parts.no_jump_delay > MAX_NO_JUMP_DELAY || parts.sprint_trigger > MAX_SPRINT_TRIGGER {
            return Err(DomainError::InvalidLocomotionState);
        }
        Ok(Self {
            pose: parts.pose,
            sprinting: parts.sprinting,
            swimming: parts.swimming,
            local_crouching: parts.local_crouching,
            was_touching_water: parts.was_touching_water,
            horizontal_collision: parts.horizontal_collision,
            previous_forward: parts.previous_forward,
            previous_shift: parts.previous_shift,
            no_jump_delay: parts.no_jump_delay,
            sprint_trigger: parts.sprint_trigger,
        })
    }

    pub const fn flags_byte(self) -> u8 {
        (self.sprinting as u8)
            | ((self.swimming as u8) << 1)
            | ((self.local_crouching as u8) << 2)
            | ((self.was_touching_water as u8) << 3)
            | ((self.horizontal_collision as u8) << 4)
            | ((self.previous_forward as u8) << 5)
            | ((self.previous_shift as u8) << 6)
    }

    pub fn from_wire(
        pose: u8,
        flags: u8,
        no_jump_delay: u8,
        sprint_trigger: u8,
    ) -> Result<Self, DomainError> {
        if flags & 0x80 != 0 {
            return Err(DomainError::InvalidLocomotionState);
        }
        let pose = PlayerPose::try_from_wire_id(pose)?;
        Self::try_new(LocomotionStateParts {
            pose,
            sprinting: flags & (1 << 0) != 0,
            swimming: flags & (1 << 1) != 0,
            local_crouching: flags & (1 << 2) != 0,
            was_touching_water: flags & (1 << 3) != 0,
            horizontal_collision: flags & (1 << 4) != 0,
            previous_forward: flags & (1 << 5) != 0,
            previous_shift: flags & (1 << 6) != 0,
            no_jump_delay,
            sprint_trigger,
        })
    }
}
