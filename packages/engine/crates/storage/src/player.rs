//! Player records use the MCPL envelope.

use crate::bytes::{ByteReader, SliceWriter};
use crate::crc32c::crc32c_join;
use crate::error::{StorageError, StorageResult, corrupt};
use crate::identity::PlayerId;
use crate::items::{BACKPACK_SLOTS, HOTBAR_SLOTS, Inventory, ItemStack};

mod validation;
use validation::validate_save;

/// Fixed MCPL envelope header length.
pub const ENVELOPE_LENGTH: usize = 36;
/// Decode allocation ceiling for one player payload.
pub const MAX_PAYLOAD: usize = 1 << 20;

const CRC_OFFSET: usize = ENVELOPE_LENGTH - 4;
const STACK_BYTES: usize = 5;
const HOTBAR_BYTES: usize = 1 + HOTBAR_SLOTS * STACK_BYTES;
const BACKPACK_BYTES: usize = BACKPACK_SLOTS * STACK_BYTES;
const HEALTH_BYTES: usize = 1;
const HUNGER_BYTES: usize = 1 + 2 + 2;
const RESPAWN_BYTES: usize = 1 + 12 + 4;
const ARMOR_BYTES: usize = 4 * STACK_BYTES;

const MAGIC: [u8; 4] = *b"MCPL";
const FIXED_WITHOUT_NAME_AND_SAFE: usize = 4
    + 16
    + 8
    + 1
    + HOTBAR_BYTES
    + BACKPACK_BYTES
    + HEALTH_BYTES
    + HUNGER_BYTES
    + RESPAWN_BYTES
    + ARMOR_BYTES;
const MAX_HEALTH: u8 = 20;
const MAX_HUNGER: u8 = 20;
const SATURATION_MILLI_PER_POINT: u16 = 1000;
const OVERWORLD: i32 = 0;
const DEPTHS: i32 = 1;

/// A player location: dimension plus world coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerLocation {
    pub dimension: i32,
    pub position: [f32; 3],
}

/// A player save request.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSave {
    pub player_id: PlayerId,
    pub revision: u64,
    pub display_name: String,
    pub current: PlayerLocation,
    pub yaw: f32,
    pub pitch: f32,
    pub safe: Option<PlayerLocation>,
    pub inventory: Inventory,
    pub health: u8,
    pub hunger: u8,
    pub saturation_milli: u16,
    pub exhaustion_milli: u16,
    pub respawn_present: bool,
    pub respawn_position: [f32; 3],
    pub respawn_dimension: i32,
    pub armor: [ItemStack; 4],
}

/// Reports the exact on-disk byte length for a valid player save.
pub fn encoded_len(save: &PlayerSave) -> StorageResult<usize> {
    validate_save(save)?;
    let payload = payload_len(save)?;
    if payload > MAX_PAYLOAD {
        return Err(corrupt(
            "player payload",
            format!("{payload} exceeds limit {MAX_PAYLOAD}"),
        ));
    }
    ENVELOPE_LENGTH
        .checked_add(payload)
        .ok_or_else(|| corrupt("player record", "length overflows"))
}

/// Writes a complete MCPL record into `dst`, preserving any tail beyond
/// the returned length.
pub fn encode_into(save: &PlayerSave, dst: &mut [u8]) -> StorageResult<usize> {
    validate_save(save)?;
    let payload = payload_len(save)?;
    if payload > MAX_PAYLOAD {
        return Err(corrupt(
            "player payload",
            format!("{payload} exceeds limit {MAX_PAYLOAD}"),
        ));
    }
    let needed = ENVELOPE_LENGTH
        .checked_add(payload)
        .ok_or_else(|| corrupt("player record", "length overflows"))?;
    if dst.len() < needed {
        return Err(StorageError::OutputTooSmall {
            needed,
            available: dst.len(),
        });
    }
    {
        let mut writer = SliceWriter::new(&mut dst[..needed]);
        writer.bytes(&MAGIC);
        writer.bytes(&save.player_id.to_bytes());
        writer.u64(save.revision);
        writer.u32(payload as u32);
        writer.u32(0);
        write_payload(&mut writer, save);
        debug_assert_eq!(writer.pos(), needed);
    }
    let checksum = crc32c_join(&[&dst[MAGIC.len()..CRC_OFFSET], &dst[ENVELOPE_LENGTH..needed]]);
    SliceWriter::new(&mut dst[..needed]).patch_u32(CRC_OFFSET, checksum);
    Ok(needed)
}

/// Encodes one player as the MCPL envelope.
pub fn encode(save: &PlayerSave) -> StorageResult<Vec<u8>> {
    let needed = encoded_len(save)?;
    let mut buf = vec![0u8; needed];
    encode_into(save, &mut buf)?;
    Ok(buf)
}

