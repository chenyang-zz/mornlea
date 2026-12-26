use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;

const CLOSE_CONTAINER_WIRE_BYTES: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CloseContainer {
    pub sequence: u64,
}

impl CloseContainer {
    pub const PACKET_ID: u32 = 10;

    pub fn new(sequence: u64) -> Self {
        Self { sequence }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.validate()?;
        Ok(CLOSE_CONTAINER_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.sequence);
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
        let sequence = decoder.u64()?;
        decoder.done()?;
        Ok(Self::new(sequence))
    }
}
