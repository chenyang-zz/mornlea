mod despawn;
mod id;
mod spawn;
mod state;

pub use despawn::{
    MAX_PASSIVE_RECORDS, PASSIVE_DESPAWN_DIED, PASSIVE_DESPAWN_MAX_WIRE_BYTES,
    PASSIVE_DESPAWN_VANISHED, PASSIVE_DESPAWN_WIRE_BYTES, PassiveDespawn, PassiveDespawnRecord,
};
pub use id::{PASSIVE_ID_WIRE_BYTES, PassiveId};
pub use spawn::{
    MAX_PASSIVE_SPAWN_RECORDS, PASSIVE_KIND_CHICKEN, PASSIVE_KIND_COW,
    PASSIVE_SPAWN_MAX_WIRE_BYTES, PASSIVE_SPAWN_WIRE_BYTES, PassiveSpawn, PassiveSpawnRecord,
};
pub use state::{
    MAX_PASSIVE_STATE_RECORDS, PASSIVE_STATE_MAX_WIRE_BYTES, PASSIVE_STATE_WIRE_BYTES,
    PassiveState, PassiveStateRecord,
};
