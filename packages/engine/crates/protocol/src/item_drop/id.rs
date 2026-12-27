use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
pub use domain::DropId;
use domain::{ChunkPos, DomainError};

pub const MAX_ITEM_DROP_BATCH: u32 = 32;

pub const DROP_ID_WIRE_BYTES: usize = 4 + 4 + 4 + 1 + 4;

pub(crate) fn read(decoder: &mut ByteDecoder<'_>) -> Result<DropId, ProtocolError> {
    let dimension = decoder.i32()?;
    let chunk_x = decoder.i32()?;
    let chunk_z = decoder.i32()?;
    let slot = decoder.u8()?;
    let generation = decoder.u32()?;
    DropId::try_new(dimension, ChunkPos::new(chunk_x, chunk_z), slot, generation).map_err(|error| {
        match error {
            DomainError::InvalidDropSlot | DomainError::InvalidDropGeneration => {
                ProtocolError::InvalidIdentity
            }
            _ => ProtocolError::InvalidRange,
        }
    })
}

pub(crate) fn write_into(id: DropId, writer: &mut SliceWriter<'_>) {
    writer.i32(id.dimension());
    writer.i32(id.chunk().x());
    writer.i32(id.chunk().z());
    writer.u8(id.slot());
    writer.u32(id.generation());
}
