use crate::bytes::ByteDecoder;
use crate::control_message::{
    control_message_len, message_length_prefix, read_control_message, valid_control_message,
    write_control_message,
};
use crate::error::ProtocolError;
use crate::server_hello::publish_packet;
use crate::varint::canonical_uvarint_length;

/// Handshake reject code copied from the Go `HandshakeVersionMismatch` pin.
pub const HANDSHAKE_VERSION_MISMATCH: u8 = 1;

/// Handshake HandshakeReject payload. Unknown reject codes, oversized
/// messages, and malformed UTF-8 fail before the record is published.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HandshakeReject {
    pub server_protocol_version: u32,
    pub code: u8,
    pub message: String,
}

impl HandshakeReject {
    pub const PACKET_ID: u32 = 1;

    pub fn new(
        server_protocol_version: u32,
        code: u8,
        message: impl Into<String>,
    ) -> Result<Self, ProtocolError> {
        let reject = Self {
            server_protocol_version,
            code,
            message: message.into(),
        };
        reject.valid()?;
        Ok(reject)
    }

    /// The single value gate shared by `new`, `encode_into` and `decode`.
    ///
    /// Both the code and the message are public fields, so the gate runs on
    /// every encode instead of only at construction: a record mutated into an
    /// unpublished code or an oversized message after construction is refused
    /// rather than silently published. The server protocol version is
    /// informational and is deliberately not gated.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.code != HANDSHAKE_VERSION_MISMATCH {
            return Err(ProtocolError::InvalidEnum);
        }
        valid_control_message(&self.message)
    }

    /// The exact encoded length: the version varint, the code byte, and the
    /// message slot.
    ///
    /// The value gate runs first, so an invalid record reports its value error
    /// here instead of reaching the capacity check.
    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let prefix = canonical_uvarint_length(self.server_protocol_version)
            .checked_add(1)
            .ok_or(ProtocolError::Allocation)?;
        control_message_len(prefix, &self.message)
    }

    /// Publishes the record into a caller-owned buffer and returns the bytes
    /// written.
    ///
    /// The field order is the Go encoder's, and the destination is tested
    /// before the first byte is written, so a short or invalid call leaves
    /// every destination byte unchanged.
    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.uvarint(self.server_protocol_version);
            writer.u8(self.code);
            write_control_message(writer, &self.message);
        })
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
        let mut decoder = ByteDecoder::new(payload);
        let server_protocol_version = decoder.uvarint()?;
        let code = decoder.u8()?;
        let message = read_control_message(&mut decoder)?;
        decoder.done()?;
        Self::new(server_protocol_version, code, message)
    }
}
