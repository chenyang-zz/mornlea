mod despawn;
mod id;
mod spawn;
mod state;

pub use despawn::{HOSTILE_DESPAWN_WIRE_BYTES, HostileDespawn, MAX_HOSTILE_RECORDS};
pub use id::{HOSTILE_ID_WIRE_BYTES, HostileId};
pub use spawn::{
    HOSTILE_KIND_BONE_THROWER, HOSTILE_KIND_CREEPER, HOSTILE_KIND_NIGHTWALKER,
    HOSTILE_SPAWN_MAX_RECORDS, HOSTILE_SPAWN_WIRE_BYTES, HostileSpawn, HostileSpawnRecord,
};
pub use state::{
    HOSTILE_STATE_MAX_RECORDS, HOSTILE_STATE_WIRE_BYTES, HostileState, HostileStateRecord,
};
