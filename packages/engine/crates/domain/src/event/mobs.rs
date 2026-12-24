use super::player::MAX_HEALTH;
use crate::identity::{DomainError, HostileId, PassiveId};
use crate::values::{Dimension, FiniteVec3};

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

/// Closed hostile kind set, mirroring the Go kind byte values {0, 1}.
///
/// The mapping from the wire number to the variant belongs to the evidence
/// and protocol adapters; the domain never exposes the number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostileKind {
    Nightwalker,
    BoneThrower,
}

/// Closed passive despawn reason set, mirroring the Go reason byte values
/// {0, 1}.
///
/// The mapping from the wire number to the variant belongs to the evidence
/// and protocol adapters; the domain never exposes the number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PassiveDespawnReason {
    Vanished,
    Died,
}
