use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::entity_id::{self, CompanionId, valid_companion_name};
use crate::error::ProtocolError;
use crate::varint::canonical_uvarint_length;
use domain::Dimension;

pub const COMPANION_SPAWN_MAX_WIRE_BYTES: usize = 16 + 130 + 8 + 4 + 12 + 4 + 4;

const COMPANION_NAME_MAX_BYTES: usize = 128;

const COMPANION_NAME_MAX_RUNES: usize = 32;

const PITCH_LIMIT: f32 = std::f32::consts::FRAC_PI_2;

const SPAWN_FIXED_WIRE_BYTES: usize = 16 + 8 + 4 + 12 + 4 + 4;

#[derive(Clone, Debug, PartialEq)]
pub struct CompanionSpawn {
    pub companion_id: CompanionId,
    pub name: String,
    pub tick: u64,
    pub dimension: Dimension,
    pub position: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

impl CompanionSpawn {
    pub const PACKET_ID: u32 = 17;

    pub fn new(
        companion_id: CompanionId,
        name: String,
        tick: u64,
        dimension: Dimension,
        position: [f32; 3],
        yaw: f32,
        pitch: f32,
    ) -> Result<Self, ProtocolError> {
        let spawn = Self {
            companion_id,
            name,
            tick,
            dimension,
            position,
            yaw,
            pitch,
        };
        spawn.valid()?;
        Ok(spawn)
    }

    pub fn companion_id(&self) -> CompanionId {
        self.companion_id
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if !valid_companion_name(&self.name) {
            return Err(ProtocolError::InvalidString);
        }
        if self.dimension != Dimension::OVERWORLD {
            return Err(ProtocolError::InvalidEnum);
        }
        if !self.position.iter().all(|value| value.is_finite())
            || !self.yaw.is_finite()
            || !self.pitch.is_finite()
            || self.pitch.abs() > PITCH_LIMIT
        {
            return Err(ProtocolError::InvalidFloat);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        spawn_wire_len(&self.name)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.bytes(&self.companion_id.bytes());
            writer.uvarint(companion_name_prefix_len(&self.name));
            writer.bytes(self.name.as_bytes());
            writer.u64(self.tick);
            writer.i32(i32::from(self.dimension.get()));
            for value in self.position {
                writer.f32(value);
            }
            writer.f32(self.yaw);
            writer.f32(self.pitch);
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        let length = self.encoded_len()?;
        let mut wire = vec![0u8; length];
        let written = self.encode_into(&mut wire)?;
        wire.truncate(written);
        Ok(wire)
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ProtocolError> {
        let mut decoder = ByteDecoder::new(payload);
        if payload.len() > COMPANION_SPAWN_MAX_WIRE_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }
        let companion_id = entity_id::read(&mut decoder)?;
        let name = decoder.string(COMPANION_NAME_MAX_BYTES, COMPANION_NAME_MAX_RUNES)?;
        let tick = decoder.u64()?;
        let dimension = Dimension::new(u8::try_from(decoder.i32()?).unwrap_or(u8::MAX))
            .map_err(|_| ProtocolError::InvalidEnum)?;
        let mut position = [0f32; 3];
        for value in &mut position {
            *value = decoder.f32()?;
        }
        let yaw = decoder.f32()?;
        let pitch = decoder.f32()?;
        decoder.done()?;
        Self::new(companion_id, name, tick, dimension, position, yaw, pitch)
    }
}

fn spawn_wire_len(name: &str) -> Result<usize, ProtocolError> {
    canonical_uvarint_length(companion_name_prefix_len(name))
        .checked_add(name.len())
        .and_then(|length| length.checked_add(SPAWN_FIXED_WIRE_BYTES))
        .ok_or(ProtocolError::Allocation)
}

fn companion_name_prefix_len(name: &str) -> u32 {
    u32::try_from(name.len()).expect("validated companion name fits its length prefix")
}
