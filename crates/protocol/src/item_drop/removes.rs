use super::id::{self, DROP_ID_WIRE_BYTES, DropId, MAX_ITEM_DROP_BATCH};
use crate::batch::{UvarintCountBatch, strictly_increasing};
use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use crate::varint::canonical_uvarint_length;

const BATCH_TICK_WIRE_BYTES: usize = 8;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemDropRemoves {
    pub server_tick: u64,
    pub ids: Vec<DropId>,
}

impl ItemDropRemoves {
    pub const PACKET_ID: u32 = 12;

    pub fn new(server_tick: u64, ids: Vec<DropId>) -> Result<Self, ProtocolError> {
        let batch = Self { server_tick, ids };
        batch.valid()?;
        Ok(batch)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.ids.is_empty() || self.ids.len() > MAX_ITEM_DROP_BATCH as usize {
            return Err(ProtocolError::InvalidRange);
        }
        if !strictly_increasing(&self.ids) {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let count = self.ids.len();
        let records = count
            .checked_mul(DROP_ID_WIRE_BYTES)
            .ok_or(ProtocolError::Allocation)?;
        BATCH_TICK_WIRE_BYTES
            .checked_add(canonical_uvarint_length(count as u32))
            .and_then(|length| length.checked_add(records))
            .ok_or(ProtocolError::Allocation)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.server_tick);
            writer.uvarint(self.ids.len() as u32);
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
        let mut decoder = ByteDecoder::new(payload);
        let batch = UvarintCountBatch::read(&mut decoder, MAX_ITEM_DROP_BATCH)?;
        batch.require_minimum_records(&decoder, DROP_ID_WIRE_BYTES)?;
        let mut ids = Vec::with_capacity(batch.count as usize);
        for _ in 0..batch.count {
            ids.push(id::read(&mut decoder)?);
        }
        decoder.done()?;
        Self::new(batch.server_tick, ids)
    }
}
