//! `save.passive`: the passive-mob aggregate save (`passive_mobs.bin`).
//!
//! Ported from the Go `passive` storage codec. The envelope carries a fixed
//! 32-byte header followed by fixed-stride 72-byte records, so any length
//! mismatch is corruption rather than a layout variant. Records are written in
//! strictly ascending ID order and the CRC-32C covers the identity fields plus
//! the payload, never the magic or the checksum bytes themselves.

use crate::bytes::{ByteReader, SliceWriter, is_zero};
use crate::error::{StorageResult, corrupt};
use crate::mob::MobCodec;

/// Maximum number of records one passive-mob save may hold.
pub const MAX_PASSIVE_MOBS: usize = 32;

/// Envelope version written by the current encoder.
pub use crate::mob::ENVELOPE_VERSION;

/// Current passive-mob schema.
pub const CURRENT_SCHEMA: u32 = 1;

const RECORD_LENGTH: usize = 72;
const RESERVED_LENGTH: usize = 30;
/// Physical byte ceiling for the aggregate file.
pub const MAX_FILE_LENGTH: usize = CODEC.max_length();

const MAGIC: [u8; 4] = *b"PMST";
const OVERWORLD: i32 = 0;
const MIN_Y: f32 = -64.0;
const MAX_Y: f32 = 320.0;
const MAX_HEALTH: u8 = 20;

/// One persisted passive mob. Runtime-derived facts (flee timer, birth chunk,
/// newborn flag) are deliberately absent: they are re-derived on restore.
#[derive(Clone, Debug, PartialEq)]
pub struct PassiveMob {
    pub id: u64,
    pub dimension: i32,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub on_ground: bool,
    pub yaw: f32,
    pub health: u8,
}

/// A passive-mob aggregate. Encoding borrows records and writes ascending IDs.
#[derive(Clone, Debug, PartialEq)]
pub struct PassiveMobs {
    pub revision: u64,
    pub records: Vec<PassiveMob>,
}

const CODEC: MobCodec<PassiveMob, MAX_PASSIVE_MOBS> = MobCodec {
    name: "passive",
    magic: MAGIC,
    schema: CURRENT_SCHEMA,
    stride: RECORD_LENGTH,
    id: |record| record.id,
    validate: validate_record,
    read: decode_record,
    write: append_record_slice,
};

impl PassiveMob {
    pub fn validate(&self) -> StorageResult<()> {
        validate_record(self).map_err(|detail| corrupt("passive record", detail))
    }
}

pub fn passive_mobs_encoded_len(save: &PassiveMobs) -> StorageResult<usize> {
    Ok(CODEC.prepare(save.revision, &save.records)?.len())
}

pub fn encode_passive_mobs_into(save: &PassiveMobs, dst: &mut [u8]) -> StorageResult<usize> {
    CODEC.prepare(save.revision, &save.records)?.write_into(dst)
}

pub fn encode(save: &PassiveMobs) -> StorageResult<Vec<u8>> {
    CODEC.prepare(save.revision, &save.records)?.encode()
}

pub fn decode(data: &[u8]) -> StorageResult<PassiveMobs> {
    let (revision, records) = CODEC.decode(data)?;
    Ok(PassiveMobs { revision, records })
}

fn validate_record(record: &PassiveMob) -> Result<(), String> {
    if record.id == 0 {
        return Err("zero passive ID".to_owned());
    }
    if record.dimension != OVERWORLD {
        return Err(format!(
            "unsupported passive dimension {}",
            record.dimension
        ));
    }
    for value in record.position {
        if !value.is_finite() {
            return Err("non-finite passive position".to_owned());
        }
    }
    if record.position[1] < MIN_Y || record.position[1] >= MAX_Y {
        return Err(format!(
            "passive position Y {} outside world",
            record.position[1]
        ));
    }
    for value in record.velocity {
        if !value.is_finite() {
            return Err("non-finite passive velocity".to_owned());
        }
    }
    if !record.yaw.is_finite() {
        return Err("non-finite passive yaw".to_owned());
    }
    if record.health == 0 || record.health > MAX_HEALTH {
        return Err(format!(
            "passive health {} outside 1..{MAX_HEALTH}",
            record.health
        ));
    }
    Ok(())
}

fn append_record_slice(writer: &mut SliceWriter<'_>, record: &PassiveMob) {
    writer.u64(record.id);
    writer.u32(record.dimension as u32);
    for value in record.position {
        writer.f32(value);
    }
    for value in record.velocity {
        writer.f32(value);
    }
    writer.u8(u8::from(record.on_ground));
    writer.f32(record.yaw);
    writer.u8(record.health);
    writer.zeroes(RESERVED_LENGTH);
}

fn decode_record(reader: &mut ByteReader<'_>) -> Result<PassiveMob, String> {
    let id = reader
        .u64()
        .map_err(|detail| format!("passive ID: {detail}"))?;
    let dimension = reader
        .u32()
        .map_err(|detail| format!("passive dimension: {detail}"))? as i32;
    let mut position = [0f32; 3];
    for value in &mut position {
        *value = reader
            .f32()
            .map_err(|detail| format!("passive position: {detail}"))?;
    }
    let mut velocity = [0f32; 3];
    for value in &mut velocity {
        *value = reader
            .f32()
            .map_err(|detail| format!("passive velocity: {detail}"))?;
    }
    let on_ground = reader
        .u8()
        .map_err(|detail| format!("passive onGround: {detail}"))?;
    if on_ground > 1 {
        return Err(format!("passive onGround {on_ground} is not a bool"));
    }
    let yaw = reader
        .f32()
        .map_err(|detail| format!("passive yaw: {detail}"))?;
    let health = reader
        .u8()
        .map_err(|detail| format!("passive health: {detail}"))?;
    let reserved = reader
        .array::<RESERVED_LENGTH>()
        .map_err(|detail| format!("passive reserved: {detail}"))?;
    if !is_zero(&reserved) {
        return Err("passive reserved bytes are not zero".to_owned());
    }
    let record = PassiveMob {
        id,
        dimension,
        position,
        velocity,
        on_ground: on_ground == 1,
        yaw,
        health,
    };
    validate_record(&record)?;
    Ok(record)
}
