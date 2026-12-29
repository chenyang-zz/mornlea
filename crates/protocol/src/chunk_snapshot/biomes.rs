use crate::block::SECTIONS_PER_CHUNK;
use crate::bytes::{ByteDecoder, ByteEncoder};
use crate::error::ProtocolError;
use domain::{BIOMES_PER_SECTION, BiomeSection, BiomeSectionParts, registered_biome};

const BIOME_STORAGE_SINGLE: u8 = 0;
const BIOME_STORAGE_DENSE: u8 = 1;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BiomeSectionData {
    Single(u8),
    Dense(Vec<u8>),
}

impl BiomeSectionData {
    pub fn single(biome: u8) -> Self {
        Self::Single(biome)
    }

    pub fn dense(cells: Vec<u8>) -> Self {
        Self::Dense(cells)
    }

    pub fn payload_bytes(&self) -> usize {
        match self {
            Self::Single(_) => 2,
            Self::Dense(cells) => 1 + cells.len(),
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        match self {
            Self::Single(id) => {
                if !registered_biome(*id) {
                    return Err(ProtocolError::InvalidEnum);
                }
            }
            Self::Dense(cells) => {
                if cells.len() != BIOMES_PER_SECTION {
                    return Err(ProtocolError::InvalidRange);
                }
                if cells.iter().any(|&id| !registered_biome(id)) {
                    return Err(ProtocolError::InvalidEnum);
                }
            }
        }
        Ok(())
    }
}

pub fn uniform_biome_sections(biome: u8) -> Vec<BiomeSectionData> {
    vec![BiomeSectionData::Single(biome); SECTIONS_PER_CHUNK]
}

pub(super) fn encode_biome_section(encoder: &mut ByteEncoder, biome: &BiomeSectionData) {
    match biome {
        BiomeSectionData::Single(id) => {
            encoder.u8(BIOME_STORAGE_SINGLE);
            encoder.u8(*id);
        }
        BiomeSectionData::Dense(cells) => {
            encoder.u8(BIOME_STORAGE_DENSE);
            encoder.bytes(cells);
        }
    }
}

pub(super) fn decode_biome_section(
    decoder: &mut ByteDecoder<'_>,
) -> Result<BiomeSectionData, ProtocolError> {
    match decoder.u8()? {
        BIOME_STORAGE_SINGLE => {
            let id = decoder.u8()?;
            if !registered_biome(id) {
                return Err(ProtocolError::InvalidEnum);
            }
            Ok(BiomeSectionData::Single(id))
        }
        BIOME_STORAGE_DENSE => {
            let cells = decoder.take(BIOMES_PER_SECTION)?.to_vec();
            if cells.iter().any(|&id| !registered_biome(id)) {
                return Err(ProtocolError::InvalidEnum);
            }
            Ok(BiomeSectionData::Dense(cells))
        }
        _ => Err(ProtocolError::InvalidEnum),
    }
}

impl TryFrom<BiomeSectionData> for BiomeSection {
    type Error = ProtocolError;

    fn try_from(section: BiomeSectionData) -> Result<Self, ProtocolError> {
        match section {
            BiomeSectionData::Single(id) => {
                BiomeSection::from_raw_single(id).map_err(|_| ProtocolError::InvalidEnum)
            }
            BiomeSectionData::Dense(cells) => {
                let raw: [u8; BIOMES_PER_SECTION] =
                    cells.try_into().map_err(|_| ProtocolError::InvalidRange)?;
                BiomeSection::from_raw_dense(&raw).map_err(|_| ProtocolError::InvalidEnum)
            }
        }
    }
}

impl From<BiomeSection> for BiomeSectionData {
    fn from(section: BiomeSection) -> Self {
        match section.into_parts() {
            BiomeSectionParts::Single(biome) => Self::Single(biome.get()),
            BiomeSectionParts::Dense(cells) => {
                Self::Dense(cells.iter().map(|biome| biome.get()).collect())
            }
        }
    }
}
