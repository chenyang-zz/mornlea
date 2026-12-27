use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use crate::varint::canonical_uvarint_length;
use domain::CommandText;

pub const CHAT_COMMAND_TEXT_MAX_BYTES: usize = 1024;

pub const CHAT_COMMAND_MAX_WIRE_BYTES: usize = CHAT_COMMAND_TEXT_MAX_BYTES + 2;

pub(crate) fn valid_bounded_text(text: &str, max_bytes: usize) -> bool {
    !text.is_empty()
        && text.len() <= max_bytes
        && text.trim() == text
        && !text.chars().any(char::is_control)
}

pub(crate) fn valid_command_text(text: &str) -> bool {
    CommandText::try_from_canonical(text.to_owned()).is_ok()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatCommand {
    pub text: String,
}

impl ChatCommand {
    pub const PACKET_ID: u32 = 12;

    pub fn new(text: String) -> Result<Self, ProtocolError> {
        let command = Self { text };
        command.valid()?;
        Ok(command)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if !valid_command_text(&self.text) {
            return Err(ProtocolError::InvalidString);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        command_text_len(&self.text)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.uvarint(command_text_prefix(&self.text));
            writer.bytes(self.text.as_bytes());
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
        if payload.len() > CHAT_COMMAND_MAX_WIRE_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }
        let mut decoder = ByteDecoder::new(payload);
        let text = read_command_text(&mut decoder)?;
        decoder.done()?;
        Self::new(text)
    }
}

fn command_text_len(text: &str) -> Result<usize, ProtocolError> {
    canonical_uvarint_length(command_text_prefix(text))
        .checked_add(text.len())
        .ok_or(ProtocolError::Allocation)
}

fn command_text_prefix(text: &str) -> u32 {
    u32::try_from(text.len()).expect("validated chat command fits its length prefix")
}

fn read_command_text(decoder: &mut ByteDecoder<'_>) -> Result<String, ProtocolError> {
    decoder.bounded_string(CHAT_COMMAND_TEXT_MAX_BYTES, CHAT_COMMAND_TEXT_MAX_BYTES)
}
