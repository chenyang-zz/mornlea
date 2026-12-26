//! `protocol.server.ChunkSnapshot`: the Play packet-ID 0 chunk payload.
//!
//! Ported from the Go `chunk_codec.go` snapshot path together with the
//! `protocol.SectionData`/`protocol.ChunkSnapshot` shapes and their `Validate`
//! rules. One payload is an eight-byte envelope — the declared decoded length,
//! then the declared compressed length — followed by a zstd frame carrying the
//! logical snapshot: the chunk identity and revision, a section count, and one
//! paletted container per section. This is the only packet family whose wire
//! payload is compressed, so it is also the only one that needs a real
//! encoder rather than a decoder-only helper.
//!
//! # Encoder output is intentionally not byte-identical to the Go encoder
//!
//! This was verified and ruled on; it is not an unresolved defect and must not
//! be "fixed". The Go payload is built by `github.com/klauspost/compress/zstd`,
//! a pure-Go zstd implementation whose compressed block payload differs from
//! the reference libzstd bound here at every compression level, even though the
//! frame header and the trailing xxhash-64 content checksum are byte-identical
//! and the total frame length can match. A standalone Go program re-encodes the
//! committed fixture exactly, so the divergence is exclusively a
//! Rust-versus-Go encoder difference, and no crate available here binds
//! klauspost.
//!
//! Cross-implementation compatibility is therefore defined at the logical/decode
//! level: zstd frames are self-describing, so the Go decoder reads what this
//! encoder writes and this decoder reads what the Go encoder wrote. Acceptance
//! for this family is semantic round-trip — exact decode of the committed
//! fixture, lossless encode/decode, round-trip through the fixture, and
//! rejection without implicit repair — never byte-identical re-encode. Do not
//! add an assertion that a frame produced here equals the committed fixture's
//! compressed bytes. The frame header and the trailing content checksum are
//! pinned separately because those two parts are identical across the two
//! implementations.
//!
//! # Layers
//!
//! The module keeps the Go decomposition: [`crate::codec::ProtocolCodec`]
//! encodes the whole Play payload through one owned zstd context and
//! [`ChunkSnapshot::decode`] decodes it,
//! [`ChunkSnapshot::decode_envelope`] plus [`SnapshotEnvelope::decompress`] are
//! the envelope and its zstd frame, and [`ChunkSnapshot::encode_logical_checked`] plus
//! [`ChunkSnapshot::decode_logical`] are the uncompressed payload. The
//! intermediate layers are public so contract tests can prove decode exactness
//! byte for byte and rejection before allocation without reaching into private
//! state. [`compress_logical`] remains the one-shot frame builder the contract
//! tests use to construct malformed payloads; production compression runs
//! through the owned context instead, never through a per-call context.

use crate::block::{BLOCKS_PER_SECTION, SECTIONS_PER_CHUNK, registered_block};
use crate::bytes::{ByteDecoder, ByteEncoder};
use crate::error::ProtocolError;
use crate::varint::canonical_uvarint_length;
use domain::{Dimension, DomainError, PalettedSection, SectionParts, SectionView, section_words};

mod section;
use section::decode_logical_section;
pub use section::{SectionData, SectionStorage};
mod compression;
pub use compression::compress_logical;
#[cfg(test)]
use compression::preflight_zstd_windows;
pub(crate) use compression::{compress_frame, new_compressor, new_decompressor};

/// Compressed ceiling of one snapshot envelope, copied from the Go
/// `MaxCompressedSnapshot`. A larger declared frame is rejected before the
/// frame is touched.
pub const MAX_COMPRESSED_SNAPSHOT: usize = 1 << 20;

/// Decoded ceiling of one logical snapshot payload, copied from the Go
/// `MaxDecodedSnapshot`. It bounds both the declared length in the envelope
/// and the size of an encoded logical payload.
pub const MAX_DECODED_SNAPSHOT: usize = 2 << 20;

