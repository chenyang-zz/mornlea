use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::control_message::{
    control_message_len, read_control_message, valid_control_message, write_control_message,
};
use crate::error::ProtocolError;

pub const DISCONNECT_PROTOCOL_VIOLATION: u8 = 1;
pub const DISCONNECT_TIMEOUT: u8 = 2;
pub const DISCONNECT_SERVER_SHUTDOWN: u8 = 3;
pub const DISCONNECT_SLOW_CLIENT: u8 = 4;
pub const DISCONNECT_INTERNAL_ERROR: u8 = 5;

fn valid_disconnect_code(code: u8) -> bool {
    matches!(
        code,
        DISCONNECT_PROTOCOL_VIOLATION
            | DISCONNECT_TIMEOUT
            | DISCONNECT_SERVER_SHUTDOWN
            | DISCONNECT_SLOW_CLIENT
            | DISCONNECT_INTERNAL_ERROR
    )
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Disconnect {
    pub code: u8,
    pub message: String,
}

impl Disconnect {
    pub const PACKET_ID: u32 = 6;

    pub fn new(code: u8, message: impl Into<String>) -> Result<Self, ProtocolError> {
        let disconnect = Self {
            code,
            message: message.into(),
        };
        disconnect.valid()?;
        Ok(disconnect)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if !valid_disconnect_code(self.code) {
            return Err(ProtocolError::InvalidEnum);
        }
        valid_control_message(&self.message)
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        control_message_len(1, &self.message)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u8(self.code);
            write_control_message(writer, &self.message);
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
        let code = decoder.u8()?;
        let message = read_control_message(&mut decoder)?;
        decoder.done()?;
        Self::new(code, message)
    }
}
