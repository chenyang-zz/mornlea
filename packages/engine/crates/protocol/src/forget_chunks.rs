use crate::bytes::publish_packet;
use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use crate::varint::canonical_uvarint_length;
use domain::Dimension;

pub const MAX_FORGET_CHUNKS: u32 = 4096;

const CHUNK_COORD_WIRE_BYTES: usize = 8;

const FORGET_CHUNKS_HEADER_BYTES: usize = 4;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForgetChunks {
    pub dimension: Dimension,
    pub chunks: Vec<(i32, i32)>,
}

impl ForgetChunks {
    pub const PACKET_ID: u32 = 2;

    pub fn new(dimension: Dimension, chunks: Vec<(i32, i32)>) -> Result<Self, ProtocolError> {
        let forget = Self { dimension, chunks };
        forget.valid()?;
        Ok(forget)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.chunks.is_empty() || self.chunks.len() > MAX_FORGET_CHUNKS as usize {
            return Err(ProtocolError::InvalidRange);
        }
        let mut sorted = reserve_unique_scratch(self.chunks.len())?;
        sorted.extend_from_slice(&self.chunks);
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let count = self.chunks.len();
        let records = count
            .checked_mul(CHUNK_COORD_WIRE_BYTES)
            .ok_or(ProtocolError::Allocation)?;
        let length = FORGET_CHUNKS_HEADER_BYTES
            .checked_add(canonical_uvarint_length(count as u32))
            .and_then(|length| length.checked_add(records))
            .ok_or(ProtocolError::Allocation)?;
        Ok(length)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer: &mut SliceWriter<'_>| {
            writer.i32(i32::from(self.dimension.get()));
            writer.uvarint(self.chunks.len() as u32);
            for (x, z) in &self.chunks {
                writer.i32(*x);
                writer.i32(*z);
            }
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
        let dimension = Dimension::new(u8::try_from(decoder.i32()?).unwrap_or(u8::MAX))
            .map_err(|_| ProtocolError::InvalidEnum)?;
        let count = decoder.uvarint()?;
        if !(1..=MAX_FORGET_CHUNKS).contains(&count) {
            return Err(ProtocolError::InvalidRange);
        }
        if decoder.remaining() < count as usize * CHUNK_COORD_WIRE_BYTES {
            return Err(ProtocolError::Truncated);
        }
        let mut chunks = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let x = decoder.i32()?;
            let z = decoder.i32()?;
            chunks.push((x, z));
        }
        decoder.done()?;
        Self::new(dimension, chunks)
    }
}

fn reserve_unique_scratch(count: usize) -> Result<Vec<(i32, i32)>, ProtocolError> {
    let mut scratch: Vec<(i32, i32)> = Vec::new();
    scratch
        .try_reserve_exact(count)
        .map_err(|_| ProtocolError::Allocation)?;
    Ok(scratch)
}
