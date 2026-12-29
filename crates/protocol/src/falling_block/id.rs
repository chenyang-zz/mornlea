use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use domain::DomainError;
pub use domain::FallingBlockId;

pub const FALLING_BLOCK_ID_WIRE_BYTES: usize = 8;

pub(crate) fn read(decoder: &mut ByteDecoder<'_>) -> Result<FallingBlockId, ProtocolError> {
    let id = decoder.u64()?;
    FallingBlockId::try_new(id).map_err(|error| match error {
        DomainError::InvalidIdentity => ProtocolError::InvalidIdentity,
        _ => ProtocolError::InvalidRange,
    })
}

pub(crate) fn write_into(id: FallingBlockId, writer: &mut SliceWriter<'_>) {
    writer.u64(id.get());
}
