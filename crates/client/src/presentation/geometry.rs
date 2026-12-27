use domain::DropId;

use crate::contracts::ClientError;
use protocol::MAX_CHUNK_BLOCK_INDEX;

/// Resolves one drop's chunk-local block index into the exact finite world
/// position, preserving the drop's raw dimension instead of normalizing it
/// into any known world.
pub fn drop_position(id: DropId, index: u32) -> Result<[f64; 3], ClientError> {
    if index >= MAX_CHUNK_BLOCK_INDEX {
        return Err(ClientError::InvalidInput);
    }
    let section = index / 4096;
    let local = index % 4096;
    let local_x = (local & 15) as i64;
    let local_z = ((local / 16) & 15) as i64;
    let local_y = (local / 256) as i64;
    let world_x = i64::from(id.chunk().x()) * 16 + local_x;
    let world_z = i64::from(id.chunk().z()) * 16 + local_z;
    let world_y = i64::from(protocol::MIN_Y) + i64::from(section) * 16 + local_y;
    Ok([world_x as f64, world_y as f64, world_z as f64])
}
