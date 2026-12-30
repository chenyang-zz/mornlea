use super::id::{self, FALLING_BLOCK_ID_WIRE_BYTES, FallingBlockId};
use crate::batch::ByteCountBatch;
use crate::bytes::{ByteDecoder, publish_packet};
use crate::error::ProtocolError;

pub const MAX_FALLING_BLOCK_RECORDS: u8 = 128;

const _: () = assert!(MAX_FALLING_BLOCK_RECORDS as usize == domain::FALLING_BLOCK_BATCH_CAP);

pub const FALLING_BLOCK_DESPAWN_WIRE_BYTES: usize = FALLING_BLOCK_ID_WIRE_BYTES;

pub const FALLING_BLOCK_DESPAWN_MAX_WIRE_BYTES: usize =
    9 + MAX_FALLING_BLOCK_RECORDS as usize * FALLING_BLOCK_DESPAWN_WIRE_BYTES;

const BATCH_HEADER_WIRE_BYTES: usize = 9;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FallingBlockDespawn {
    pub server_tick: u64,
    pub ids: Vec<FallingBlockId>,
}

impl FallingBlockDespawn {
    pub const PACKET_ID: u32 = 34;

    pub fn new(server_tick: u64, ids: Vec<FallingBlockId>) -> Result<Self, ProtocolError> {
        let batch = Self { server_tick, ids };
        batch.valid()?;
        Ok(batch)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.ids.is_empty() || self.ids.len() > MAX_FALLING_BLOCK_RECORDS as usize {
            return Err(ProtocolError::InvalidRange);
        }
        if !crate::batch::strictly_increasing(&self.ids) {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let records = self
            .ids
            .len()
            .checked_mul(FALLING_BLOCK_DESPAWN_WIRE_BYTES)
            .ok_or(ProtocolError::Allocation)?;
        BATCH_HEADER_WIRE_BYTES
            .checked_add(records)
            .ok_or(ProtocolError::Allocation)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.server_tick);
            writer.u8(self.ids.len() as u8);
            for id in &self.ids {
                id::write_into(*id, writer);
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
        if payload.len() > FALLING_BLOCK_DESPAWN_MAX_WIRE_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }
        let mut decoder = ByteDecoder::new(payload);
        let batch = ByteCountBatch::read(&mut decoder, MAX_FALLING_BLOCK_RECORDS)?;
        batch.require_records(&decoder, FALLING_BLOCK_DESPAWN_WIRE_BYTES)?;
        let mut ids = Vec::with_capacity(batch.count as usize);
        for _ in 0..batch.count {
            ids.push(id::read(&mut decoder)?);
        }
        decoder.done()?;
        Self::new(batch.server_tick, ids)
    }
}
