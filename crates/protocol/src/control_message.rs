use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use crate::varint::canonical_uvarint_length;

pub(crate) const MESSAGE_MAX_BYTES: usize = 256;
pub(crate) const MESSAGE_MAX_RUNES: usize = 256;

pub(crate) fn valid_control_message(message: &str) -> Result<(), ProtocolError> {
    if message.len() > MESSAGE_MAX_BYTES || message.chars().count() > MESSAGE_MAX_RUNES {
        return Err(ProtocolError::InvalidString);
    }
    Ok(())
}

pub(crate) fn control_message_len(prefix: usize, message: &str) -> Result<usize, ProtocolError> {
    prefix
        .checked_add(canonical_uvarint_length(message_length_prefix(message)))
        .and_then(|sum| sum.checked_add(message.len()))
        .ok_or(ProtocolError::Allocation)
}

pub(crate) fn message_length_prefix(message: &str) -> u32 {
    u32::try_from(message.len()).expect("validated message fits its length prefix")
}

pub(crate) fn write_control_message(writer: &mut SliceWriter<'_>, message: &str) {
    writer.uvarint(message_length_prefix(message));
    writer.bytes(message.as_bytes());
}

pub(crate) fn read_control_message(decoder: &mut ByteDecoder<'_>) -> Result<String, ProtocolError> {
    decoder.bounded_string(MESSAGE_MAX_BYTES, MESSAGE_MAX_RUNES)
}
