use super::reference::ContainerRef;
use crate::bytes::publish_packet;
use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;

const CONTAINER_CLOSED_WIRE_BYTES: usize = 18;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContainerClosed {
    pub container: ContainerRef,
}

impl ContainerClosed {
    pub const PACKET_ID: u32 = 14;

    pub fn new(container: ContainerRef) -> Result<Self, ProtocolError> {
        let closed = Self { container };
        closed.valid()?;
        Ok(closed)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        self.container.validate_any()
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        Ok(CONTAINER_CLOSED_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer: &mut SliceWriter<'_>| {
            self.container.write_into(writer);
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
        let container = ContainerRef::read(&mut decoder)?;
        decoder.done()?;
        Self::new(container)
    }
}
