use super::despawn::MAX_PRIMED_TNT_RECORDS;
use super::id::{self, PRIMED_TNT_ID_WIRE_BYTES, PrimedTntId};
use crate::batch::ByteCountBatch;
use crate::bytes::{ByteDecoder, publish_packet};
use crate::error::ProtocolError;

pub const PRIMED_TNT_STATE_WIRE_BYTES: usize = PRIMED_TNT_ID_WIRE_BYTES + 12 + 12 + 2;

pub const PRIMED_TNT_STATE_MAX_WIRE_BYTES: usize =
    9 + MAX_PRIMED_TNT_RECORDS as usize * PRIMED_TNT_STATE_WIRE_BYTES;

const BATCH_HEADER_WIRE_BYTES: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrimedTntStateRecord {
    pub id: PrimedTntId,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub fuse: u16,
}

impl PrimedTntStateRecord {
    fn valid(&self) -> Result<(), ProtocolError> {
        if !self.position.iter().all(|value| value.is_finite())
            || !self.velocity.iter().all(|value| value.is_finite())
        {
            return Err(ProtocolError::InvalidFloat);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrimedTntState {
    pub server_tick: u64,
    pub states: Vec<PrimedTntStateRecord>,
}

impl PrimedTntState {
    pub const PACKET_ID: u32 = 36;

    pub fn new(server_tick: u64, states: Vec<PrimedTntStateRecord>) -> Result<Self, ProtocolError> {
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
        if self.states.is_empty() || self.states.len() > MAX_PRIMED_TNT_RECORDS as usize {
            return Err(ProtocolError::InvalidRange);
        }
        for (index, record) in self.states.iter().enumerate() {
            record.valid()?;
            if index > 0 && self.states[index - 1].id >= record.id {
                return Err(ProtocolError::InvalidRange);
            }
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let records = self
            .states
            .len()
            .checked_mul(PRIMED_TNT_STATE_WIRE_BYTES)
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
                writer.u16(record.fuse);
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
        if payload.len() > PRIMED_TNT_STATE_MAX_WIRE_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }
        let mut decoder = ByteDecoder::new(payload);
        let batch = ByteCountBatch::read(&mut decoder, MAX_PRIMED_TNT_RECORDS)?;
        batch.require_records(&decoder, PRIMED_TNT_STATE_WIRE_BYTES)?;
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
            let fuse = decoder.u16()?;
            states.push(PrimedTntStateRecord {
                id,
                position,
                velocity,
                fuse,
            });
        }
        decoder.done()?;
        Self::new(batch.server_tick, states)
    }
}
