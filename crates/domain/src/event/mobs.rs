use super::player::MAX_HEALTH;
use crate::dimension::Dimension;
use crate::identity::{DomainError, HostileId, PassiveId};
use crate::values::FiniteVec3;

mod hostile;
pub use hostile::{
    HostileDespawn, HostileDespawnParts, HostileSpawn, HostileSpawnParts, HostileSpawnRecord,
    HostileSpawnRecordParts, HostileState, HostileStateParts, HostileStateRecord,
    HostileStateRecordParts,
};
mod passive;
pub use passive::{
    PassiveDespawn, PassiveDespawnParts, PassiveDespawnRecord, PassiveSpawn, PassiveSpawnParts,
    PassiveSpawnRecord, PassiveSpawnRecordParts, PassiveState, PassiveStateParts,
    PassiveStateRecord, PassiveStateRecordParts,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostileKind {
    Nightwalker,
    BoneThrower,
    Creeper,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PassiveKind {
    Cow,
    Chicken,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PassiveDespawnReason {
    Vanished,
    Died,
}
