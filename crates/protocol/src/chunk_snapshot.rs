use crate::block::{BLOCKS_PER_SECTION, SECTIONS_PER_CHUNK, registered_block};
use crate::bytes::{ByteDecoder, ByteEncoder};
use crate::error::ProtocolError;
use crate::varint::canonical_uvarint_length;
use domain::{Dimension, DomainError, PalettedSection, SectionParts, SectionView, section_words};

mod biomes;
pub use biomes::{BiomeSectionData, uniform_biome_sections};
use biomes::{decode_biome_section, encode_biome_section};
mod section;
use section::decode_logical_section;
pub use section::{SectionData, SectionStorage};
mod compression;
pub use compression::compress_logical;
#[cfg(test)]
use compression::preflight_zstd_windows;
pub(crate) use compression::{compress_frame, new_compressor, new_decompressor};

pub const MAX_COMPRESSED_SNAPSHOT: usize = 1 << 20;

pub const MAX_DECODED_SNAPSHOT: usize = 2 << 20;

const MAX_DECODED_WINDOW_LOG: u32 = MAX_DECODED_SNAPSHOT.trailing_zeros();

pub const SNAPSHOT_ENVELOPE_LENGTH: usize = 8;

const COMPRESSION_LEVEL: i32 = 3;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnapshotEnvelope {
    decoded_length: usize,
    compressed: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChunkSnapshot {
    pub dimension: Dimension,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub revision: u64,
    pub sections: Vec<SectionData>,
    pub biomes: Vec<BiomeSectionData>,
}

impl ChunkSnapshot {
    pub const PACKET_ID: u32 = 0;

    pub fn new(
        dimension: Dimension,
        chunk_x: i32,
        chunk_z: i32,
        revision: u64,
        sections: Vec<SectionData>,
        biomes: Vec<BiomeSectionData>,
    ) -> Result<Self, ProtocolError> {
        let snapshot = Self {
            dimension,
            chunk_x,
            chunk_z,
            revision,
            sections,
            biomes,
        };
        snapshot.validate()?;
        Ok(snapshot)
    }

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
        if self.biomes.len() != SECTIONS_PER_CHUNK {
            return Err(ProtocolError::InvalidRange);
        }
        for biome in &self.biomes {
            biome.validate()?;
        }
        Ok(())
    }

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
        for biome in &self.biomes {
            size += biome.payload_bytes();
        }
        size
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ProtocolError> {
        let logical = Self::decode_envelope(payload)?.decompress()?;
        Self::decode_logical(&logical)
    }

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
        if decoder.remaining() != compressed_length {
            return Err(ProtocolError::Truncated);
        }
        let compressed = decoder.take(compressed_length)?.to_vec();
        Ok(SnapshotEnvelope {
            decoded_length,
            compressed,
        })
    }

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
        for biome in &self.biomes {
            encode_biome_section(&mut encoder, biome);
        }
        encoder.finish()
    }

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
        let mut biomes = Vec::with_capacity(SECTIONS_PER_CHUNK);
        for _ in 0..SECTIONS_PER_CHUNK {
            biomes.push(decode_biome_section(&mut decoder)?);
        }
        decoder.done()?;
        Self::new(dimension, chunk_x, chunk_z, revision, sections, biomes)
    }
}

#[cfg(test)]
mod tests;
