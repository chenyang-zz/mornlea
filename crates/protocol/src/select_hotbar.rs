use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;

const SELECT_HOTBAR_WIRE_BYTES: usize = 9;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SelectHotbar {
    pub sequence: u64,
    pub slot: u8,
}

impl SelectHotbar {
    pub const PACKET_ID: u32 = 5;

    pub fn new(sequence: u64, slot: u8) -> Result<Self, ProtocolError> {
        let selection = Self { sequence, slot };
        selection.valid()?;
        Ok(selection)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        domain::HotbarSlot::new(self.slot).map_err(|_| ProtocolError::InvalidRange)?;
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        Ok(SELECT_HOTBAR_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.sequence);
            writer.u8(self.slot);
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
        let slot = decoder.u8()?;
        decoder.done()?;
        Self::new(sequence, slot)
    }
}
