use super::id::{self, PASSIVE_ID_WIRE_BYTES, PassiveId};
use crate::batch::ByteCountBatch;
use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;

pub const MAX_PASSIVE_RECORDS: u8 = 64;

pub const PASSIVE_DESPAWN_WIRE_BYTES: usize = PASSIVE_ID_WIRE_BYTES + 1;

pub const PASSIVE_DESPAWN_MAX_WIRE_BYTES: usize =
    9 + MAX_PASSIVE_RECORDS as usize * PASSIVE_DESPAWN_WIRE_BYTES;

const BATCH_HEADER_WIRE_BYTES: usize = 9;

pub const PASSIVE_DESPAWN_VANISHED: u8 = 0;
pub const PASSIVE_DESPAWN_DIED: u8 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PassiveDespawnRecord {
    pub id: PassiveId,
    pub reason: u8,
}

impl PassiveDespawnRecord {
    fn valid(&self) -> Result<(), ProtocolError> {
        if self.reason != PASSIVE_DESPAWN_VANISHED && self.reason != PASSIVE_DESPAWN_DIED {
            return Err(ProtocolError::InvalidEnum);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PassiveDespawn {
    pub server_tick: u64,
    pub despawns: Vec<PassiveDespawnRecord>,
}

impl PassiveDespawn {
    pub const PACKET_ID: u32 = 28;

    pub fn new(
        server_tick: u64,
        despawns: Vec<PassiveDespawnRecord>,
    ) -> Result<Self, ProtocolError> {
        let batch = Self {
            server_tick,
            despawns,
        };
        batch.valid()?;
        Ok(batch)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.despawns.is_empty() || self.despawns.len() > MAX_PASSIVE_RECORDS as usize {
            return Err(ProtocolError::InvalidRange);
        }
        let mut previous: Option<PassiveId> = None;
        for record in &self.despawns {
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
            .despawns
            .len()
            .checked_mul(PASSIVE_DESPAWN_WIRE_BYTES)
            .ok_or(ProtocolError::Allocation)?;
        BATCH_HEADER_WIRE_BYTES
            .checked_add(records)
            .ok_or(ProtocolError::Allocation)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.server_tick);
            writer.u8(self.despawns.len() as u8);
            for record in &self.despawns {
                id::write_into(record.id, writer);
                writer.u8(record.reason);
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
        let batch = ByteCountBatch::read(&mut decoder, MAX_PASSIVE_RECORDS)?;
        batch.require_records(&decoder, PASSIVE_DESPAWN_WIRE_BYTES)?;
        let mut despawns = Vec::with_capacity(batch.count as usize);
        for _ in 0..batch.count {
            let id = id::read(&mut decoder)?;
            let reason = decoder.u8()?;
            despawns.push(PassiveDespawnRecord { id, reason });
        }
        decoder.done()?;
        Self::new(batch.server_tick, despawns)
    }
}
