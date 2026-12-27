use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use domain::Dimension;

const REQUEST_CHUNK_RESYNC_WIRE_BYTES: usize = 28;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RequestChunkResync {
    pub sequence: u64,
    pub dimension: Dimension,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub have_revision: u64,
}

impl RequestChunkResync {
    pub const PACKET_ID: u32 = 3;

    pub fn new(
        sequence: u64,
        dimension: Dimension,
        chunk_x: i32,
        chunk_z: i32,
        have_revision: u64,
    ) -> Self {
        Self {
            sequence,
            dimension,
            chunk_x,
            chunk_z,
            have_revision,
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.validate()?;
        Ok(REQUEST_CHUNK_RESYNC_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.sequence);
            writer.i32(i32::from(self.dimension.get()));
            writer.i32(self.chunk_x);
            writer.i32(self.chunk_z);
            writer.u64(self.have_revision);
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
        let raw_dimension = decoder.i32()?;
        let dimension = match raw_dimension {
            0 => Dimension::OVERWORLD,
            1 => Dimension::DEPTHS,
            _ => return Err(ProtocolError::InvalidEnum),
        };
        let chunk_x = decoder.i32()?;
        let chunk_z = decoder.i32()?;
        let have_revision = decoder.u64()?;
        decoder.done()?;
        Ok(Self::new(
            sequence,
            dimension,
            chunk_x,
            chunk_z,
            have_revision,
        ))
    }
}
