use crate::bytes::ByteDecoder;
use crate::error::ProtocolError;
pub use domain::PlayerId;

pub(crate) fn read(decoder: &mut ByteDecoder<'_>) -> Result<PlayerId, ProtocolError> {
    PlayerId::try_from_bytes(decoder.bytes()?).map_err(|_| ProtocolError::InvalidIdentity)
}
