use crate::batch::{UvarintCountBatch, strictly_increasing_ids};
use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::entity_id::{self, CompanionId};
use crate::error::ProtocolError;
use crate::varint::canonical_uvarint_length;
use domain::Dimension;

pub const MAX_COMPANION_STATES: u32 = 4;

pub const COMPANION_STATE_WIRE_BYTES: usize = 16 + 4 + 12 + 4 + 4 + 1;

pub const COMPANION_STATES_MAX_WIRE_BYTES: usize =
    8 + 1 + MAX_COMPANION_STATES as usize * COMPANION_STATE_WIRE_BYTES;

const BATCH_TICK_WIRE_BYTES: usize = 8;

const PITCH_LIMIT: f32 = std::f32::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompanionState {
    pub companion_id: CompanionId,
    pub dimension: Dimension,
    pub position: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub reset: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompanionStates {
    pub tick: u64,
    pub states: Vec<CompanionState>,
}

impl CompanionStates {
    pub const PACKET_ID: u32 = 18;

    pub fn new(tick: u64, states: Vec<CompanionState>) -> Result<Self, ProtocolError> {
        let batch = Self { tick, states };
        batch.valid()?;
        Ok(batch)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.states.is_empty() || self.states.len() > MAX_COMPANION_STATES as usize {
            return Err(ProtocolError::InvalidRange);
        }
        let mut ids = Vec::with_capacity(self.states.len());
        for record in &self.states {
            Self::record_valid(record)?;
            ids.push(record.companion_id.bytes());
        }
        if !strictly_increasing_ids(&ids) {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(())
    }

    fn record_valid(record: &CompanionState) -> Result<(), ProtocolError> {
        if record.dimension != Dimension::OVERWORLD {
            return Err(ProtocolError::InvalidEnum);
        }
        if !record.position.iter().all(|value| value.is_finite())
            || !record.yaw.is_finite()
            || !record.pitch.is_finite()
            || record.pitch.abs() > PITCH_LIMIT
        {
            return Err(ProtocolError::InvalidFloat);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let count = self.states.len();
        let records = count
            .checked_mul(COMPANION_STATE_WIRE_BYTES)
            .ok_or(ProtocolError::Allocation)?;
        BATCH_TICK_WIRE_BYTES
            .checked_add(canonical_uvarint_length(count as u32))
            .and_then(|length| length.checked_add(records))
            .ok_or(ProtocolError::Allocation)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.tick);
            writer.uvarint(self.states.len() as u32);
            for record in &self.states {
                writer.bytes(&record.companion_id.bytes());
                writer.i32(i32::from(record.dimension.get()));
                for value in record.position {
                    writer.f32(value);
                }
                writer.f32(record.yaw);
                writer.f32(record.pitch);
                writer.boolean(record.reset);
            }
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
        if payload.len() > COMPANION_STATES_MAX_WIRE_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }
        let batch = UvarintCountBatch::read(&mut decoder, MAX_COMPANION_STATES)?;
        batch.require_records(&decoder, COMPANION_STATE_WIRE_BYTES)?;
        let mut states = Vec::with_capacity(batch.count as usize);
        for _ in 0..batch.count {
            let companion_id = entity_id::read(&mut decoder)?;
            let dimension = Dimension::new(u8::try_from(decoder.i32()?).unwrap_or(u8::MAX))
                .map_err(|_| ProtocolError::InvalidEnum)?;
            let mut position = [0f32; 3];
            for value in &mut position {
                *value = decoder.f32()?;
            }
            let yaw = decoder.f32()?;
            let pitch = decoder.f32()?;
            let reset = decoder.boolean()?;
            states.push(CompanionState {
                companion_id,
                dimension,
                position,
                yaw,
                pitch,
                reset,
            });
        }
        decoder.done()?;
        Self::new(batch.server_tick, states)
    }
}
