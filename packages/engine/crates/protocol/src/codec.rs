use crate::chunk_snapshot::{
    ChunkSnapshot, MAX_COMPRESSED_SNAPSHOT, SNAPSHOT_ENVELOPE_LENGTH, compress_frame,
    new_compressor, new_decompressor,
};
use crate::error::ProtocolError;

/// Per-session reusable zstd compression and decompression context for chunk snapshots.
pub struct ProtocolCodec {
    compressor: zstd::bulk::Compressor<'static>,
    decompressor: zstd::bulk::Decompressor<'static>,
}

impl ProtocolCodec {
    pub fn new() -> Result<Self, ProtocolError> {
        Ok(Self {
            compressor: new_compressor()?,
            decompressor: new_decompressor()?,
        })
    }

    pub fn decode_snapshot(&mut self, payload: &[u8]) -> Result<ChunkSnapshot, ProtocolError> {
        let envelope = ChunkSnapshot::decode_envelope(payload)?;
        let logical = envelope.decompress_with(&mut self.decompressor)?;
        ChunkSnapshot::decode_logical(&logical)
    }

    pub fn encode_snapshot_into(
        &mut self,
        packet: &ChunkSnapshot,
        dst: &mut [u8],
    ) -> Result<usize, ProtocolError> {
        let logical = packet.encode_logical_checked()?;
        let compressed = compress_frame(&logical, &mut self.compressor)?;
        if compressed.len() > MAX_COMPRESSED_SNAPSHOT {
            return Err(ProtocolError::FrameTooLarge);
        }
        let needed = SNAPSHOT_ENVELOPE_LENGTH + compressed.len();
        if dst.len() < needed {
            return Err(ProtocolError::OutputTooSmall {
                needed,
                available: dst.len(),
            });
        }
        dst[0..4].copy_from_slice(&(logical.len() as u32).to_le_bytes());
        dst[4..8].copy_from_slice(&(compressed.len() as u32).to_le_bytes());
        dst[8..needed].copy_from_slice(&compressed);
        Ok(needed)
    }
}
