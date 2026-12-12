use super::*;

/// Decode the world record's frozen header and operation table. Validation
/// is fail-closed: a short record or a size/shape contradiction reports
/// `STATUS_INPUT_REJECTED`, and a wrong magic or layout word reports
/// `STATUS_ABI_MISMATCH` (record identity precedes every content check, the
/// ABI convention). The header's epoch and atlas revision are consumed by
/// the pull-buffer staleness ruling before this decode runs, so the
/// operation table is the only content this decode surfaces.
pub(super) fn decode_world_record(record: &[u8]) -> Result<Vec<DecodedOp<'_>>, u32> {
    if record.len() < abi::WORLD_HEADER_BYTES {
        return Err(abi::STATUS_INPUT_REJECTED);
    }
    let le32 = |offset: usize| u32::from_le_bytes(record[offset..offset + 4].try_into().unwrap());
    let le64 = |offset: usize| u64::from_le_bytes(record[offset..offset + 8].try_into().unwrap());
    if le32(0) != abi::MAGIC_WORLD {
        return Err(abi::STATUS_ABI_MISMATCH);
    }
    if le32(4) != abi::WORLD_VERSION {
        return Err(abi::STATUS_ABI_MISMATCH);
    }
    let operation_count = le32(8) as usize;
    let quad_count = le32(12) as usize;
    if operation_count == 0 || operation_count > abi::MAX_WORLD_BATCH_OPERATIONS as usize {
        return Err(abi::STATUS_INPUT_REJECTED);
    }
    if quad_count > abi::MAX_WORLD_BATCH_QUADS as usize {
        return Err(abi::STATUS_INPUT_REJECTED);
    }
    let operations_end = abi::WORLD_HEADER_BYTES + operation_count * WORLD_OPERATION_BYTES;
    let record_end = operations_end + quad_count * QUAD_BYTES;
    if record.len() != record_end {
        return Err(abi::STATUS_INPUT_REJECTED);
    }
    let mut ops = Vec::with_capacity(operation_count);
    let mut quad_offset = operations_end;
    for index in 0..operation_count {
        let base = abi::WORLD_HEADER_BYTES + index * WORLD_OPERATION_BYTES;
        let kind = le32(base);
        let dimension = le32(base + 4);
        let x = i32::from_le_bytes(record[base + 8..base + 12].try_into().unwrap());
        let y = i32::from_le_bytes(record[base + 12..base + 16].try_into().unwrap());
        let z = i32::from_le_bytes(record[base + 16..base + 20].try_into().unwrap());
        let op_quads = le32(base + 20) as usize;
        let revision = le64(base + 24);
        if dimension > 1 {
            // The world family's dimension vocabulary is Overworld and
            // Depths; anything else is a producer drift.
            return Err(abi::STATUS_INPUT_REJECTED);
        }
        let id = SectionId {
            dimension,
            x,
            y,
            z,
            revision,
        };
        match kind {
            WORLD_OP_UPSERT => {
                // A zero-quad upsert is not a wire-legal section operation:
                // the presentation contract requires at least one quad per
                // upsert (removing a section is a drop), so the decode fails
                // closed on the grammar instead of silently re-routing the
                // operation as a drop.
                if op_quads == 0 {
                    return Err(abi::STATUS_INPUT_REJECTED);
                }
                let end = quad_offset + op_quads * QUAD_BYTES;
                if end > record.len() {
                    return Err(abi::STATUS_INPUT_REJECTED);
                }
                ops.push(DecodedOp {
                    upsert: true,
                    id,
                    quads: &record[quad_offset..end],
                });
                quad_offset = end;
            }
            WORLD_OP_DROP => {
                if op_quads != 0 {
                    return Err(abi::STATUS_INPUT_REJECTED);
                }
                ops.push(DecodedOp {
                    upsert: false,
                    id,
                    quads: &[],
                });
            }
            _ => return Err(abi::STATUS_INPUT_REJECTED),
        }
    }
    if quad_offset != record.len() {
        // The quad area must be exactly consumed by the upsert records.
        return Err(abi::STATUS_INPUT_REJECTED);
    }
    Ok(ops)
}

/// Convert one upsert's packed-quad bytes into the worker's `u64` words.
pub(super) fn decode_packed_quads(quads: &[u8]) -> Result<Vec<u64>, u32> {
    let (words, remainder) = quads.as_chunks::<QUAD_BYTES>();
    if !remainder.is_empty() {
        return Err(abi::STATUS_INPUT_REJECTED);
    }
    Ok(words.iter().copied().map(u64::from_le_bytes).collect())
}

/// Wire size of the frame family's fixed camera record, pinned against the
/// Go producer's `FrameCameraRecordBytes` (the pull-buffer module pins the
/// same size against the source declaration).
const FRAME_CAMERA_RECORD_BYTES: usize = 40;

/// Decode the camera position from one pulled frame record. A not-ready
/// camera is the producer's validated zero value, so it decodes like any
/// other record; the derivation then lands on section origin (0, 0).
pub(super) fn decode_camera_position(record: &[u8]) -> Result<[f32; 3], u32> {
    if record.len() < abi::FRAME_HEADER_BYTES + FRAME_CAMERA_RECORD_BYTES {
        return Err(abi::STATUS_INPUT_REJECTED);
    }
    let le32 = |offset: usize| u32::from_le_bytes(record[offset..offset + 4].try_into().unwrap());
    if le32(0) != abi::MAGIC_FRAME {
        return Err(abi::STATUS_ABI_MISMATCH);
    }
    if le32(4) != abi::FRAME_VERSION {
        return Err(abi::STATUS_ABI_MISMATCH);
    }
    // The ready word itself does not gate the derivation: a not-ready camera
    // reports the validated zero position and the stage treats the origin
    // column as the view center, which is the same honest fallback the old
    // client's scheduling uses before the first confirmed state.
    let _ready = le32(FRAME_CAMERA_READY_OFFSET);
    let position = [
        f32::from_le_bytes(
            record[FRAME_CAMERA_POS_OFFSET..FRAME_CAMERA_POS_OFFSET + 4]
                .try_into()
                .unwrap(),
        ),
        f32::from_le_bytes(
            record[FRAME_CAMERA_POS_OFFSET + 4..FRAME_CAMERA_POS_OFFSET + 8]
                .try_into()
                .unwrap(),
        ),
        f32::from_le_bytes(
            record[FRAME_CAMERA_POS_OFFSET + 8..FRAME_CAMERA_POS_OFFSET + 12]
                .try_into()
                .unwrap(),
        ),
    ];
    Ok(position)
}

/// One axis of the camera section derivation: floor of the block position,
/// then the arithmetic four-bit shift that `core.BlockPos.Section` uses, so
/// negative positions floor toward negative infinity exactly like the
/// server's streaming comparison. Out-of-range positions saturate; the
/// presentation camera domain keeps them unreachable.
pub(super) fn camera_section_axis(position: f32) -> i32 {
    let block = position.floor() as i64;
    let section = block >> 4;
    i32::try_from(section).unwrap_or(if section < 0 { i32::MIN } else { i32::MAX })
}
