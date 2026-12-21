mod despawn;
mod spawn;
mod states;

pub use despawn::CompanionDespawn;
pub use spawn::{COMPANION_SPAWN_MAX_WIRE_BYTES, CompanionSpawn};
pub use states::{
    COMPANION_STATE_WIRE_BYTES, COMPANION_STATES_MAX_WIRE_BYTES, CompanionState, CompanionStates,
    MAX_COMPANION_STATES,
};
