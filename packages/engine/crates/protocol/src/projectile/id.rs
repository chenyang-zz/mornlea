use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use domain::DomainError;
pub use domain::ProjectileId;

pub const PROJECTILE_ID_WIRE_BYTES: usize = 8;

pub(crate) fn read(decoder: &mut ByteDecoder<'_>) -> Result<ProjectileId, ProtocolError> {
    let id = decoder.u64()?;
    ProjectileId::try_new(id).map_err(|error| match error {
        DomainError::InvalidIdentity => ProtocolError::InvalidIdentity,
        _ => ProtocolError::InvalidRange,
    })
}

pub(crate) fn write_into(id: ProjectileId, writer: &mut SliceWriter<'_>) {
    writer.u64(id.get());
}
