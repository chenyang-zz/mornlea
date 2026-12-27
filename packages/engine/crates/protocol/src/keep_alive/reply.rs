use super::payload::{KEEP_ALIVE_WIRE_BYTES, decode_token, encode_token, validate_token};
use crate::error::ProtocolError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeepAliveReply {
    pub token: u64,
}

impl KeepAliveReply {
    pub const PACKET_ID: u32 = 4;

    pub fn new(token: u64) -> Result<Self, ProtocolError> {
        let reply = Self { token };
        reply.valid()?;
        Ok(reply)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        validate_token(self.token)
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        Ok(KEEP_ALIVE_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        self.encoded_len()?;
        encode_token(self.token, dst)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        let length = self.encoded_len()?;
        let mut wire = vec![0u8; length];
        let written = self.encode_into(&mut wire)?;
        wire.truncate(written);
        Ok(wire)
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ProtocolError> {
        let token = decode_token(payload)?;
        Self::new(token)
    }
}