/// Decodes and validates one player.
///
/// `want_id` must be the requested player identity: a file for a different
/// player is rejected rather than silently loaded.
pub fn decode(want_id: PlayerId, data: &[u8]) -> StorageResult<PlayerSave> {
    if !want_id.is_valid() {
        return Err(corrupt("player ID", "requested identity is not a UUIDv4"));
    }
    let mut envelope = ByteReader::new(data);
    let magic = envelope
        .array::<4>()
        .map_err(|detail| corrupt("player envelope magic", detail))?;
    if magic != MAGIC {
        return Err(corrupt("player envelope magic", "unexpected magic"));
    }
    let mut player_id = [0u8; 16];
    player_id.copy_from_slice(
        &envelope
            .array::<16>()
            .map_err(|detail| corrupt("player ID", detail))?,
    );
    let player_id = PlayerId::from_bytes(player_id);
    if !player_id.is_valid() || player_id != want_id {
        return Err(corrupt("player ID", "does not match request"));
    }
    let revision = envelope
        .u64()
        .map_err(|detail| corrupt("player revision", detail))?;
    if revision == 0 {
        return Err(corrupt("player revision", "zero revision"));
    }
    let payload_length = envelope
        .u32()
        .map_err(|detail| corrupt("player payload length", detail))?
        as usize;
    if payload_length > MAX_PAYLOAD {
        return Err(corrupt(
            "player payload length",
            format!("{payload_length} exceeds limit {MAX_PAYLOAD}"),
        ));
    }
    let want_crc = envelope
        .u32()
        .map_err(|detail| corrupt("player CRC32C", detail))?;
    if envelope.remaining() != payload_length {
        return Err(corrupt("player payload length", "does not match envelope"));
    }
    let payload = envelope
        .take_bytes(payload_length)
        .map_err(|detail| corrupt("player payload", detail))?;
    if crc32c_join(&[&data[MAGIC.len()..CRC_OFFSET], payload]) != want_crc {
        return Err(corrupt("player CRC32C", "checksum mismatch"));
    }
    let save = decode_payload(player_id, revision, payload)?;
    validate_save(&save)?;
    Ok(save)
}

fn payload_len(save: &PlayerSave) -> StorageResult<usize> {
    let name_len = save.display_name.len();
    let mut len = FIXED_WITHOUT_NAME_AND_SAFE
        .checked_add(name_len)
        .ok_or_else(|| corrupt("player payload", "length overflows"))?;
    if save.safe.is_some() {
        len = len
            .checked_add(16)
            .ok_or_else(|| corrupt("player payload", "length overflows"))?;
    }
    Ok(len)
}

fn write_payload(writer: &mut SliceWriter<'_>, save: &PlayerSave) {
    let name = save.display_name.as_bytes();
    writer.u32(name.len() as u32);
    writer.bytes(name);
    write_location(writer, &save.current);
    writer.f32(save.yaw);
    writer.f32(save.pitch);
    match &save.safe {
        None => writer.u8(0),
        Some(safe) => {
            writer.u8(1);
            write_location(writer, safe);
        }
    }
    write_hotbar(writer, &save.inventory.hotbar);
    for stack in &save.inventory.backpack {
        write_stack(writer, stack);
    }
    writer.u8(save.health);
    writer.u8(save.hunger);
    writer.u16(save.saturation_milli);
    writer.u16(save.exhaustion_milli);
    if !save.respawn_present {
        writer.zeroes(RESPAWN_BYTES);
    } else {
        writer.u8(1);
        for value in save.respawn_position {
            writer.f32(value);
        }
        writer.u32(save.respawn_dimension as u32);
    }
    for stack in &save.armor {
        write_stack(writer, stack);
    }
}

fn write_location(writer: &mut SliceWriter<'_>, location: &PlayerLocation) {
    writer.u32(location.dimension as u32);
    for value in location.position {
        writer.f32(value);
    }
}

fn write_hotbar(writer: &mut SliceWriter<'_>, hotbar: &crate::items::Hotbar) {
    writer.u8(hotbar.selected);
    for stack in &hotbar.slots {
        write_stack(writer, stack);
    }
}

fn write_stack(writer: &mut SliceWriter<'_>, stack: &ItemStack) {
    writer.u16(stack.item);
    writer.u8(stack.count);
    writer.u16(stack.durability);
}

