use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use crate::varint::canonical_uvarint_length;

pub(crate) const MESSAGE_MAX_BYTES: usize = 256;
pub(crate) const MESSAGE_MAX_RUNES: usize = 256;

/// Reports whether one control message is publishable.
pub(crate) fn valid_control_message(message: &str) -> Result<(), ProtocolError> {
    if message.len() > MESSAGE_MAX_BYTES || message.chars().count() > MESSAGE_MAX_RUNES {
        return Err(ProtocolError::InvalidString);
    }
    Ok(())
}

/// The exact encoded length of one validated message slot: the canonical
/// uvarint length prefix followed by the message bytes.
pub(crate) fn control_message_len(prefix: usize, message: &str) -> Result<usize, ProtocolError> {
    prefix
        .checked_add(canonical_uvarint_length(message_length_prefix(message)))
        .and_then(|sum| sum.checked_add(message.len()))
        .ok_or(ProtocolError::Allocation)
}

/// The uvarint length prefix one validated message carries.
pub(crate) fn message_length_prefix(message: &str) -> u32 {
    u32::try_from(message.len()).expect("validated message fits its length prefix")
}

/// Appends one validated length-prefixed control message.
pub(crate) fn write_control_message(writer: &mut SliceWriter<'_>, message: &str) {
    writer.uvarint(message_length_prefix(message));
    writer.bytes(message.as_bytes());
}

/// Reads one length-prefixed control message in field order. An incomplete
/// message is `Truncated`, matching the frozen corpus category.
pub(crate) fn read_control_message(decoder: &mut ByteDecoder<'_>) -> Result<String, ProtocolError> {
    decoder.bounded_string(MESSAGE_MAX_BYTES, MESSAGE_MAX_RUNES)
}
