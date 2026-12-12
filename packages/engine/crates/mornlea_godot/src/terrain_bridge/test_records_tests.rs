use super::{WORLD_OP_DROP, WORLD_OP_UPSERT, WORLD_OPERATION_BYTES};
use crate::abi;
use crate::mesh_worker::SectionId;

/// Build one `MCW1` record: the frozen header (epoch and atlas
/// revision), the upsert records with their packed quads, then the drop
/// records, mirroring the Go producer's encoding order.
pub(crate) fn world_record(
    epoch: u64,
    atlas_revision: u64,
    upserts: &[(SectionId, Vec<u64>)],
    drops: &[SectionId],
) -> Vec<u8> {
    let quad_total: usize = upserts.iter().map(|(_, packed)| packed.len()).sum();
    let operations = upserts.len() + drops.len();
    let mut record =
        vec![0u8; abi::WORLD_HEADER_BYTES + operations * WORLD_OPERATION_BYTES + quad_total * 8];
    record[0..4].copy_from_slice(&abi::MAGIC_WORLD.to_le_bytes());
    record[4..8].copy_from_slice(&abi::WORLD_VERSION.to_le_bytes());
    record[8..12].copy_from_slice(&(operations as u32).to_le_bytes());
    record[12..16].copy_from_slice(&(quad_total as u32).to_le_bytes());
    record[16..24].copy_from_slice(&epoch.to_le_bytes());
    record[24..32].copy_from_slice(&atlas_revision.to_le_bytes());
    let mut offset = abi::WORLD_HEADER_BYTES;
    let mut quad_offset = abi::WORLD_HEADER_BYTES + operations * WORLD_OPERATION_BYTES;
    fn put_op(record: &mut [u8], kind: u32, id: SectionId, quads: usize, at: usize) {
        record[at..at + 4].copy_from_slice(&kind.to_le_bytes());
        record[at + 4..at + 8].copy_from_slice(&id.dimension.to_le_bytes());
        record[at + 8..at + 12].copy_from_slice(&id.x.to_le_bytes());
        record[at + 12..at + 16].copy_from_slice(&id.y.to_le_bytes());
        record[at + 16..at + 20].copy_from_slice(&id.z.to_le_bytes());
        record[at + 20..at + 24].copy_from_slice(&(quads as u32).to_le_bytes());
        record[at + 24..at + 32].copy_from_slice(&id.revision.to_le_bytes());
    }
    for (id, packed) in upserts {
        put_op(&mut record, WORLD_OP_UPSERT, *id, packed.len(), offset);
        offset += WORLD_OPERATION_BYTES;
        for word in packed {
            record[quad_offset..quad_offset + 8].copy_from_slice(&word.to_le_bytes());
            quad_offset += 8;
        }
    }
    for id in drops {
        put_op(&mut record, WORLD_OP_DROP, *id, 0, offset);
        offset += WORLD_OPERATION_BYTES;
    }
    record
}

/// Build one `MCF1` frame record whose camera record carries `position`
/// and the ready word; the remaining fixed records stay zeroed because
/// the camera derivation reads none of them.
pub(crate) fn frame_record_with_camera(ready: bool, position: [f32; 3]) -> Vec<u8> {
    let mut record = vec![0u8; abi::FRAME_HEADER_BYTES + 40];
    record[0..4].copy_from_slice(&abi::MAGIC_FRAME.to_le_bytes());
    record[4..8].copy_from_slice(&abi::FRAME_VERSION.to_le_bytes());
    record[8..12].copy_from_slice(&abi::FRAME_SNAPSHOT_VERSION.to_le_bytes());
    let camera = abi::FRAME_HEADER_BYTES;
    record[camera..camera + 4].copy_from_slice(&u32::from(ready).to_le_bytes());
    record[camera + 4..camera + 8].copy_from_slice(&position[0].to_le_bytes());
    record[camera + 8..camera + 12].copy_from_slice(&position[1].to_le_bytes());
    record[camera + 12..camera + 16].copy_from_slice(&position[2].to_le_bytes());
    record
}
