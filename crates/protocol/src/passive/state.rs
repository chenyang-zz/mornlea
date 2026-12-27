use super::despawn::MAX_PASSIVE_RECORDS;
use super::id::{self, PASSIVE_ID_WIRE_BYTES, PassiveId};
use crate::batch::ByteCountBatch;
use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;

pub const MAX_PASSIVE_STATE_RECORDS: u8 = MAX_PASSIVE_RECORDS;

pub const PASSIVE_STATE_WIRE_BYTES: usize = PASSIVE_ID_WIRE_BYTES + 12 + 12 + 4 + 1;

pub const PASSIVE_STATE_MAX_WIRE_BYTES: usize =
    9 + MAX_PASSIVE_STATE_RECORDS as usize * PASSIVE_STATE_WIRE_BYTES;

const BATCH_HEADER_WIRE_BYTES: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassiveStateRecord {
    pub id: PassiveId,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub yaw: f32,
    pub health: u8,
}

impl PassiveStateRecord {
    fn valid(&self) -> Result<(), ProtocolError> {
        if !self
            .position
            .iter()
            .chain(self.velocity.iter())
            .all(|value| value.is_finite())
            || !self.yaw.is_finite()
        {
            return Err(ProtocolError::InvalidFloat);
        }
        if self.health == 0 || self.health > crate::combat_hit::MAX_HEALTH {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassiveState {
    pub server_tick: u64,
    pub states: Vec<PassiveStateRecord>,
}

impl PassiveState {
    pub const PACKET_ID: u32 = 27;

    pub fn new(server_tick: u64, states: Vec<PassiveStateRecord>) -> Result<Self, ProtocolError> {
        let batch = Self {
            server_tick,
            states,
        };
        batch.valid()?;
        Ok(batch)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.states.is_empty() || self.states.len() > MAX_PASSIVE_STATE_RECORDS as usize {
            return Err(ProtocolError::InvalidRange);
        }
        let mut previous: Option<PassiveId> = None;
        for record in &self.states {
            record.valid()?;
            if previous.is_some_and(|last| last >= record.id) {
                return Err(ProtocolError::InvalidRange);
            }
            previous = Some(record.id);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let records = self
            .states
            .len()
            .checked_mul(PASSIVE_STATE_WIRE_BYTES)
            .ok_or(ProtocolError::Allocation)?;
        BATCH_HEADER_WIRE_BYTES
            .checked_add(records)
            .ok_or(ProtocolError::Allocation)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.server_tick);
            writer.u8(self.states.len() as u8);
            for record in &self.states {
                id::write_into(record.id, writer);
                for value in record.position {
                    writer.f32(value);
                }
                for value in record.velocity {
                    writer.f32(value);
                }
                writer.f32(record.yaw);
                writer.u8(record.health);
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
        let batch = ByteCountBatch::read(&mut decoder, MAX_PASSIVE_STATE_RECORDS)?;
        batch.require_records(&decoder, PASSIVE_STATE_WIRE_BYTES)?;
        let mut states = Vec::with_capacity(batch.count as usize);
        for _ in 0..batch.count {
            let id = id::read(&mut decoder)?;
            let mut position = [0f32; 3];
            for value in &mut position {
                *value = decoder.f32()?;
            }
            let mut velocity = [0f32; 3];
            for value in &mut velocity {
                *value = decoder.f32()?;
            }
            let yaw = decoder.f32()?;
            let health = decoder.u8()?;
            states.push(PassiveStateRecord {
                id,
                position,
                velocity,
                yaw,
                health,
            });
        }
        decoder.done()?;
        Self::new(batch.server_tick, states)
    }
}
