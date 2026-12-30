use super::id::{self, HOSTILE_ID_WIRE_BYTES, HostileId};
use super::spawn::{HOSTILE_KIND_BONE_THROWER, HOSTILE_KIND_CREEPER, HOSTILE_KIND_NIGHTWALKER};
use crate::batch::ByteCountBatch;
use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;

pub const HOSTILE_STATE_MAX_RECORDS: u8 = 64;

pub const HOSTILE_STATE_WIRE_BYTES: usize = HOSTILE_ID_WIRE_BYTES + 12 + 12 + 4 + 1 + 1;

const BATCH_HEADER_WIRE_BYTES: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostileStateRecord {
    pub id: HostileId,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub yaw: f32,
    pub health: u8,
    pub kind: u8,
}

impl HostileStateRecord {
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
        if !matches!(
            self.kind,
            HOSTILE_KIND_NIGHTWALKER | HOSTILE_KIND_BONE_THROWER | HOSTILE_KIND_CREEPER
        ) {
            return Err(ProtocolError::InvalidEnum);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostileState {
    pub server_tick: u64,
    pub states: Vec<HostileStateRecord>,
}

impl HostileState {
    pub const PACKET_ID: u32 = 23;

    pub fn new(server_tick: u64, states: Vec<HostileStateRecord>) -> Result<Self, ProtocolError> {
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
        if self.states.is_empty() || self.states.len() > HOSTILE_STATE_MAX_RECORDS as usize {
            return Err(ProtocolError::InvalidRange);
        }
        let mut previous: Option<HostileId> = None;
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
            .checked_mul(HOSTILE_STATE_WIRE_BYTES)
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
                writer.u8(record.kind);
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
        let batch = ByteCountBatch::read(&mut decoder, HOSTILE_STATE_MAX_RECORDS)?;
        batch.require_records(&decoder, HOSTILE_STATE_WIRE_BYTES)?;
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
            let kind = decoder.u8()?;
            states.push(HostileStateRecord {
                id,
                position,
                velocity,
                yaw,
                health,
                kind,
            });
        }
        decoder.done()?;
        Self::new(batch.server_tick, states)
    }
}
