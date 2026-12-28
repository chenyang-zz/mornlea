use domain::DropId;

use crate::contracts::ClientError;
use protocol::MAX_CHUNK_BLOCK_INDEX;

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

pub fn block_outline_boxes(block: u16) -> Vec<[[f32; 3]; 2]> {
    if block >= domain::blocks::BLOCK_ID_MAX {
        return Vec::new();
    }
    world::block_ray_shape(
        block,
        engine::native::contracts::raycast::RayBlockMode::Outline,
    )
    .as_slice()
    .iter()
    .map(|b| [b.min.map(|v| v as f32), b.max.map(|v| v as f32)])
    .collect()
}
