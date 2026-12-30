use crate::bytes::SliceWriter;
use crate::crc32c::crc32c;
use crate::error::{StorageError, StorageResult, corrupt};
use domain::{WorldGenSettings, WorldPreset};

const HEADER_LENGTH: usize = 8;
const CHECKSUM_LENGTH: usize = 4;
const PAYLOAD_LENGTH: usize = 65;
const DIMENSION_COUNT: u32 = 2;
/// Exact on-disk byte length for a valid metadata record.
pub const RECORD_LENGTH: usize = HEADER_LENGTH + PAYLOAD_LENGTH + CHECKSUM_LENGTH;

const MAGIC: [u8; 4] = *b"MCGM";
const WEATHER_CLEAR: u8 = 0;
const WEATHER_RAIN: u8 = 1;
const WEATHER_THUNDER: u8 = 2;
const DIFFICULTY_NORMAL: u8 = 0;
const DIFFICULTY_PEACEFUL: u8 = 1;
const DIFFICULTY_HARD: u8 = 2;

/// A chunk coordinate on a per-dimension grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Metadata {
    pub generation: WorldGenSettings,
    pub spawn_dimension: i32,
    pub spawn_anchor: ChunkPos,
    /// Absolute authoritative world time.
    pub world_time_ticks: u64,
    /// Display phase offset.
    pub day_phase_offset: u64,
    /// The codec preserves the raw weather byte.
    pub weather_kind: u8,
    /// Remaining ticks of the current weather segment.
    pub weather_ticks_remaining: u32,
    /// Second-dimension spawn anchor.
    pub depths_spawn_anchor: ChunkPos,
    /// Second-dimension terrain seed salt.
    pub depths_seed_salt: u64,
    /// `0` normal, `1` peaceful, `2` hard.
    pub difficulty: u8,
}

fn validate(metadata: &Metadata) -> StorageResult<()> {
    if !valid_difficulty(metadata.difficulty) {
        return Err(corrupt(
            "metadata difficulty",
            format!("{}", metadata.difficulty),
        ));
    }
    Ok(())
}

/// Reports the exact on-disk byte length for a valid metadata record.
pub fn encoded_len(metadata: &Metadata) -> StorageResult<usize> {
    validate(metadata)?;
    Ok(RECORD_LENGTH)
}

/// Writes a complete metadata record into `dst`, preserving any
/// tail beyond the returned length.
pub fn encode_into(metadata: &Metadata, dst: &mut [u8]) -> StorageResult<usize> {
    validate(metadata)?;
    if dst.len() < RECORD_LENGTH {
        return Err(StorageError::OutputTooSmall {
            needed: RECORD_LENGTH,
            available: dst.len(),
        });
    }
    let checksum_offset = {
        let mut writer = SliceWriter::new(&mut dst[..RECORD_LENGTH]);
        writer.bytes(&MAGIC);
        writer.u32(PAYLOAD_LENGTH as u32);
        writer.u64(metadata.generation.seed as u64);
        writer.u32(metadata.spawn_dimension as u32);
        writer.u32(metadata.spawn_anchor.x as u32);
        writer.u32(metadata.spawn_anchor.z as u32);
        writer.u64(metadata.world_time_ticks);
        writer.u64(metadata.day_phase_offset);
        writer.u8(metadata.weather_kind);
        writer.u32(metadata.weather_ticks_remaining);
        writer.u32(DIMENSION_COUNT);
        writer.u32(metadata.depths_spawn_anchor.x as u32);
        writer.u32(metadata.depths_spawn_anchor.z as u32);
        writer.u64(metadata.depths_seed_salt);
        writer.u8(metadata.difficulty);
        writer.u8(metadata.generation.preset.id());
        writer.u8(u8::from(metadata.generation.generate_structures));
        writer.u8(u8::from(metadata.generation.bonus_chest));
        debug_assert_eq!(writer.pos(), RECORD_LENGTH - CHECKSUM_LENGTH);
        writer.pos()
    };
    let checksum = crc32c(&dst[..checksum_offset]);
    dst[checksum_offset..checksum_offset + CHECKSUM_LENGTH]
        .copy_from_slice(&checksum.to_le_bytes());
    Ok(RECORD_LENGTH)
}

