use super::{chunk_block_index, chunk_of, inside_world, registered_block};
use crate::bytes::publish_packet;
use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use crate::varint::canonical_uvarint_length;
use domain::Dimension;

/// Maximum block changes per payload; zero changes are valid.
pub const MAX_BLOCK_CHANGES: u32 = 4096;

const BLOCK_CHANGE_WIRE_BYTES: usize = 4 + 4 + 4 + 2;

const BLOCK_CHANGES_HEADER_BYTES: usize = 4 + 4 + 4 + 8 + 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockChange {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block: u16,
}

/// Chunk-scoped block writes for one revision step; positions are absolute world coordinates sorted by chunk block index.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockChanges {
    pub dimension: Dimension,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub base_revision: u64,
    pub new_revision: u64,
    pub changes: Vec<BlockChange>,
}

impl BlockChanges {
    pub const PACKET_ID: u32 = 1;

    pub fn new(
        dimension: Dimension,
        chunk_x: i32,
        chunk_z: i32,
        base_revision: u64,
        new_revision: u64,
        changes: Vec<BlockChange>,
    ) -> Result<Self, ProtocolError> {
        let changes = Self {
            dimension,
            chunk_x,
            chunk_z,
            base_revision,
            new_revision,
            changes,
        };
        changes.valid()?;
        Ok(changes)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.base_revision == 0
            || self.base_revision == u64::MAX
            || self.new_revision != self.base_revision + 1
            || self.changes.len() > MAX_BLOCK_CHANGES as usize
        {
            return Err(ProtocolError::InvalidRange);
        }
        for change in &self.changes {
            if !registered_block(change.block) {
                return Err(ProtocolError::InvalidEnum);
            }
            if !inside_world(change.y) {
                return Err(ProtocolError::InvalidRange);
            }
            if chunk_of(change.x, change.z) != (self.chunk_x, self.chunk_z) {
                return Err(ProtocolError::InvalidRange);
            }
        }
        if self.changes.windows(2).any(|pair| {
            let left = pair[0];
            let right = pair[1];
            chunk_block_index(left.x, left.y, left.z)
                >= chunk_block_index(right.x, right.y, right.z)
        }) {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let count = self.changes.len();
        let records = count
            .checked_mul(BLOCK_CHANGE_WIRE_BYTES)
            .ok_or(ProtocolError::Allocation)?;
        let length = BLOCK_CHANGES_HEADER_BYTES
            .checked_add(canonical_uvarint_length(count as u32))
            .and_then(|length| length.checked_add(records))
            .ok_or(ProtocolError::Allocation)?;
        Ok(length)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer: &mut SliceWriter<'_>| {
            writer.i32(i32::from(self.dimension.get()));
            writer.i32(self.chunk_x);
            writer.i32(self.chunk_z);
            writer.u64(self.base_revision);
            writer.u64(self.new_revision);
            writer.uvarint(self.changes.len() as u32);
            for change in &self.changes {
                writer.i32(change.x);
                writer.i32(change.y);
                writer.i32(change.z);
                writer.u16(change.block);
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
        let dimension = Dimension::new(u8::try_from(decoder.i32()?).unwrap_or(u8::MAX))
            .map_err(|_| ProtocolError::InvalidEnum)?;
        let chunk_x = decoder.i32()?;
        let chunk_z = decoder.i32()?;
        let base_revision = decoder.u64()?;
        let new_revision = decoder.u64()?;
        let count = decoder.uvarint()?;
        if count > MAX_BLOCK_CHANGES {
            return Err(ProtocolError::InvalidRange);
        }
        if decoder.remaining() < count as usize * BLOCK_CHANGE_WIRE_BYTES {
            return Err(ProtocolError::Truncated);
        }
        let mut changes = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let x = decoder.i32()?;
            let y = decoder.i32()?;
            let z = decoder.i32()?;
            let block = decoder.u16()?;
            changes.push(BlockChange { x, y, z, block });
        }
        decoder.done()?;
        Self::new(
            dimension,
            chunk_x,
            chunk_z,
            base_revision,
            new_revision,
            changes,
        )
    }
}
