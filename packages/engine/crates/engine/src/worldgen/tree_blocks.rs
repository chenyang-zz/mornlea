use super::*;

/// Input byte length for runtime tree geometry.
pub(crate) const TREE_BLOCKS_INPUT_BYTES: usize = 28;
/// Only valid wire layout version for `MTB1` inputs.
pub(crate) const TREE_BLOCKS_LAYOUT: u32 = 1;
/// Output byte length per tree block record.
pub(crate) const TREE_BLOCKS_RECORD_BYTES: usize = 8;
/// Output header length (`count: u32`).
pub(crate) const TREE_BLOCKS_COUNT_BYTES: usize = 4;
/// Static output upper bound in bytes (`count` + max records).
pub(crate) const TREE_BLOCKS_MAX_OUTPUT_BYTES: usize =
    TREE_BLOCKS_COUNT_BYTES + TREE_BLOCKS_MAX_RECORDS * TREE_BLOCKS_RECORD_BYTES;
/// Maximum valid root Y (inclusive): the tallest normal oak (height 7) reaches
/// `root_y + 8`, so higher roots are rejected rather than clipped.
const TREE_BLOCKS_MAX_ROOT_Y: i32 = WORLD_MAX_Y - 9;

/// Runtime tree geometry request: world seed and sapling root coordinates.
pub(crate) struct TreeBlocksRequest {
    pub seed: i64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// Single runtime tree block record relative to the root cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TreeBlock {
    pub dx: i8,
    pub dy: i8,
    pub dz: i8,
    pub block: u16,
}

/// Parses and validates a 28-byte `MTB1` layout-1 tree request, rejecting
/// roots outside `[WORLD_MIN_Y, TREE_BLOCKS_MAX_ROOT_Y]` or whose `+/-2` X/Z
/// neighborhood would overflow `i32`.
pub(crate) fn parse_tree_blocks_input(bytes: &[u8]) -> Option<TreeBlocksRequest> {
    if bytes.len() != TREE_BLOCKS_INPUT_BYTES
        || &bytes[0..4] != b"MTB1"
        || read_u32(bytes, 4) != TREE_BLOCKS_LAYOUT
    {
        return None;
    }
    let request = TreeBlocksRequest {
        seed: read_i64(bytes, 8),
        x: read_i32(bytes, 16),
        y: read_i32(bytes, 20),
        z: read_i32(bytes, 24),
    };
    // Reject roots whose `+/-2` horizontal neighborhood would wrap `i32`.
    let neighborhood_fits = request.x.checked_add(2).is_some()
        && request.x.checked_sub(2).is_some()
        && request.z.checked_add(2).is_some()
        && request.z.checked_sub(2).is_some();
    let fits_world_height = (WORLD_MIN_Y..=TREE_BLOCKS_MAX_ROOT_Y).contains(&request.y);
    (neighborhood_fits && fits_world_height).then_some(request)
}

/// Derives a normal oak (`rare = false`, `branch_count = 0`, height `5..=7`,
/// standard or fluffy canopy) from `(seed, root)` using `TREE_BLOCKS_SALT`.
fn runtime_oak_tree(request: &TreeBlocksRequest) -> OakTree {
    let hash = ore_hash(
        request.seed,
        request.x,
        request.y,
        request.z,
        TREE_BLOCKS_SALT,
    );
    OakTree {
        root_x: request.x,
        root_y: request.y,
        root_z: request.z,
        height: (5 + hash % 3) as i32,
        fluffy: (hash >> 3) & 1 == 1,
        rare: false,
        branch_count: 0,
        branch_dir: [0, 0],
    }
}

/// Traverses normal-oak runtime geometry relative to the root cell in fixed
/// `dy -> dz -> dx` order (trunk base at `(0, 0, 0)` first), reusing
/// `oak_tree_block_at`.
///
/// Returns `None` if `emit` returns `false` or the 128-record cap is exceeded.
pub(crate) fn visit_tree_blocks(
    request: &TreeBlocksRequest,
    mut emit: impl FnMut(TreeBlock) -> bool,
) -> Option<usize> {
    let tree = runtime_oak_tree(request);
    let materials = Materials::RUNTIME_TREE;
    let mut count = 0;
    for dy in 0..=tree.height + 1 {
        for dz in -2..=2 {
            for dx in -2..=2 {
                let block = oak_tree_block_at(
                    &tree,
                    &materials,
                    request.x + dx,
                    request.y + dy,
                    request.z + dz,
                );
                if block == materials.air {
                    continue;
                }
                if count == TREE_BLOCKS_MAX_RECORDS {
                    return None;
                }
                let item = TreeBlock {
                    dx: dx as i8,
                    dy: dy as i8,
                    dz: dz as i8,
                    block,
                };
                if !emit(item) {
                    return None;
                }
                count += 1;
            }
        }
    }
    Some(count)
}

/// Compute runtime tree block geometry: offsets relative to the root coordinate.
pub(crate) fn tree_blocks(request: &TreeBlocksRequest) -> Option<Vec<TreeBlock>> {
    let mut records = Vec::with_capacity(TREE_BLOCKS_MAX_RECORDS);
    let count = visit_tree_blocks(request, |record| {
        records.push(record);
        true
    })?;
    debug_assert_eq!(records.len(), count);
    Some(records)
}

/// Encodes tree block records as `count: u32` LE plus 8-byte records with
/// reserved bytes zeroed for deterministic wire output.
pub(crate) fn encode_tree_blocks(records: &[TreeBlock], out: &mut [u8]) {
    debug_assert_eq!(
        out.len(),
        TREE_BLOCKS_COUNT_BYTES + records.len() * TREE_BLOCKS_RECORD_BYTES
    );
    out[0..4].copy_from_slice(&(records.len() as u32).to_le_bytes());
    for (index, record) in records.iter().enumerate() {
        let offset = TREE_BLOCKS_COUNT_BYTES + index * TREE_BLOCKS_RECORD_BYTES;
        out[offset] = record.dx as u8;
        out[offset + 1] = record.dy as u8;
        out[offset + 2] = record.dz as u8;
        out[offset + 3] = 0;
        out[offset + 4..offset + 6].copy_from_slice(&record.block.to_le_bytes());
        out[offset + 6..offset + 8].fill(0);
    }
}

// ---- Shared worldgen wire header (`MGW1`, layout 3) ----
//
// Layout (566 bytes): magic `MGW1` (4) + layout version 3 (4) + seed (8)
// + min_y (4) + max_y (4) + 15 material IDs as LE u16 (30, ending with
// `water` at offset 50 and `short_grass` at offset 52) + 512-byte `perm`
// starting at offset 54 (no trailing reserved padding).
// Chunk requests append `chunk_x`/`chunk_z` (8 bytes); probe requests append
// `record_count` (4 bytes) plus 16-byte `(mode, wx, wy, wz)` records.
