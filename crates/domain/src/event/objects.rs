use crate::dimension::Dimension;
use crate::identity::{DomainError, ProjectileId};
use crate::items::ItemStack;
use crate::locations::DropId;
use crate::values::FiniteVec3;

const MAX_CHUNK_BLOCK_INDEX: u32 = 98_304;

pub const MAX_RESIDENT_PROJECTILES: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectileKind {
    Shard,
    Arrow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileSpawnRecord {
    id: ProjectileId,
    kind: ProjectileKind,
    dimension: Dimension,
    position: FiniteVec3,
    velocity: FiniteVec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileSpawnRecordParts {
    pub id: ProjectileId,
    pub kind: ProjectileKind,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
}

impl ProjectileSpawnRecord {
    pub fn new(parts: ProjectileSpawnRecordParts) -> Self {
        Self {
            id: parts.id,
            kind: parts.kind,
            dimension: parts.dimension,
            position: parts.position,
            velocity: parts.velocity,
        }
    }

    pub fn id(self) -> ProjectileId {
        self.id
    }

    pub fn kind(self) -> ProjectileKind {
        self.kind
    }

    pub fn dimension(self) -> Dimension {
        self.dimension
    }

    pub fn position(self) -> FiniteVec3 {
        self.position
    }

    pub fn velocity(self) -> FiniteVec3 {
        self.velocity
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileStateRecord {
    id: ProjectileId,
    position: FiniteVec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileStateRecordParts {
    pub id: ProjectileId,
    pub position: FiniteVec3,
}

impl ProjectileStateRecord {
    pub fn new(parts: ProjectileStateRecordParts) -> Self {
        Self {
            id: parts.id,
            position: parts.position,
        }
    }

    pub fn id(self) -> ProjectileId {
        self.id
    }

    pub fn position(self) -> FiniteVec3 {
        self.position
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileSpawnParts {
    pub server_tick: u64,
    pub spawns: Box<[ProjectileSpawnRecord]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileSpawn {
    server_tick: u64,
    spawns: Box<[ProjectileSpawnRecord]>,
}

impl ProjectileSpawn {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: ProjectileSpawnParts) -> Result<Self, DomainError> {
        if parts.spawns.len() > crate::MAX_SEMANTIC_BATCH_RECORDS {
            return Err(DomainError::BatchTooLarge);
        }
        if parts.spawns.is_empty() {
            return Err(DomainError::EmptyStateBatch);
        }
        if parts.spawns.windows(2).any(|pair| pair[0].id >= pair[1].id) {
            return Err(DomainError::InvalidStateOrder);
        }
        Ok(Self {
            server_tick: parts.server_tick,
            spawns: parts.spawns,
        })
    }

    pub fn server_tick(&self) -> u64 {
        self.server_tick
    }

    pub fn spawns(&self) -> &[ProjectileSpawnRecord] {
        &self.spawns
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileStateParts {
    pub server_tick: u64,
    pub states: Box<[ProjectileStateRecord]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileState {
    server_tick: u64,
    states: Box<[ProjectileStateRecord]>,
}

impl ProjectileState {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: ProjectileStateParts) -> Result<Self, DomainError> {
        if parts.states.len() > crate::MAX_SEMANTIC_BATCH_RECORDS {
            return Err(DomainError::BatchTooLarge);
        }
        if parts.states.is_empty() {
            return Err(DomainError::EmptyStateBatch);
        }
        if parts.states.windows(2).any(|pair| pair[0].id >= pair[1].id) {
            return Err(DomainError::InvalidStateOrder);
        }
        Ok(Self {
            server_tick: parts.server_tick,
            states: parts.states,
        })
    }

    pub fn server_tick(&self) -> u64 {
        self.server_tick
    }

    pub fn states(&self) -> &[ProjectileStateRecord] {
        &self.states
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectileDespawnParts {
    pub server_tick: u64,
    pub ids: Box<[ProjectileId]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectileDespawn {
    server_tick: u64,
    ids: Box<[ProjectileId]>,
}

impl ProjectileDespawn {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: ProjectileDespawnParts) -> Result<Self, DomainError> {
        if parts.ids.len() > crate::MAX_SEMANTIC_BATCH_RECORDS {
            return Err(DomainError::BatchTooLarge);
        }
        if parts.ids.is_empty() {
            return Err(DomainError::EmptyStateBatch);
        }
        if parts.ids.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(DomainError::InvalidStateOrder);
        }
        Ok(Self {
            server_tick: parts.server_tick,
            ids: parts.ids,
        })
    }

    pub fn server_tick(&self) -> u64 {
        self.server_tick
    }

    pub fn ids(&self) -> &[ProjectileId] {
        &self.ids
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemDropParts {
    pub id: DropId,
    pub block_index: u32,
    pub stack: ItemStack,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemDrop {
    id: DropId,
    block_index: u32,
    stack: ItemStack,
}

impl ItemDrop {
    /// Rejects a chunk-local block index at or above the chunk cell count.
    pub fn try_new(parts: ItemDropParts) -> Result<Self, DomainError> {
        if parts.block_index >= MAX_CHUNK_BLOCK_INDEX {
            return Err(DomainError::InvalidBlockIndex);
        }
        Ok(Self {
            id: parts.id,
            block_index: parts.block_index,
            stack: parts.stack,
        })
    }

    pub fn id(self) -> DropId {
        self.id
    }

    pub fn block_index(self) -> u32 {
        self.block_index
    }

    pub fn stack(self) -> ItemStack {
        self.stack
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemDropUpsertsParts {
    pub server_tick: u64,
    pub drops: Box<[ItemDrop]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemDropUpserts {
    server_tick: u64,
    drops: Box<[ItemDrop]>,
}

impl ItemDropUpserts {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: ItemDropUpsertsParts) -> Result<Self, DomainError> {
        if parts.drops.len() > crate::MAX_SEMANTIC_BATCH_RECORDS {
            return Err(DomainError::BatchTooLarge);
        }
        if parts.drops.is_empty() {
            return Err(DomainError::EmptyStateBatch);
        }
        if parts.drops.windows(2).any(|pair| pair[0].id >= pair[1].id) {
            return Err(DomainError::InvalidStateOrder);
        }
        Ok(Self {
            server_tick: parts.server_tick,
            drops: parts.drops,
        })
    }

    pub fn server_tick(&self) -> u64 {
        self.server_tick
    }

    pub fn drops(&self) -> &[ItemDrop] {
        &self.drops
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemDropRemovesParts {
    pub server_tick: u64,
    pub ids: Box<[DropId]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemDropRemoves {
    server_tick: u64,
    ids: Box<[DropId]>,
}

impl ItemDropRemoves {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: ItemDropRemovesParts) -> Result<Self, DomainError> {
        if parts.ids.len() > crate::MAX_SEMANTIC_BATCH_RECORDS {
            return Err(DomainError::BatchTooLarge);
        }
        if parts.ids.is_empty() {
            return Err(DomainError::EmptyStateBatch);
        }
        if parts.ids.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(DomainError::InvalidStateOrder);
        }
        Ok(Self {
            server_tick: parts.server_tick,
            ids: parts.ids,
        })
    }

    pub fn server_tick(&self) -> u64 {
        self.server_tick
    }

    pub fn ids(&self) -> &[DropId] {
        &self.ids
    }
}
