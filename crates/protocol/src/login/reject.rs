use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::control_message::{
    control_message_len, read_control_message, valid_control_message, write_control_message,
};
use crate::error::ProtocolError;

pub const LOGIN_SERVER_FULL: u8 = 1;
pub const LOGIN_INVALID_IDENTITY: u8 = 2;
pub const LOGIN_PLAYER_DATA_CORRUPT: u8 = 3;
pub const LOGIN_STORE_UNAVAILABLE: u8 = 4;
pub const LOGIN_PROTOCOL_VIOLATION: u8 = 5;
pub const LOGIN_INTERNAL_ERROR: u8 = 6;
pub const LOGIN_ALREADY_ONLINE: u8 = 7;

fn valid_login_reject_code(code: u8) -> bool {
    matches!(
        code,
        LOGIN_SERVER_FULL
            | LOGIN_INVALID_IDENTITY
            | LOGIN_PLAYER_DATA_CORRUPT
            | LOGIN_STORE_UNAVAILABLE
            | LOGIN_PROTOCOL_VIOLATION
            | LOGIN_INTERNAL_ERROR
            | LOGIN_ALREADY_ONLINE
    )
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoginReject {
    pub code: u8,
    pub message: String,
}

impl LoginReject {
    pub const PACKET_ID: u32 = 1;

    pub fn new(code: u8, message: impl Into<String>) -> Result<Self, ProtocolError> {
        let reject = Self {
            code,
            message: message.into(),
        };
        reject.valid()?;
        Ok(reject)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if !valid_login_reject_code(self.code) {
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
