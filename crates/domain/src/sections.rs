use crate::blocks::BLOCK_ID_MAX;
use crate::identity::DomainError;
use crate::locations::{BlockPos, ChunkPos};

pub const SECTION_SIZE: i32 = 16;

const SECTION_SHIFT: i32 = 4;

const SECTION_MASK: i32 = SECTION_SIZE - 1;

/// Inclusive lower bound of world block Y coordinates.
pub const MIN_Y: i32 = -64;

/// Exclusive upper bound of world block Y coordinates.
pub const MAX_Y: i32 = 320;

pub const SECTIONS_PER_CHUNK: usize = ((MAX_Y - MIN_Y) / SECTION_SIZE) as usize;

pub const BLOCKS_PER_SECTION: usize = (SECTION_SIZE as usize).pow(3);

pub fn registered_block(block: u16) -> bool {
    block < BLOCK_ID_MAX
}

fn section_index(y: i32) -> usize {
    ((y - MIN_Y) >> SECTION_SHIFT) as usize
}

pub(crate) fn chunk_of(position: BlockPos) -> ChunkPos {
    ChunkPos::new(position.x() >> SECTION_SHIFT, position.z() >> SECTION_SHIFT)
}

/// Chunk-ordered block index `(section << 12) | (y << 8) | (z << 4) | x`.
pub fn chunk_block_index(position: BlockPos) -> u32 {
    let local_x = (position.x() & SECTION_MASK) as usize;
    let local_y = ((position.y() - MIN_Y) & SECTION_MASK) as usize;
    let local_z = (position.z() & SECTION_MASK) as usize;
    (section_index(position.y()) * BLOCKS_PER_SECTION
        + local_y * SECTION_SIZE as usize * SECTION_SIZE as usize
        + local_z * SECTION_SIZE as usize
        + local_x) as u32
}

/// Exact packed `u64` word count for 4096 cells at `bits` width, or `None`.
pub const fn section_words(bits: u8) -> Option<usize> {
    match bits {
        4 | 8 | 15 => Some(BLOCKS_PER_SECTION / (64 / bits as usize)),
        _ => None,
    }
}

fn read_slot(words: &[u64], bits: u8, index: usize) -> u32 {
    let per_word = 64 / bits as usize;
    let shift = (index % per_word) * bits as usize;
    ((words[index / per_word] >> shift) & ((1u64 << bits) - 1)) as u32
}

pub type PalettedSection = CompactSection<Box<[u16]>, Box<[u64]>>;
pub type SectionView<'a> = CompactSection<&'a [u16], &'a [u64]>;
pub type SectionParts = SectionStorage<Box<[u16]>, Box<[u64]>>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompactSection<P, W> {
    storage: SectionStorage<P, W>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SectionStorage<P, W> {
    Single(u16),
    Indexed { bits: u8, palette: P, words: W },
    Direct { words: W },
}

impl PalettedSection {
    pub fn into_parts(self) -> SectionParts {
        self.storage
    }
}

impl<P: AsRef<[u16]>, W: AsRef<[u64]>> CompactSection<P, W> {
    /// Wraps a single-block section, rejecting unregistered blocks.
    pub fn single(block: u16) -> Result<Self, DomainError> {
        if !registered_block(block) {
            return Err(DomainError::InvalidBlock);
        }
        Ok(Self {
            storage: SectionStorage::Single(block),
        })
    }

    /// Wraps a 4- or 8-bit indexed section, preserving palette order without recompressing.
    pub fn indexed(bits: u8, palette: P, words: W) -> Result<Self, DomainError> {
        if bits != 4 && bits != 8 {
            return Err(DomainError::InvalidSectionBits);
        }
        if palette.as_ref().is_empty() || palette.as_ref().len() > 1usize << bits {
            return Err(DomainError::InvalidSectionPalette);
        }
        let mut seen = [false; BLOCK_ID_MAX as usize];
        for id in palette.as_ref() {
            if !registered_block(*id) {
                return Err(DomainError::InvalidBlock);
            }
            if seen[*id as usize] {
                return Err(DomainError::InvalidSectionPalette);
            }
            seen[*id as usize] = true;
        }
        if Some(words.as_ref().len()) != section_words(bits) {
            return Err(DomainError::InvalidSectionWords);
        }
        for index in 0..BLOCKS_PER_SECTION {
            if read_slot(words.as_ref(), bits, index) as usize >= palette.as_ref().len() {
                return Err(DomainError::InvalidSectionSlot);
            }
        }
        Ok(Self {
            storage: SectionStorage::Indexed {
                bits,
                palette,
                words,
            },
        })
    }

    /// Wraps a 15-bit direct section (1024 words), rejecting non-zero top bits or unregistered blocks.
    pub fn direct(words: W) -> Result<Self, DomainError> {
        if Some(words.as_ref().len()) != section_words(15) {
            return Err(DomainError::InvalidSectionWords);
        }
        for word in words.as_ref() {
            if word >> 60 != 0 {
                return Err(DomainError::InvalidSectionHighBits);
            }
        }
        for index in 0..BLOCKS_PER_SECTION {
            if !registered_block(read_slot(words.as_ref(), 15, index) as u16) {
                return Err(DomainError::InvalidBlock);
            }
        }
        Ok(Self {
            storage: SectionStorage::Direct { words },
        })
    }

    /// Reads one cell directly from packed storage, or `None` if `index >= BLOCKS_PER_SECTION`.
    pub fn block_at(&self, index: usize) -> Option<u16> {
        if index >= BLOCKS_PER_SECTION {
            return None;
        }
        Some(match &self.storage {
            SectionStorage::Single(block) => *block,
            SectionStorage::Indexed {
                bits,
                palette,
                words,
            } => palette.as_ref()[read_slot(words.as_ref(), *bits, index) as usize],
            SectionStorage::Direct { words } => read_slot(words.as_ref(), 15, index) as u16,
        })
    }

    pub fn as_single(&self) -> Option<u16> {
        match &self.storage {
            SectionStorage::Single(block) => Some(*block),
            _ => None,
        }
    }

    pub fn as_indexed(&self) -> Option<(u8, &[u16], &[u64])> {
        match &self.storage {
            SectionStorage::Indexed {
                bits,
                palette,
                words,
            } => Some((*bits, palette.as_ref(), words.as_ref())),
            _ => None,
        }
    }

    pub fn as_direct(&self) -> Option<&[u64]> {
        match &self.storage {
            SectionStorage::Direct { words } => Some(words.as_ref()),
            _ => None,
        }
    }
}
