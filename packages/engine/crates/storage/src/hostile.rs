//! `save.hostile`: the hostile-mob aggregate save (`hostile_mobs.bin`).
//!
//! The hostile-mob aggregate save (`hostile_mobs.bin`). Only schema v2 is
//! accepted and written.

use crate::bytes::{ByteReader, SliceWriter};
use crate::error::{StorageResult, corrupt};
use crate::identity::PlayerId;
use crate::mob::MobCodec;

/// Maximum number of records one hostile-mob save may hold.
pub const MAX_HOSTILE_MOBS: usize = 64;

/// Envelope version written by the current encoder.
pub use crate::mob::ENVELOPE_VERSION;

/// Schema written by the current encoder.
pub const CURRENT_SCHEMA: u32 = 2;

const RECORD_LENGTH: usize = 73;
/// Physical byte ceiling for the aggregate file.
pub const MAX_FILE_LENGTH: usize = CODEC.max_length();

const MAGIC: [u8; 4] = *b"MHST";
const OVERWORLD: i32 = 0;
const MIN_Y: f32 = -64.0;
const MAX_Y: f32 = 320.0;
const MAX_HEALTH: u8 = 20;
const COOLDOWN_PERIOD_TICKS: u8 = 20;
const MAX_DISTANT_TICKS: u16 = 600;

/// One persisted hostile mob. Path and planning generation are deliberately
/// absent: they are runtime-derived and re-planned on the first tick.
#[derive(Clone, Debug, PartialEq)]
pub struct HostileMob {
    pub id: u64,
    pub dimension: i32,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub on_ground: bool,
    pub yaw: f32,
    pub health: u8,
    pub attack_cooldown: u8,
    pub hurt_cooldown: u8,
    pub burn_cooldown: u8,
    pub has_target: bool,
    pub player_id: PlayerId,
    pub next_repath_ticks: u64,
    pub distant_ticks: u16,
    /// `0` is a nightcrawler, `1` a bone thrower.
    pub kind: u8,
}

/// A hostile-mob aggregate. Encoding borrows records and writes ascending IDs.
#[derive(Clone, Debug, PartialEq)]
pub struct HostileMobs {
    pub revision: u64,
    pub records: Vec<HostileMob>,
}

const CODEC: MobCodec<HostileMob, MAX_HOSTILE_MOBS> = MobCodec {
    name: "hostile",
    magic: MAGIC,
    schema: CURRENT_SCHEMA,
    stride: RECORD_LENGTH,
    id: |record| record.id,
    validate: validate_record,
    read: decode_record,
    write: append_record_slice,
};

impl HostileMob {
    pub fn validate(&self) -> StorageResult<()> {
        validate_record(self).map_err(|detail| corrupt("hostile record", detail))
    }
}

pub fn hostile_mobs_encoded_len(save: &HostileMobs) -> StorageResult<usize> {
    Ok(CODEC.prepare(save.revision, &save.records)?.len())
}

pub fn encode_hostile_mobs_into(save: &HostileMobs, dst: &mut [u8]) -> StorageResult<usize> {
    CODEC.prepare(save.revision, &save.records)?.write_into(dst)
}

pub fn encode(save: &HostileMobs) -> StorageResult<Vec<u8>> {
    CODEC.prepare(save.revision, &save.records)?.encode()
}

pub fn decode(data: &[u8]) -> StorageResult<HostileMobs> {
    let (revision, records) = CODEC.decode(data)?;
    Ok(HostileMobs { revision, records })
}