pub fn encode(metadata: &Metadata) -> StorageResult<Vec<u8>> {
    let needed = encoded_len(metadata)?;
    let mut bytes = vec![0u8; needed];
    encode_into(metadata, &mut bytes)?;
    Ok(bytes)
}

/// Decodes a current world metadata record after checking its length and checksum.
pub fn decode(encoded: &[u8]) -> StorageResult<Metadata> {
    if encoded.len() < HEADER_LENGTH {
        return Err(corrupt("metadata header", "short"));
    }
    if encoded[0..4] != MAGIC {
        return Err(corrupt("metadata magic", "unexpected magic"));
    }
    let payload_length = u32_at(encoded, 4);
    if payload_length as usize != PAYLOAD_LENGTH {
        return Err(corrupt(
            "metadata payload length",
            format!("{payload_length}, want {PAYLOAD_LENGTH}"),
        ));
    }
    if encoded.len() != RECORD_LENGTH {
        return Err(corrupt(
            "metadata length",
            format!("{}, want {RECORD_LENGTH}", encoded.len()),
        ));
    }
    let checksum_offset = RECORD_LENGTH - CHECKSUM_LENGTH;
    if crc32c(&encoded[..checksum_offset]) != u32_at(encoded, checksum_offset) {
        return Err(corrupt("metadata CRC32C", "checksum mismatch"));
    }

    let payload = &encoded[HEADER_LENGTH..checksum_offset];
    let preset = WorldPreset::from_id(payload[62])
        .ok_or_else(|| corrupt("metadata world preset", format!("{}", payload[62])))?;
    let generate_structures = decode_bool("metadata generate_structures", payload[63])?;
    let bonus_chest = decode_bool("metadata bonus_chest", payload[64])?;
    let metadata = Metadata {
        generation: WorldGenSettings {
            seed: i64::from_le_bytes(payload[0..8].try_into().expect("eight bytes")),
            preset,
            generate_structures,
            bonus_chest,
        },
        spawn_dimension: u32_at(payload, 8) as i32,
        spawn_anchor: ChunkPos {
            x: u32_at(payload, 12) as i32,
            z: u32_at(payload, 16) as i32,
        },
        world_time_ticks: u64_at(payload, 20),
        day_phase_offset: u64_at(payload, 28),
        weather_kind: payload[36],
        weather_ticks_remaining: u32_at(payload, 37),
        depths_spawn_anchor: ChunkPos {
            x: u32_at(payload, 45) as i32,
            z: u32_at(payload, 49) as i32,
        },
        depths_seed_salt: u64_at(payload, 53),
        difficulty: payload[61],
    };
    validate(&metadata)?;
    Ok(metadata)
}

/// Reports whether `kind` is one of the three persisted weather states.
pub const fn valid_weather(kind: u8) -> bool {
    matches!(kind, WEATHER_CLEAR | WEATHER_RAIN | WEATHER_THUNDER)
}

/// Reports whether `difficulty` is one of the three persisted difficulties.
pub const fn valid_difficulty(difficulty: u8) -> bool {
    matches!(
        difficulty,
        DIFFICULTY_NORMAL | DIFFICULTY_PEACEFUL | DIFFICULTY_HARD
    )
}

fn decode_bool(field: &'static str, byte: u8) -> StorageResult<bool> {
    match byte {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(corrupt(field, format!("{byte}"))),
    }
}

fn u32_at(encoded: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(encoded[offset..offset + 4].try_into().expect("four bytes"))
}

fn u64_at(encoded: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(encoded[offset..offset + 8].try_into().expect("eight bytes"))
}
