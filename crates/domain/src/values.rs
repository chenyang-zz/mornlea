use crate::identity::DomainError;

/// World dimension (`0` overworld, `1` depths).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Dimension(u8);

impl Dimension {
    pub const OVERWORLD: Self = Self(0);
    pub const DEPTHS: Self = Self(1);

    pub fn new(id: u8) -> Result<Self, DomainError> {
        match id {
            0 | 1 => Ok(Self(id)),
            _ => Err(DomainError::InvalidDimension),
        }
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// Selected hotbar index in `0..COUNT`.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct HotbarSlot(u8);

impl HotbarSlot {
    pub const COUNT: u8 = 9;

    pub fn new(slot: u8) -> Result<Self, DomainError> {
        if slot >= Self::COUNT {
            return Err(DomainError::InvalidHotbarSlot);
        }
        Ok(Self(slot))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// Finite 3-component vector stored with exact IEEE-754 bits preserved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FiniteVec3([f32; 3]);

impl FiniteVec3 {
    pub fn try_new(components: [f32; 3]) -> Result<Self, DomainError> {
        if !components.iter().all(|component| component.is_finite()) {
            return Err(DomainError::NonFiniteValue);
        }
        Ok(Self(components))
    }

    pub fn get(self) -> [f32; 3] {
        self.0
    }
}

/// Finite look angles stored with exact IEEE-754 bits preserved (no clamping or wrapping).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookAngles {
    yaw: f32,
    pitch: f32,
}

impl LookAngles {
    pub fn try_new(yaw: f32, pitch: f32) -> Result<Self, DomainError> {
        if !yaw.is_finite() || !pitch.is_finite() {
            return Err(DomainError::NonFiniteRotation);
        }
        Ok(Self { yaw, pitch })
    }

    pub fn yaw(self) -> f32 {
        self.yaw
    }

    pub fn pitch(self) -> f32 {
        self.pitch
    }
}
