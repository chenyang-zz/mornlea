use crate::dimension::Dimension;
use crate::identity::{CompanionId, DomainError, PlayerId};
use crate::text::{CompanionName, DisplayName};
use crate::values::{FiniteVec3, LookAngles};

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

const COMPANION_PITCH_LIMIT: f32 = core::f32::consts::FRAC_PI_2;

fn companion_pitch_admits(pitch: f32) -> bool {
    (-COMPANION_PITCH_LIMIT..=COMPANION_PITCH_LIMIT).contains(&pitch)
}
