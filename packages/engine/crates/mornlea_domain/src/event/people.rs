//! The remote-player and companion observations.
//!
//! These are the records an authoritative session publishes about the other
//! players and the companions one subscriber can see. A remote player appears
//! when it enters the subscriber's visibility, continues with a per-tick state
//! batch while it stays visible, and disappears when it leaves; a companion
//! follows the same three-shape life cycle. Both are visibility projections of
//! authority-side state, not mirrors of it.
//!
//! Every rule below is the Go `protocol` validator's rule for the same record,
//! so a record this crate admits is a record the protocol layer admits and the
//! other way around. Four Go wire rules deliberately stay out of this file.
//! The 7-record remote-player batch maximum and the 4-record companion batch
//! maximum are transport budgets the protocol layer applies; the domain bounds
//! only semantic work with the shared `MAX_SEMANTIC_BATCH_RECORDS` cap, then
//! requires a nonempty batch whose identities are strictly increasing.
//! The publish tick a record carries is the enclosing batch's tick, renamed
//! `server_tick` so the one name means the one concept across the crate. And
//! the flattened yaw and pitch are one already-validated `LookAngles` named
//! `look`, so no record carries a rotation the finiteness rule has not seen.
//!
//! The per-record rules differ by subject, and the difference is the Go one
//! rather than a symmetry: a remote-player record accepts either playable
//! dimension and any finite pitch, because a peer session is not the local
//! player and no vertical look bound is published for it, while a companion
//! record accepts the overworld alone and a pitch inside the inclusive
//! vertical look range.
//!
//! No record in this file carries a profile, a persona, mining progress or a
//! velocity. Those are authority-side quantities the Go publications drop:
//! `CompanionUpdate` keeps `velocity`, `ground` and `mining` for the
//! simulation, and the remote-player publication drops the survival,
//! inventory and mining fields the private player publication owns. A record
//! that grew one of them back would turn a visibility observation into a
//! second authority mirror.

use crate::identity::{CompanionId, DomainError, PlayerId};
use crate::text::{CompanionName, DisplayName};
use crate::values::{Dimension, FiniteVec3, LookAngles};

mod remote;
pub use remote::{
    RemotePlayerDespawn, RemotePlayerSpawn, RemotePlayerSpawnParts, RemotePlayerState,
    RemotePlayerStateParts, RemotePlayerStates, RemotePlayerStatesParts,
};
mod companion;
pub use companion::{
    CompanionDespawn, CompanionSpawn, CompanionSpawnParts, CompanionState, CompanionStateParts,
    CompanionStates, CompanionStatesParts,
};

/// Inclusive vertical look limit of a companion record, from the Go
/// `validCompanionPose` bound `math.Pi/2`.
///
/// The bound is inclusive at both ends, and it is a companion rule only: a
/// remote-player record publishes no pitch bound at all, so a pitch a
/// companion record refuses is publishable for a peer session.
const COMPANION_PITCH_LIMIT: f32 = core::f32::consts::FRAC_PI_2;

/// Reports whether one pitch is inside the inclusive companion vertical look
/// range.
///
/// The comparison is on the exact `f32` the wire carries, so the limit itself
/// is admitted and the next representable value above it is not.
fn companion_pitch_admits(pitch: f32) -> bool {
    (-COMPANION_PITCH_LIMIT..=COMPANION_PITCH_LIMIT).contains(&pitch)
}
