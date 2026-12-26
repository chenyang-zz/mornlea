use super::*;

/// Shared `MGW1` header length in bytes.
pub(crate) const WORLDGEN_HEADER_BYTES: usize = 566;
/// Chunk entry input length: header + `chunk_x`/`chunk_z`.
pub(crate) const WORLDGEN_CHUNK_INPUT_BYTES: usize = WORLDGEN_HEADER_BYTES + 8;
/// Chunk entry output length: 98304 little-endian `u16` block IDs.
pub(crate) const WORLDGEN_CHUNK_OUTPUT_BYTES: usize = CHUNK_VOLUME * 2;
/// Maximum probe records per batch.
pub(crate) const WORLDGEN_PROBE_MAX_RECORDS: usize = 64;
/// Probe input record length: `mode` (4) + `wx/wy/wz` (12).
pub(crate) const WORLDGEN_PROBE_RECORD_BYTES: usize = 16;
/// Probe output record length: `height` (4) + `block` (2) + `reserved` (2).
pub(crate) const WORLDGEN_PROBE_OUTPUT_RECORD_BYTES: usize = 8;

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

/// Reads a little-endian `u32` (shared with `lod` tile parsing).
pub(crate) fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

/// Reads a little-endian `i32` (shared with `lod` tile parsing).
pub(crate) fn read_i32(bytes: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

pub(crate) fn read_i64(bytes: &[u8], offset: usize) -> i64 {
    i64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

/// Parses and validates the shared `MGW1` layout-3 header, returning `None` on
/// any violation (mapped to `MORNLEA_STATUS_INPUT` by FFI).
///
/// Checks exact magic/layout, matching world Y bounds (`WORLD_MIN_Y..WORLD_MAX_Y`),
/// and pairwise distinctness across all 15 materials with one exemption:
/// `water == air` disables sea-level flooding as a branchless no-op. Any other
/// duplicate (including `short_grass`) is rejected.
pub(crate) fn parse_header(bytes: &[u8]) -> Option<WorldgenParams> {
    if bytes.len() < WORLDGEN_HEADER_BYTES
        || &bytes[0..4] != b"MGW1"
        || read_u32(bytes, 4) != 3
        || read_i32(bytes, 16) != WORLD_MIN_Y
        || read_i32(bytes, 20) != WORLD_MAX_Y
    {
        return None;
    }
    let seed = read_i64(bytes, 8);
    let materials = Materials {
        air: read_u16(bytes, 24),
        stone: read_u16(bytes, 26),
        dirt: read_u16(bytes, 28),
        grass: read_u16(bytes, 30),
        bedrock: read_u16(bytes, 32),
        snow: read_u16(bytes, 34),
        sand: read_u16(bytes, 36),
        clay: read_u16(bytes, 38),
        gravel: read_u16(bytes, 40),
        iron_ore: read_u16(bytes, 42),
        coal_ore: read_u16(bytes, 44),
        oak_log: read_u16(bytes, 46),
        leaves: read_u16(bytes, 48),
        water: read_u16(bytes, 50),
        short_grass: read_u16(bytes, 52),
    };
    let ids = materials.as_array();
    // `as_array` order: 0 = `air`, 13 = `water`, 14 = `short_grass`.
    // Only `(0, 13)` is exempt; `short_grass` is never exempt.
    const AIR_INDEX: usize = 0;
    const WATER_INDEX: usize = 13;
    for i in 0..ids.len() {
        for j in i + 1..ids.len() {
            if ids[i] == ids[j] && !(i == AIR_INDEX && j == WATER_INDEX) {
                return None;
            }
        }
    }
    let mut perm = [0u8; 512];
    perm.copy_from_slice(&bytes[54..WORLDGEN_HEADER_BYTES]);
    Some(WorldgenParams {
        preset: crate::worldgen::TerrainPreset::Base,
        seed,
        materials,
        perm,
    })
}

/// Parses chunk worldgen input, returning `(params, chunk_x, chunk_z)`.
pub(crate) fn parse_chunk_input(bytes: &[u8]) -> Option<(WorldgenParams, i32, i32)> {
    if bytes.len() != WORLDGEN_CHUNK_INPUT_BYTES {
        return None;
    }
    let params = parse_header(bytes)?;
    let chunk_x = read_i32(bytes, WORLDGEN_HEADER_BYTES);
    let chunk_z = read_i32(bytes, WORLDGEN_HEADER_BYTES + 4);
    Some((params, chunk_x, chunk_z))
}

/// Single point probe record (`mode`: 0 = `HeightAt`, 1 = `TerrainBlockAt`, 2 = `BaseBlockAt`).
pub(crate) struct ProbeRecord {
    pub mode: u32,
    pub wx: i32,
    pub wy: i32,
    pub wz: i32,
}

/// Parses batched probe input (`1..=64` records, exact byte length, `mode <= 2`).
pub(crate) fn parse_probe_input(bytes: &[u8]) -> Option<(WorldgenParams, Vec<ProbeRecord>)> {
    if bytes.len() < WORLDGEN_HEADER_BYTES + 4 {
        return None;
    }
    let count = read_u32(bytes, WORLDGEN_HEADER_BYTES) as usize;
    if count == 0
        || count > WORLDGEN_PROBE_MAX_RECORDS
        || bytes.len() != WORLDGEN_HEADER_BYTES + 4 + count * WORLDGEN_PROBE_RECORD_BYTES
    {
        return None;
    }
    let params = parse_header(bytes)?;
    let mut records = Vec::with_capacity(count);
    for index in 0..count {
        let offset = WORLDGEN_HEADER_BYTES + 4 + index * WORLDGEN_PROBE_RECORD_BYTES;
        let mode = read_u32(bytes, offset);
        if mode > 2 {
            return None;
        }
        records.push(ProbeRecord {
            mode,
            wx: read_i32(bytes, offset + 4),
            wy: read_i32(bytes, offset + 8),
            wz: read_i32(bytes, offset + 12),
        });
    }
    Some((params, records))
}

/// Runs a batch of probe queries and encodes 8-byte output records into `out`.
///
/// Mode 0 populates `height`; modes 1 and 2 populate `block`. Unused fields
/// and reserved bytes are always written as zero for deterministic output.
pub(crate) fn run_probe(params: &WorldgenParams, records: &[ProbeRecord], out: &mut [u8]) {
    debug_assert_eq!(
        out.len(),
        records.len() * WORLDGEN_PROBE_OUTPUT_RECORD_BYTES
    );
    for (index, record) in records.iter().enumerate() {
        let offset = index * WORLDGEN_PROBE_OUTPUT_RECORD_BYTES;
        let mut height = 0i32;
        let mut block = 0u16;
        match record.mode {
            0 => height = params.height_at(record.wx, record.wz),
            1 => block = params.terrain_block_at(record.wx, record.wy, record.wz),
            _ => block = params.base_block_at(record.wx, record.wy, record.wz),
        }
        out[offset..offset + 4].copy_from_slice(&height.to_le_bytes());
        out[offset + 4..offset + 6].copy_from_slice(&block.to_le_bytes());
        out[offset + 6] = 0;
        out[offset + 7] = 0;
    }
}
