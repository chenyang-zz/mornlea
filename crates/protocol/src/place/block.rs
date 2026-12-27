use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;

const PLACE_BLOCK_WIRE_BYTES: usize = 17;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceBlock {
    pub sequence: u64,
    pub yaw: f32,
    pub pitch: f32,
    pub slot: u8,
}

impl PlaceBlock {
    pub const PACKET_ID: u32 = 2;

    pub fn new(sequence: u64, yaw: f32, pitch: f32, slot: u8) -> Result<Self, ProtocolError> {
        let command = Self {
            sequence,
            yaw,
            pitch,
            slot,
        };
        command.valid()?;
        Ok(command)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if !self.yaw.is_finite() || !self.pitch.is_finite() {
            return Err(ProtocolError::InvalidFloat);
        }
        domain::HotbarSlot::new(self.slot).map_err(|_| ProtocolError::InvalidRange)?;
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        Ok(PLACE_BLOCK_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.sequence);
            writer.f32(self.yaw);
            writer.f32(self.pitch);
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
        let yaw = decoder.f32()?;
        let pitch = decoder.f32()?;
        let slot = decoder.u8()?;
        decoder.done()?;
        Self::new(sequence, yaw, pitch, slot)
    }
}
