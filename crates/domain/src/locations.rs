use crate::identity::DomainError;

const DROPS_PER_CHUNK: u8 = 32;

const FURNACES_PER_CHUNK: u8 = 32;

const CHESTS_PER_CHUNK: u8 = 16;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChunkPos {
    x: i32,
    z: i32,
}

impl ChunkPos {
    pub fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    pub fn x(self) -> i32 {
        self.x
    }

    pub fn z(self) -> i32 {
        self.z
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BlockPos {
    x: i32,
    y: i32,
    z: i32,
}

impl BlockPos {
    pub const ORIGIN: Self = Self { x: 0, y: 0, z: 0 };

    pub fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    pub fn x(self) -> i32 {
        self.x
    }

    pub fn y(self) -> i32 {
        self.y
    }

    pub fn z(self) -> i32 {
        self.z
    }
}

/// Authoritative drop identity; derives `Ord` over `(dimension, chunk, slot, generation)`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DropId {
    dimension: i32,
    chunk: ChunkPos,
    slot: u8,
    generation: u32,
}

impl DropId {
    /// Rejects `slot >= DROPS_PER_CHUNK` or `generation == 0` (dimension is unchecked).
    pub fn try_new(
        dimension: i32,
        chunk: ChunkPos,
        slot: u8,
        generation: u32,
    ) -> Result<Self, DomainError> {
        if slot >= DROPS_PER_CHUNK {
            return Err(DomainError::InvalidDropSlot);
        }
        if generation == 0 {
            return Err(DomainError::InvalidDropGeneration);
        }
        Ok(Self {
            dimension,
            chunk,
            slot,
            generation,
        })
    }

    pub fn dimension(self) -> i32 {
        self.dimension
    }

    pub fn chunk(self) -> ChunkPos {
        self.chunk
    }

    pub fn slot(self) -> u8 {
        self.slot
    }

    pub fn generation(self) -> u32 {
        self.generation
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ContainerKind {
    Furnace,
    Chest,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ContainerRef {
    chunk: ChunkPos,
    kind: ContainerKind,
    slot: u8,
    generation: u32,
}

impl ContainerRef {
    /// Rejects an out-of-range slot for `kind` or `generation == 0`.
    pub fn try_new(
        chunk: ChunkPos,
        kind: ContainerKind,
        slot: u8,
        generation: u32,
    ) -> Result<Self, DomainError> {
        let slots = match kind {
            ContainerKind::Furnace => FURNACES_PER_CHUNK,
            ContainerKind::Chest => CHESTS_PER_CHUNK,
        };
        if slot >= slots {
            return Err(DomainError::InvalidContainerSlot);
        }
        if generation == 0 {
            return Err(DomainError::InvalidContainerGeneration);
        }
        Ok(Self {
            chunk,
            kind,
            slot,
            generation,
        })
    }

    pub fn chunk(self) -> ChunkPos {
        self.chunk
    }

    pub fn kind(self) -> ContainerKind {
        self.kind
    }

    pub fn slot(self) -> u8 {
        self.slot
    }

    pub fn generation(self) -> u32 {
        self.generation
    }
}
