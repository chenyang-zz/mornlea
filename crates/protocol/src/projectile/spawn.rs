use super::despawn::MAX_PROJECTILE_RECORDS;
use super::id::{self, PROJECTILE_ID_WIRE_BYTES, ProjectileId};
use crate::batch::ByteCountBatch;
use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use domain::Dimension;

pub const PROJECTILE_SPAWN_WIRE_BYTES: usize = PROJECTILE_ID_WIRE_BYTES + 1 + 4 + 12 + 12;

pub const PROJECTILE_SPAWN_MAX_WIRE_BYTES: usize =
    9 + MAX_PROJECTILE_RECORDS as usize * PROJECTILE_SPAWN_WIRE_BYTES;

pub const PROJECTILE_KIND_SHARD: u8 = 0;
pub const PROJECTILE_KIND_ARROW: u8 = 1;

const BATCH_HEADER_WIRE_BYTES: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileSpawnRecord {
    pub id: ProjectileId,
    pub kind: u8,
    pub dimension: Dimension,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
}

impl ProjectileSpawnRecord {
    fn valid(&self) -> Result<(), ProtocolError> {
        if self.kind != PROJECTILE_KIND_SHARD && self.kind != PROJECTILE_KIND_ARROW {
            return Err(ProtocolError::InvalidEnum);
        }
        if !self.position.iter().all(|value| value.is_finite())
            || !self.velocity.iter().all(|value| value.is_finite())
        {
            return Err(ProtocolError::InvalidFloat);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileSpawn {
    pub server_tick: u64,
    pub spawns: Vec<ProjectileSpawnRecord>,
}

impl ProjectileSpawn {
    pub const PACKET_ID: u32 = 29;

    pub fn new(
        server_tick: u64,
        spawns: Vec<ProjectileSpawnRecord>,
    ) -> Result<Self, ProtocolError> {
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
        if self.spawns.is_empty() || self.spawns.len() > MAX_PROJECTILE_RECORDS as usize {
            return Err(ProtocolError::InvalidRange);
        }
        for (index, record) in self.spawns.iter().enumerate() {
            record.valid()?;
            if index > 0 && self.spawns[index - 1].id >= record.id {
                return Err(ProtocolError::InvalidRange);
            }
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let records = self
            .spawns
            .len()
            .checked_mul(PROJECTILE_SPAWN_WIRE_BYTES)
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
                writer.u8(record.kind);
                writer.i32(i32::from(record.dimension.get()));
                for value in record.position {
                    writer.f32(value);
                }
                for value in record.velocity {
                    writer.f32(value);
                }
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
        if payload.len() > PROJECTILE_SPAWN_MAX_WIRE_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }
        let mut decoder = ByteDecoder::new(payload);
        let batch = ByteCountBatch::read(&mut decoder, MAX_PROJECTILE_RECORDS)?;
        batch.require_records(&decoder, PROJECTILE_SPAWN_WIRE_BYTES)?;
        let mut spawns = Vec::with_capacity(batch.count as usize);
        for _ in 0..batch.count {
            let id = id::read(&mut decoder)?;
            let kind = decoder.u8()?;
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
            let mut velocity = [0f32; 3];
            for value in &mut velocity {
                *value = decoder.f32()?;
            }
            spawns.push(ProjectileSpawnRecord {
                id,
                kind,
                dimension,
                position,
                velocity,
            });
        }
        decoder.done()?;
        Self::new(batch.server_tick, spawns)
    }
}