/// Window-log ceiling on the decoder context as a secondary limit. The bulk
/// one-shot path ignores this parameter, so `preflight_zstd_windows` enforces
/// the Go decoder's memory limit before either decompression entry point.
const MAX_DECODED_WINDOW_LOG: u32 = MAX_DECODED_SNAPSHOT.trailing_zeros();

/// Fixed envelope header: the declared decoded length, then the declared
/// compressed length. Both are little-endian `u32` and neither includes the
/// header itself.
pub const SNAPSHOT_ENVELOPE_LENGTH: usize = 8;

/// zstd compression level mirroring the Go encoder's default, which is roughly
/// reference level 3. Only the level is mirrored: the emitted bytes are not.
const COMPRESSION_LEVEL: i32 = 3;

/// One decoded snapshot envelope: the declared logical length and the zstd
/// frame the envelope carries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnapshotEnvelope {
    /// Length the envelope declares for the decoded logical payload.
    decoded_length: usize,
    /// The zstd frame, exactly the bytes the envelope declares.
    compressed: Vec<u8>,
}

/// Play ChunkSnapshot payload: one chunk column of the authoritative world.
///
/// The revision is the authority's chunk revision and must be non-zero, the
/// sections are the full ordered column of `SECTIONS_PER_CHUNK` containers,
/// and only the two playable dimensions are legal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChunkSnapshot {
    pub dimension: Dimension,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub revision: u64,
    pub sections: Vec<SectionData>,
}

impl ChunkSnapshot {
    pub const PACKET_ID: u32 = 0;

    /// Builds a validated chunk snapshot.
    pub fn new(
        dimension: Dimension,
        chunk_x: i32,
        chunk_z: i32,
        revision: u64,
        sections: Vec<SectionData>,
    ) -> Result<Self, ProtocolError> {
        let snapshot = Self {
            dimension,
            chunk_x,
            chunk_z,
            revision,
            sections,
        };
        snapshot.validate()?;
        Ok(snapshot)
    }

