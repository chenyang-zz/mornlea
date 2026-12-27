use super::id::{self, PASSIVE_ID_WIRE_BYTES, PassiveId};
use crate::batch::ByteCountBatch;
use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use domain::Dimension;

pub const MAX_PASSIVE_SPAWN_RECORDS: u8 = 64;

pub const PASSIVE_SPAWN_WIRE_BYTES: usize = PASSIVE_ID_WIRE_BYTES + 4 + 12 + 4 + 1 + 1;

pub const PASSIVE_KIND_COW: u8 = 0;
pub const PASSIVE_KIND_CHICKEN: u8 = 1;

pub const PASSIVE_SPAWN_MAX_WIRE_BYTES: usize =
    9 + MAX_PASSIVE_SPAWN_RECORDS as usize * PASSIVE_SPAWN_WIRE_BYTES;

const BATCH_HEADER_WIRE_BYTES: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassiveSpawnRecord {
    pub id: PassiveId,
    pub dimension: Dimension,
    pub position: [f32; 3],
    pub yaw: f32,
    pub health: u8,
    pub kind: u8,
}

impl PassiveSpawnRecord {
    fn valid(&self) -> Result<(), ProtocolError> {
        if self.dimension != Dimension::OVERWORLD {
            return Err(ProtocolError::InvalidEnum);
        }
        if !self.position.iter().all(|value| value.is_finite()) || !self.yaw.is_finite() {
            return Err(ProtocolError::InvalidFloat);
        }
        if self.health == 0 || self.health > crate::combat_hit::MAX_HEALTH {
            return Err(ProtocolError::InvalidRange);
        }
        if self.kind != PASSIVE_KIND_COW && self.kind != PASSIVE_KIND_CHICKEN {
            return Err(ProtocolError::InvalidEnum);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassiveSpawn {
    pub server_tick: u64,
    pub spawns: Vec<PassiveSpawnRecord>,
}

impl PassiveSpawn {
    pub const PACKET_ID: u32 = 26;

    pub fn new(server_tick: u64, spawns: Vec<PassiveSpawnRecord>) -> Result<Self, ProtocolError> {
        let batch = Self {
            server_tick,
            spawns,
        };
        batch.valid()?;
        Ok(batch)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.spawns.is_empty() || self.spawns.len() > MAX_PASSIVE_SPAWN_RECORDS as usize {
            return Err(ProtocolError::InvalidRange);
        }
        let mut previous: Option<PassiveId> = None;
        for record in &self.spawns {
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
            .spawns
            .len()
            .checked_mul(PASSIVE_SPAWN_WIRE_BYTES)
            .ok_or(ProtocolError::Allocation)?;
        BATCH_HEADER_WIRE_BYTES
            .checked_add(records)
            .ok_or(ProtocolError::Allocation)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.server_tick);
            writer.u8(self.spawns.len() as u8);
            for record in &self.spawns {
                id::write_into(record.id, writer);
                writer.i32(i32::from(record.dimension.get()));
                for value in record.position {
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
        let batch = ByteCountBatch::read(&mut decoder, MAX_PASSIVE_SPAWN_RECORDS)?;
        batch.require_records(&decoder, PASSIVE_SPAWN_WIRE_BYTES)?;
        let mut spawns = Vec::with_capacity(batch.count as usize);
        for _ in 0..batch.count {
            let id = id::read(&mut decoder)?;
            let raw_dimension = decoder.i32()?;
            let dimension = match raw_dimension {
                0 => Dimension::OVERWORLD,
                1 => Dimension::DEPTHS,
                _ => return Err(ProtocolError::InvalidEnum),
            };
            let mut position = [0f32; 3];
            for value in &mut position {
                *value = decoder.f32()?;
            }
            let yaw = decoder.f32()?;
            let health = decoder.u8()?;
            let kind = decoder.u8()?;
            spawns.push(PassiveSpawnRecord {
                id,
                dimension,
                position,
                yaw,
                health,
                kind,
            });
        }
        decoder.done()?;
        Self::new(batch.server_tick, spawns)
    }
}