fn decode_payload(player_id: PlayerId, revision: u64, data: &[u8]) -> StorageResult<PlayerSave> {
    let mut reader = ByteReader::new(data);
    let name_length = reader
        .u32()
        .map_err(|detail| corrupt("player name length", detail))? as usize;
    if name_length > data.len().saturating_sub(4) {
        return Err(corrupt("player name length", "does not match payload"));
    }
    let name_end = 4 + name_length;
    let tail_length =
        HOTBAR_BYTES + BACKPACK_BYTES + HEALTH_BYTES + HUNGER_BYTES + RESPAWN_BYTES + ARMOR_BYTES;
    if data.len().saturating_sub(name_end) < 16 + 8 + 1 + tail_length {
        return Err(corrupt(
            "player payload",
            "shorter than the fixed payload fields",
        ));
    }
    let safe_flag = data[name_end + 16 + 8];
    let safe_length = match safe_flag {
        0 => 0,
        1 => 16,
        other => return Err(corrupt("player safe flag", format!("invalid flag {other}"))),
    };
    let expected_length = name_end + 16 + 8 + 1 + safe_length + tail_length;
    if data.len() != expected_length {
        return Err(corrupt(
            "player payload length",
            format!("{}, want {expected_length}", data.len()),
        ));
    }
    let display_name = String::from_utf8(
        reader
            .take_bytes(name_length)
            .map_err(|detail| corrupt("player name", detail))?
            .to_vec(),
    )
    .map_err(|_| corrupt("player name", "not valid UTF-8"))?;
    let current = decode_location(&mut reader)
        .map_err(|detail| corrupt("player current location", detail))?;
    let yaw = reader
        .f32()
        .map_err(|detail| corrupt("player yaw", detail))?;
    let pitch = reader
        .f32()
        .map_err(|detail| corrupt("player pitch", detail))?;
    let safe = match reader
        .u8()
        .map_err(|detail| corrupt("player safe flag", detail))?
    {
        0 => None,
        1 => Some(
            decode_location(&mut reader)
                .map_err(|detail| corrupt("player safe location", detail))?,
        ),
        other => return Err(corrupt("player safe flag", format!("invalid flag {other}"))),
    };
    let mut dto = PlayerSave {
        player_id,
        revision,
        display_name,
        current,
        yaw,
        pitch,
        safe,
        inventory: Inventory::default(),
        health: 0,
        hunger: 0,
        saturation_milli: 0,
        exhaustion_milli: 0,
        respawn_present: false,
        respawn_position: [0.; 3],
        respawn_dimension: 0,
        armor: [ItemStack::default(); 4],
    };
    dto.inventory.hotbar.selected = reader
        .u8()
        .map_err(|detail| corrupt("player hotbar selection", detail))?;
    for slot in &mut dto.inventory.hotbar.slots {
        *slot =
            decode_stack(&mut reader).map_err(|detail| corrupt("player hotbar slot", detail))?;
    }
    for slot in &mut dto.inventory.backpack {
        *slot =
            decode_stack(&mut reader).map_err(|detail| corrupt("player backpack slot", detail))?;
    }
    dto.health = reader
        .u8()
        .map_err(|detail| corrupt("player health", detail))?;
    dto.hunger = reader
        .u8()
        .map_err(|detail| corrupt("player hunger", detail))?;
    dto.saturation_milli = reader
        .u16()
        .map_err(|detail| corrupt("player saturation", detail))?;
    dto.exhaustion_milli = reader
        .u16()
        .map_err(|detail| corrupt("player exhaustion", detail))?;
    match reader
        .u8()
        .map_err(|detail| corrupt("player respawn flag", detail))?
    {
        0 => {
            reader
                .take_bytes(RESPAWN_BYTES - 1)
                .map_err(|detail| corrupt("player respawn point", detail))?;
        }
        1 => {
            for value in &mut dto.respawn_position {
                *value = reader
                    .f32()
                    .map_err(|detail| corrupt("player respawn position", detail))?;
            }
            dto.respawn_present = true;
            dto.respawn_dimension = reader
                .u32()
                .map_err(|detail| corrupt("player respawn dimension", detail))?
                as i32;
        }
        other => {
            return Err(corrupt(
                "player respawn flag",
                format!("invalid flag {other}"),
            ));
        }
    }
    for slot in &mut dto.armor {
        *slot = decode_stack(&mut reader).map_err(|detail| corrupt("player armor slot", detail))?;
    }
    if reader.remaining() != 0 {
        return Err(corrupt("player payload", "trailing bytes"));
    }
    Ok(dto)
}

fn decode_location(reader: &mut ByteReader<'_>) -> Result<PlayerLocation, String> {
    let dimension = reader
        .u32()
        .map_err(|detail| format!("player dimension: {detail}"))? as i32;
    let mut position = [0f32; 3];
    for value in &mut position {
        *value = reader
            .f32()
            .map_err(|detail| format!("player position: {detail}"))?;
    }
    Ok(PlayerLocation {
        dimension,
        position,
    })
}

fn decode_stack(reader: &mut ByteReader<'_>) -> Result<ItemStack, String> {
    let item = reader
        .u16()
        .map_err(|detail| format!("player item: {detail}"))?;
    let count = reader
        .u8()
        .map_err(|detail| format!("player count: {detail}"))?;
    let durability = reader
        .u16()
        .map_err(|detail| format!("player durability: {detail}"))?;
    Ok(ItemStack {
        item,
        count,
        durability,
    })
}

#[cfg(test)]
mod tests;
