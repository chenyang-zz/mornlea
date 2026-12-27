use crate::bytes::ByteDecoder;
use crate::error::ProtocolError;
pub use domain::CompanionId;
use domain::{CompanionName, DisplayName};

pub(crate) fn read(decoder: &mut ByteDecoder<'_>) -> Result<CompanionId, ProtocolError> {
    CompanionId::try_from_bytes(decoder.bytes()?).map_err(|_| ProtocolError::InvalidIdentity)
}

/// Reports whether `name` is already in canonical display-name form without trimming.
pub fn valid_display_name(name: &str) -> bool {
    DisplayName::try_from_canonical(name.to_owned()).is_ok()
}

/// Reports whether `name` is a canonical display name with no Unicode whitespace.
pub fn valid_companion_name(name: &str) -> bool {
    CompanionName::try_from_canonical(name.to_owned()).is_ok()
}
