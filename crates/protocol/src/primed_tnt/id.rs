use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use domain::DomainError;
pub use domain::PrimedTntId;

pub const PRIMED_TNT_ID_WIRE_BYTES: usize = 8;

pub(crate) fn read(decoder: &mut ByteDecoder<'_>) -> Result<PrimedTntId, ProtocolError> {
    let id = decoder.u64()?;
    PrimedTntId::try_new(id).map_err(|error| match error {
        DomainError::InvalidIdentity => ProtocolError::InvalidIdentity,
        _ => ProtocolError::InvalidRange,
    })
}

pub(crate) fn write_into(id: PrimedTntId, writer: &mut SliceWriter<'_>) {
    writer.u64(id.get());
}
