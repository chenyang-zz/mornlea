use crate::event::player::MAX_HEALTH;
use crate::identity::DomainError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandRejection {
    sequence: u64,
    reason: RejectReason,
}

impl CommandRejection {
    /// Accepts a zero sequence (used by out-of-tick `/warp` rejections).
    pub fn new(sequence: u64, reason: RejectReason) -> Self {
        Self { sequence, reason }
    }

    pub fn sequence(self) -> u64 {
        self.sequence
    }

    pub fn reason(self) -> RejectReason {
        self.reason
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlacementSuccess {
    sequence: u64,
}

impl PlacementSuccess {
    /// Accepts a zero sequence.
    pub fn new(sequence: u64) -> Self {
        Self { sequence }
    }

    pub fn sequence(self) -> u64 {
        self.sequence
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CombatHit {
    server_tick: u64,
    damage: u8,
    target: CombatTarget,
}

impl CombatHit {
    /// Rejects a zero server tick or damage outside `1..=MAX_HEALTH`.
    pub fn try_new(
        server_tick: u64,
        damage: u8,
        target: CombatTarget,
    ) -> Result<Self, DomainError> {
        if server_tick == 0 {
            return Err(DomainError::InvalidCombatHit);
        }
        if damage == 0 || damage > MAX_HEALTH {
            return Err(DomainError::InvalidCombatHit);
        }
        Ok(Self {
            server_tick,
            damage,
            target,
        })
    }

    pub fn server_tick(self) -> u64 {
        self.server_tick
    }

    pub fn damage(self) -> u8 {
        self.damage
    }

    pub fn target(self) -> CombatTarget {
        self.target
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CombatTarget {
    Player,
    Hostile,
    Passive,
}

impl CombatTarget {
    /// Decodes a raw wire target ID (`1..=3`).
    pub fn try_new(id: u8) -> Result<Self, DomainError> {
        match id {
            1 => Ok(Self::Player),
            2 => Ok(Self::Hostile),
            3 => Ok(Self::Passive),
            _ => Err(DomainError::InvalidCombatTarget),
        }
    }

    /// Returns the stable wire ID for this target kind.
    pub fn wire_id(self) -> u8 {
        match self {
            Self::Player => 1,
            Self::Hostile => 2,
            Self::Passive => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RejectReason {
    InvalidRay,
    NoTarget,
    ChunkNotReady,
    ProtectedBlock,
    InvalidBlock,
    Occupied,
    InvalidInput,
    PlayerNotReady,
    InvalidSlot,
    HotbarFull,
    DropCapacity,
    ContainerCapacity,
    NotFluidSource,
    BucketMismatch,
    NotArmor,
}

impl RejectReason {
    /// Returns the stable wire ID (`1..=15`) for this rejection reason.
    pub fn wire_id(self) -> u8 {
        match self {
            Self::InvalidRay => 1,
            Self::NoTarget => 2,
            Self::ChunkNotReady => 3,
            Self::ProtectedBlock => 4,
            Self::InvalidBlock => 5,
            Self::Occupied => 6,
            Self::InvalidInput => 7,
            Self::PlayerNotReady => 8,
            Self::InvalidSlot => 9,
            Self::HotbarFull => 10,
            Self::DropCapacity => 11,
            Self::ContainerCapacity => 12,
            Self::NotFluidSource => 13,
            Self::BucketMismatch => 14,
            Self::NotArmor => 15,
        }
    }
}
