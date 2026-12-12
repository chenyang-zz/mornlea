//! The hostile and passive mob observations.
//!
//! These are the visibility-derived publications an authoritative session
//! sends about the mobs a subscriber can see: a spawn batch when mobs enter
//! the subscribed chunks, a per-tick state batch while they stay visible, and
//! a despawn batch when they leave or die. Both families are projections of
//! authority-side state, not mirrors of it, and the record shapes are the Go
//! `protocol` mob packets, so every rule below is the Go validator's rule for
//! the same record: a record this crate admits is a record the protocol
//! layer admits and the other way around.
//!
//! Two kinds of wire rule deliberately stay out of this file. The packet
//! record maxima — 64 records for each of the hostile and passive batches —
//! are transport budgets the protocol layer applies when it splits a batch
//! for a frame, so the domain bounds semantic work with the shared
//! `MAX_SEMANTIC_BATCH_RECORDS` cap and then requires only a nonempty batch
//! whose identities are strictly increasing. And the raw kind, grazing and
//! despawn-reason bytes belong to the evidence and protocol adapters: the
//! domain stores the closed `HostileKind` and `PassiveDespawnReason` enums
//! and a `bool`, and no type here exposes an enum number.
//!
//! A state record carries no dimension because a dimension change always
//! goes through a despawn/spawn pair, so the mirror keeps the body by
//! identity alone. A hostile despawn carries no reason: the Go packet
//! publishes identity removal only, while the passive despawn publishes the
//! closed vanished/died pair.
//!
//! No record carries cooldown, target, path, AI or capacity state. Those are
//! authority-side simulation quantities the mob publications never put on
//! the wire, and a record that grew one back would turn a visibility
//! observation into a second authority mirror.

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
