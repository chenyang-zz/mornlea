use crate::error::ProtocolError;
use crate::keep_alive_payload::{
    KEEP_ALIVE_WIRE_BYTES, decode_token, encode_token, validate_token,
};

/// Play KeepAliveReply payload. A zero token is rejected before publication.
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

    /// The single value gate shared by `new`, `encode_into` and `decode`.
    ///
    /// The token is a public field, so the gate runs on every encode instead
    /// of only at construction: a record mutated to the zero token after
    /// construction is refused rather than silently published.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        validate_token(self.token)
    }

    /// The exact encoded length, which is the same fixed token stride the
    /// server-side keep alive carries on the client-to-server direction.
    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        Ok(KEEP_ALIVE_WIRE_BYTES)
    }

    /// Publishes the record into a caller-owned buffer and returns the bytes
    /// written.
    ///
    /// The token is little-endian, matching the Go encoder, and the
    /// destination is tested before the first byte is written, so a short or
    /// invalid call leaves every destination byte unchanged.
    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        self.encoded_len()?;
        encode_token(self.token, dst)
    }

    /// The allocating compatibility wrapper.
    ///
    /// It reserves exactly the validated length and publishes through
    /// `encode_into`, so the two entry points always agree byte for byte.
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