    /// The single validation gate shared by `new` and `decode`.
    ///
    /// The section list is the whole column in order: a missing or reordered
    /// section would leave the mirror with an undefined vertical span, so the
    /// count and the per-index Y are both checked here rather than being
    /// repaired by the decoder.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.revision == 0 {
            return Err(ProtocolError::InvalidRange);
        }
        if self.sections.len() != SECTIONS_PER_CHUNK {
            return Err(ProtocolError::InvalidRange);
        }
        for (index, section) in self.sections.iter().enumerate() {
            if section.y != index as i32 {
                return Err(ProtocolError::InvalidRange);
            }
            section.validate()?;
        }
        Ok(())
    }

    /// Byte length of the logical payload this snapshot encodes to. The value
    /// is the allocation size the encoder reserves, so it must match the wire
    /// exactly rather than being an estimate.
    pub fn logical_size(&self) -> usize {
        let mut size = 20 + canonical_uvarint_length(self.sections.len() as u32);
        for section in &self.sections {
            size += 2 + section.payload_bytes();
            match section.storage {
                SectionStorage::Indexed => {
                    size += 1
                        + canonical_uvarint_length(section.palette.len() as u32)
                        + canonical_uvarint_length(section.packed.len() as u32);
                }
                SectionStorage::Direct => {
                    size += 1 + canonical_uvarint_length(section.packed.len() as u32);
                }
                SectionStorage::Single => {}
            }
        }
        size
    }

    /// Decodes the whole Play payload.
    pub fn decode(payload: &[u8]) -> Result<Self, ProtocolError> {
        let logical = Self::decode_envelope(payload)?.decompress()?;
        Self::decode_logical(&logical)
    }

    /// Decodes only the envelope: the two declared lengths and the zstd frame.
    ///
    /// Every bound is checked before the frame is touched, so an oversized or
    /// mismatched envelope never reaches the decompressor.
    pub fn decode_envelope(payload: &[u8]) -> Result<SnapshotEnvelope, ProtocolError> {
        if payload.len() < SNAPSHOT_ENVELOPE_LENGTH {
            return Err(ProtocolError::Truncated);
        }
        let mut decoder = ByteDecoder::new(payload);
        let decoded_length = decoder.u32()? as usize;
        if decoded_length > MAX_DECODED_SNAPSHOT {
            return Err(ProtocolError::FrameTooLarge);
        }
        let compressed_length = decoder.u32()? as usize;
        if compressed_length > MAX_COMPRESSED_SNAPSHOT {
            return Err(ProtocolError::FrameTooLarge);
        }
        // The declared compressed length must describe the rest of the payload
        // exactly: a short payload is truncated and a long one carries bytes
        // outside the envelope.
        if decoder.remaining() != compressed_length {
            return Err(ProtocolError::Truncated);
        }
        let compressed = decoder.take(compressed_length)?.to_vec();
        Ok(SnapshotEnvelope {
            decoded_length,
            compressed,
        })
    }

    /// Encodes the uncompressed logical payload, re-validating the current
    /// value first so a record mutated after construction is refused here
    /// instead of panicking inside the encoder.
    ///
    /// The checked logical size is compared with the decoded ceiling before
    /// any byte is reserved: a validated snapshot is bounded well below that
    /// ceiling, so the reservation cannot overflow and the only remaining
    /// failure is the primitive encoder's own.
    pub fn encode_logical_checked(&self) -> Result<Vec<u8>, ProtocolError> {
        self.validate()?;
        let size = self.logical_size();
        if size > MAX_DECODED_SNAPSHOT {
            return Err(ProtocolError::FrameTooLarge);
        }
        let mut encoder = ByteEncoder::with_capacity(size);
        encoder.i32(i32::from(self.dimension.get()));
        encoder.i32(self.chunk_x);
        encoder.i32(self.chunk_z);
        encoder.u64(self.revision);
        encoder.uvarint(self.sections.len() as u32);
        for section in &self.sections {
            encoder.u8(section.y as u8);
            encoder.u8(section.storage.wire());
            match section.storage {
                SectionStorage::Single => encoder.u16(section.single),
                SectionStorage::Indexed => {
                    encoder.u8(section.bits);
                    encoder.uvarint(section.palette.len() as u32);
                    for id in &section.palette {
                        encoder.u16(*id);
                    }
                    encoder.uvarint(section.packed.len() as u32);
                    for word in &section.packed {
                        encoder.u64(*word);
                    }
                }
                SectionStorage::Direct => {
                    encoder.u8(section.bits);
                    encoder.uvarint(section.packed.len() as u32);
                    for word in &section.packed {
                        encoder.u64(*word);
                    }
                }
            }
        }
        encoder.finish()
    }

    /// Decodes the uncompressed logical payload.
    ///
    /// Every declared count is checked against the bytes that remain before
    /// the matching buffer is allocated, so a corrupt count cannot turn into a
    /// large allocation.
    pub fn decode_logical(data: &[u8]) -> Result<Self, ProtocolError> {
        let mut decoder = ByteDecoder::new(data);
        let dimension = Dimension::new(u8::try_from(decoder.i32()?).unwrap_or(u8::MAX))
            .map_err(|_| ProtocolError::InvalidEnum)?;
        let chunk_x = decoder.i32()?;
        let chunk_z = decoder.i32()?;
        let revision = decoder.u64()?;
        let count = decoder.uvarint()?;
        if count as usize != SECTIONS_PER_CHUNK {
            return Err(ProtocolError::InvalidRange);
        }
        let mut sections = Vec::with_capacity(SECTIONS_PER_CHUNK);
        for index in 0..SECTIONS_PER_CHUNK {
            sections.push(decode_logical_section(&mut decoder, index)?);
        }
        decoder.done()?;
        Self::new(dimension, chunk_x, chunk_z, revision, sections)
    }
}

#[cfg(test)]
mod tests;