fn validate_record(record: &HostileMob) -> Result<(), String> {
    if record.id == 0 {
        return Err("zero hostile ID".to_owned());
    }
    if record.dimension != OVERWORLD {
        return Err(format!(
            "unsupported hostile dimension {}",
            record.dimension
        ));
    }
    for value in record.position {
        if !value.is_finite() {
            return Err("non-finite hostile position".to_owned());
        }
    }
    if record.position[1] < MIN_Y || record.position[1] >= MAX_Y {
        return Err(format!(
            "hostile position Y {} outside world",
            record.position[1]
        ));
    }
    for value in record.velocity {
        if !value.is_finite() {
            return Err("non-finite hostile velocity".to_owned());
        }
    }
    if !record.yaw.is_finite() {
        return Err("non-finite hostile yaw".to_owned());
    }
    if record.health == 0 || record.health > MAX_HEALTH {
        return Err(format!(
            "hostile health {} outside 1..{MAX_HEALTH}",
            record.health
        ));
    }
    for cooldown in [
        record.attack_cooldown,
        record.hurt_cooldown,
        record.burn_cooldown,
    ] {
        if cooldown > COOLDOWN_PERIOD_TICKS {
            return Err(format!(
                "hostile cooldown {cooldown} exceeds period {COOLDOWN_PERIOD_TICKS}"
            ));
        }
    }
    if record.distant_ticks > MAX_DISTANT_TICKS {
        return Err(format!(
            "hostile distant ticks {} exceeds limit {MAX_DISTANT_TICKS}",
            record.distant_ticks
        ));
    }
    if record.kind > 1 {
        return Err(format!(
            "hostile kind {} outside domain {{0,1}}",
            record.kind
        ));
    }
    if !record.has_target {
        if !record.player_id.is_zero() {
            return Err("hostile without target keeps player ID".to_owned());
        }
        return Ok(());
    }
    if !record.player_id.is_valid() {
        return Err("hostile target is not a valid UUIDv4".to_owned());
    }
    Ok(())
}

fn append_record_slice(writer: &mut SliceWriter<'_>, record: &HostileMob) {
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
    writer.u8(record.attack_cooldown);
    writer.u8(record.hurt_cooldown);
    writer.u8(record.burn_cooldown);
    writer.u8(u8::from(record.has_target));
    writer.bytes(&record.player_id.to_bytes());
    writer.u64(record.next_repath_ticks);
    writer.u16(record.distant_ticks);
    writer.u8(record.kind);
}

fn decode_record(reader: &mut ByteReader<'_>) -> Result<HostileMob, String> {
    let id = reader
        .u64()
        .map_err(|detail| format!("hostile ID: {detail}"))?;
    let dimension = reader
        .u32()
        .map_err(|detail| format!("hostile dimension: {detail}"))? as i32;
    let mut position = [0f32; 3];
    for value in &mut position {
        *value = reader
            .f32()
            .map_err(|detail| format!("hostile position: {detail}"))?;
    }
    let mut velocity = [0f32; 3];
    for value in &mut velocity {
        *value = reader
            .f32()
            .map_err(|detail| format!("hostile velocity: {detail}"))?;
    }
    let on_ground = reader
        .u8()
        .map_err(|detail| format!("hostile onGround: {detail}"))?;
    if on_ground > 1 {
        return Err(format!("hostile onGround {on_ground} is not a bool"));
    }
    let yaw = reader
        .f32()
        .map_err(|detail| format!("hostile yaw: {detail}"))?;
    let health = reader
        .u8()
        .map_err(|detail| format!("hostile health: {detail}"))?;
    let attack_cooldown = reader
        .u8()
        .map_err(|detail| format!("hostile attack cooldown: {detail}"))?;
    let hurt_cooldown = reader
        .u8()
        .map_err(|detail| format!("hostile hurt cooldown: {detail}"))?;
    let burn_cooldown = reader
        .u8()
        .map_err(|detail| format!("hostile burn cooldown: {detail}"))?;
    let has_target = reader
        .u8()
        .map_err(|detail| format!("hostile hasTarget: {detail}"))?;
    if has_target > 1 {
        return Err(format!("hostile hasTarget {has_target} is not a bool"));
    }
    let player_id = PlayerId::from_bytes(
        reader
            .array::<16>()
            .map_err(|detail| format!("hostile player ID: {detail}"))?,
    );
    let next_repath_ticks = reader
        .u64()
        .map_err(|detail| format!("hostile next repath: {detail}"))?;
    let distant_ticks = reader
        .u16()
        .map_err(|detail| format!("hostile distant ticks: {detail}"))?;
    let kind = reader
        .u8()
        .map_err(|detail| format!("hostile kind: {detail}"))?;
    let record = HostileMob {
        id,
        dimension,
        position,
        velocity,
        on_ground: on_ground == 1,
        yaw,
        health,
        attack_cooldown,
        hurt_cooldown,
        burn_cooldown,
        has_target: has_target == 1,
        player_id,
        next_repath_ticks,
        distant_ticks,
        kind,
    };
    validate_record(&record)?;
    Ok(record)
}
