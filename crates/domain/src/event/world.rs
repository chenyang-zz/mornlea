use crate::biomes::BiomeSection;
use crate::dimension::Dimension;
use crate::identity::DomainError;
use crate::locations::{BlockPos, ChunkPos};
use crate::sections::{
    MAX_Y, MIN_Y, PalettedSection, SECTIONS_PER_CHUNK, chunk_block_index, chunk_of,
    registered_block,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChunkSnapshotParts {
    pub dimension: Dimension,
    pub chunk: ChunkPos,
    pub revision: u64,
    pub sections: Box<[PalettedSection; SECTIONS_PER_CHUNK]>,
    pub biomes: Box<[BiomeSection; SECTIONS_PER_CHUNK]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChunkSnapshot {
    dimension: Dimension,
    chunk: ChunkPos,
    revision: u64,
    sections: Box<[PalettedSection; SECTIONS_PER_CHUNK]>,
    biomes: Box<[BiomeSection; SECTIONS_PER_CHUNK]>,
}

impl ChunkSnapshot {
    /// Rejects a zero chunk revision.
    pub fn try_new(parts: ChunkSnapshotParts) -> Result<Self, DomainError> {
        if parts.revision == 0 {
            return Err(DomainError::InvalidRevision);
        }
        Ok(Self {
            dimension: parts.dimension,
            chunk: parts.chunk,
            revision: parts.revision,
            sections: parts.sections,
            biomes: parts.biomes,
        })
    }

    pub fn dimension(&self) -> Dimension {
        self.dimension
    }

    pub fn chunk(&self) -> ChunkPos {
        self.chunk
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn into_parts(self) -> ChunkSnapshotParts {
        ChunkSnapshotParts {
            dimension: self.dimension,
            chunk: self.chunk,
            revision: self.revision,
            sections: self.sections,
            biomes: self.biomes,
        }
    }

    pub fn sections(&self) -> &[PalettedSection] {
        &self.sections[..]
    }

    pub fn biomes(&self) -> &[BiomeSection] {
        &self.biomes[..]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockChange {
    position: BlockPos,
    block: u16,
}

impl BlockChange {
    /// Rejects an unregistered block ID.
    pub fn try_new(position: BlockPos, block: u16) -> Result<Self, DomainError> {
        if !registered_block(block) {
            return Err(DomainError::InvalidBlock);
        }
        Ok(Self { position, block })
    }

    pub fn position(self) -> BlockPos {
        self.position
    }

    pub fn block(self) -> u16 {
        self.block
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockChangesParts {
    pub dimension: Dimension,
    pub chunk: ChunkPos,
    pub base_revision: u64,
    pub new_revision: u64,
    pub changes: Box<[BlockChange]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockChanges {
    dimension: Dimension,
    chunk: ChunkPos,
    base_revision: u64,
    new_revision: u64,
    changes: Box<[BlockChange]>,
}

impl BlockChanges {
    /// Checks revision `base + 1` (with `base >= 1`), batch cap, chunk bounds, and strictly increasing block index.
    pub fn try_new(parts: BlockChangesParts) -> Result<Self, DomainError> {
        if parts.changes.len() > crate::MAX_SEMANTIC_BATCH_RECORDS {
            return Err(DomainError::BatchTooLarge);
        }
        if parts.base_revision == 0
            || parts.base_revision == u64::MAX
            || parts.new_revision != parts.base_revision + 1
        {
            return Err(DomainError::InvalidRevision);
        }
        let mut previous: Option<u32> = None;
        for change in &parts.changes {
            let position = change.position();
            if position.y() < MIN_Y || position.y() >= MAX_Y {
                return Err(DomainError::InvalidBlockY);
            }
            if chunk_of(position) != parts.chunk {
                return Err(DomainError::InvalidBlockChunk);
            }
            let index = chunk_block_index(position);
            if previous.is_some_and(|last| index <= last) {
                return Err(DomainError::InvalidChangeOrder);
            }
            previous = Some(index);
        }
        Ok(Self {
            dimension: parts.dimension,
            chunk: parts.chunk,
            base_revision: parts.base_revision,
            new_revision: parts.new_revision,
            changes: parts.changes,
        })
    }

    pub fn dimension(&self) -> Dimension {
        self.dimension
    }

    pub fn chunk(&self) -> ChunkPos {
        self.chunk
    }

    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }

    pub fn new_revision(&self) -> u64 {
        self.new_revision
    }

    pub fn changes(&self) -> &[BlockChange] {
        &self.changes
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForgetChunksParts {
    pub dimension: Dimension,
    pub chunks: Box<[ChunkPos]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForgetChunks {
    dimension: Dimension,
    chunks: Box<[ChunkPos]>,
}

impl ForgetChunks {
    /// Rejects empty, oversized, or duplicate-containing batches while preserving input order.
    pub fn try_new(parts: ForgetChunksParts) -> Result<Self, DomainError> {
        if parts.chunks.len() > crate::MAX_SEMANTIC_BATCH_RECORDS {
            return Err(DomainError::BatchTooLarge);
        }
        if parts.chunks.is_empty() {
            return Err(DomainError::InvalidForgetChunks);
        }
        let mut ordered = reserve_sorted_scratch(parts.chunks.len())?;
        ordered.extend_from_slice(&parts.chunks);
        ordered.sort_unstable();
        if ordered.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(DomainError::InvalidForgetChunks);
        }
        Ok(Self {
            dimension: parts.dimension,
            chunks: parts.chunks,
        })
    }

    pub fn dimension(&self) -> Dimension {
        self.dimension
    }

    pub fn chunks(&self) -> &[ChunkPos] {
        &self.chunks
    }
}

fn reserve_sorted_scratch(count: usize) -> Result<Vec<ChunkPos>, DomainError> {
    let mut scratch: Vec<ChunkPos> = Vec::new();
    scratch
        .try_reserve_exact(count)
        .map_err(|_| DomainError::Allocation)?;
    Ok(scratch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocation_failure_maps_to_typed_error() {
        assert_eq!(
            reserve_sorted_scratch(usize::MAX),
            Err(DomainError::Allocation)
        );
    }
}
