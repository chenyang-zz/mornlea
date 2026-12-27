mod despawn;
mod id;
mod spawn;
mod state;

pub use despawn::{
    MAX_PROJECTILE_RECORDS, PROJECTILE_DESPAWN_MAX_WIRE_BYTES, PROJECTILE_DESPAWN_WIRE_BYTES,
    ProjectileDespawn,
};
pub use id::{PROJECTILE_ID_WIRE_BYTES, ProjectileId};
pub use spawn::{
    PROJECTILE_KIND_ARROW, PROJECTILE_KIND_SHARD, PROJECTILE_SPAWN_MAX_WIRE_BYTES,
    PROJECTILE_SPAWN_WIRE_BYTES, ProjectileSpawn, ProjectileSpawnRecord,
};
pub use state::{
    PROJECTILE_STATE_MAX_WIRE_BYTES, PROJECTILE_STATE_WIRE_BYTES, ProjectileState,
    ProjectileStateRecord,
};
