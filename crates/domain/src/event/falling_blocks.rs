use crate::dimension::Dimension;
use crate::identity::{DomainError, FallingBlockId};
use crate::sections::registered_block;
use crate::values::FiniteVec3;

pub const MAX_RESIDENT_FALLING_BLOCKS: usize = 256;
pub const FALLING_BLOCK_BATCH_CAP: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallingBlockSpawnRecordParts {
    pub id: FallingBlockId,
    pub block_state: u16,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallingBlockSpawnRecord {
    id: FallingBlockId,
    block_state: u16,
    dimension: Dimension,
    position: FiniteVec3,
    velocity: FiniteVec3,
}

impl FallingBlockSpawnRecord {
    /// Rejects unregistered block state IDs.
    pub fn try_new(parts: FallingBlockSpawnRecordParts) -> Result<Self, DomainError> {
        if !registered_block(parts.block_state) {
            return Err(DomainError::InvalidBlock);
        }
        Ok(Self {
            id: parts.id,
            block_state: parts.block_state,
            dimension: parts.dimension,
            position: parts.position,
            velocity: parts.velocity,
        })
    }

    pub fn id(self) -> FallingBlockId {
        self.id
    }

    pub fn block_state(self) -> u16 {
        self.block_state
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

#[derive(Clone, Debug, PartialEq)]
pub struct FallingBlockSpawnParts {
    pub server_tick: u64,
    pub spawns: Box<[FallingBlockSpawnRecord]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FallingBlockSpawn {
    server_tick: u64,
    spawns: Box<[FallingBlockSpawnRecord]>,
}

impl FallingBlockSpawn {
    /// Rejects batches above `FALLING_BLOCK_BATCH_CAP`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: FallingBlockSpawnParts) -> Result<Self, DomainError> {
        if parts.spawns.len() > FALLING_BLOCK_BATCH_CAP {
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

    pub fn spawns(&self) -> &[FallingBlockSpawnRecord] {
        &self.spawns
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallingBlockStateRecordParts {
    pub id: FallingBlockId,
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallingBlockStateRecord {
    id: FallingBlockId,
    position: FiniteVec3,
    velocity: FiniteVec3,
}

impl FallingBlockStateRecord {
    pub fn new(parts: FallingBlockStateRecordParts) -> Self {
        Self {
            id: parts.id,
            position: parts.position,
            velocity: parts.velocity,
        }
    }

    pub fn id(self) -> FallingBlockId {
        self.id
    }

    pub fn position(self) -> FiniteVec3 {
        self.position
    }

    pub fn velocity(self) -> FiniteVec3 {
        self.velocity
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FallingBlockStateParts {
    pub server_tick: u64,
    pub states: Box<[FallingBlockStateRecord]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FallingBlockState {
    server_tick: u64,
    states: Box<[FallingBlockStateRecord]>,
}

impl FallingBlockState {
    /// Rejects batches above `FALLING_BLOCK_BATCH_CAP`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: FallingBlockStateParts) -> Result<Self, DomainError> {
        if parts.states.len() > FALLING_BLOCK_BATCH_CAP {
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

    pub fn states(&self) -> &[FallingBlockStateRecord] {
        &self.states
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FallingBlockDespawnParts {
    pub server_tick: u64,
    pub ids: Box<[FallingBlockId]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FallingBlockDespawn {
    server_tick: u64,
    ids: Box<[FallingBlockId]>,
}

impl FallingBlockDespawn {
    /// Rejects batches above `FALLING_BLOCK_BATCH_CAP`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: FallingBlockDespawnParts) -> Result<Self, DomainError> {
        if parts.ids.len() > FALLING_BLOCK_BATCH_CAP {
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

    pub fn ids(&self) -> &[FallingBlockId] {
        &self.ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::{ANVIL, BLOCK_ID_MAX, SAND};

    fn spawn_record(id: u64, block_state: u16) -> Result<FallingBlockSpawnRecord, DomainError> {
        FallingBlockSpawnRecord::try_new(FallingBlockSpawnRecordParts {
            id: FallingBlockId::try_new(id)?,
            block_state,
            dimension: Dimension::OVERWORLD,
            position: FiniteVec3::try_new([1.5, 65.0, -2.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0, -0.04, 0.0]).unwrap(),
        })
    }

    fn state_record(id: u64) -> FallingBlockStateRecord {
        FallingBlockStateRecord::new(FallingBlockStateRecordParts {
            id: FallingBlockId::try_new(id).unwrap(),
            position: FiniteVec3::try_new([1.5, 64.5, -2.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0, -0.08, 0.0]).unwrap(),
        })
    }

    #[test]
    fn falling_block_id_and_spawn_record_validate_boundaries() {
        assert_eq!(
            FallingBlockId::try_new(0),
            Err(DomainError::InvalidIdentity)
        );
        let ok = spawn_record(7, ANVIL).unwrap();
        assert_eq!(ok.id().get(), 7);
        assert_eq!(ok.block_state(), ANVIL);
        assert_eq!(ok.dimension(), Dimension::OVERWORLD);
        assert_eq!(ok.position().get(), [1.5, 65.0, -2.5]);
        assert_eq!(ok.velocity().get(), [0.0, -0.04, 0.0]);
        assert_eq!(
            spawn_record(7, BLOCK_ID_MAX),
            Err(DomainError::InvalidBlock)
        );
    }

    #[test]
    fn falling_block_batches_enforce_non_empty_cap_and_strict_id_order() {
        assert_eq!(
            FallingBlockSpawn::try_new(FallingBlockSpawnParts {
                server_tick: 1,
                spawns: Vec::new().into_boxed_slice(),
            }),
            Err(DomainError::EmptyStateBatch)
        );
        assert_eq!(
            FallingBlockSpawn::try_new(FallingBlockSpawnParts {
                server_tick: 1,
                spawns: vec![
                    spawn_record(2, SAND).unwrap(),
                    spawn_record(2, SAND).unwrap(),
                ]
                .into_boxed_slice(),
            }),
            Err(DomainError::InvalidStateOrder)
        );
        let max_spawns: Vec<_> = (1..=FALLING_BLOCK_BATCH_CAP as u64)
            .map(|id| spawn_record(id, SAND).unwrap())
            .collect();
        let batch = FallingBlockSpawn::try_new(FallingBlockSpawnParts {
            server_tick: 12,
            spawns: max_spawns.into_boxed_slice(),
        })
        .unwrap();
        assert_eq!(batch.server_tick(), 12);
        assert_eq!(batch.spawns().len(), FALLING_BLOCK_BATCH_CAP);

        let too_many: Vec<_> = (1..=(FALLING_BLOCK_BATCH_CAP as u64 + 1))
            .map(|id| spawn_record(id, SAND).unwrap())
            .collect();
        assert_eq!(
            FallingBlockSpawn::try_new(FallingBlockSpawnParts {
                server_tick: 12,
                spawns: too_many.into_boxed_slice(),
            }),
            Err(DomainError::BatchTooLarge)
        );

        assert_eq!(
            FallingBlockState::try_new(FallingBlockStateParts {
                server_tick: 2,
                states: Vec::new().into_boxed_slice(),
            }),
            Err(DomainError::EmptyStateBatch)
        );
        assert_eq!(
            FallingBlockState::try_new(FallingBlockStateParts {
                server_tick: 2,
                states: vec![state_record(5), state_record(4)].into_boxed_slice(),
            }),
            Err(DomainError::InvalidStateOrder)
        );
        let state_batch = FallingBlockState::try_new(FallingBlockStateParts {
            server_tick: 13,
            states: vec![state_record(3), state_record(9)].into_boxed_slice(),
        })
        .unwrap();
        assert_eq!(state_batch.server_tick(), 13);
        assert_eq!(state_batch.states().len(), 2);

        let over_states: Vec<_> = (1..=(FALLING_BLOCK_BATCH_CAP as u64 + 1))
            .map(state_record)
            .collect();
        assert_eq!(
            FallingBlockState::try_new(FallingBlockStateParts {
                server_tick: 13,
                states: over_states.into_boxed_slice(),
            }),
            Err(DomainError::BatchTooLarge)
        );

        assert_eq!(
            FallingBlockDespawn::try_new(FallingBlockDespawnParts {
                server_tick: 3,
                ids: Vec::new().into_boxed_slice(),
            }),
            Err(DomainError::EmptyStateBatch)
        );
        assert_eq!(
            FallingBlockDespawn::try_new(FallingBlockDespawnParts {
                server_tick: 3,
                ids: vec![
                    FallingBlockId::try_new(4).unwrap(),
                    FallingBlockId::try_new(4).unwrap(),
                ]
                .into_boxed_slice(),
            }),
            Err(DomainError::InvalidStateOrder)
        );
        let over_ids: Vec<_> = (1..=(FALLING_BLOCK_BATCH_CAP as u64 + 1))
            .map(|id| FallingBlockId::try_new(id).unwrap())
            .collect();
        assert_eq!(
            FallingBlockDespawn::try_new(FallingBlockDespawnParts {
                server_tick: 14,
                ids: over_ids.into_boxed_slice(),
            }),
            Err(DomainError::BatchTooLarge)
        );
        let despawn = FallingBlockDespawn::try_new(FallingBlockDespawnParts {
            server_tick: 14,
            ids: vec![
                FallingBlockId::try_new(1).unwrap(),
                FallingBlockId::try_new(8).unwrap(),
            ]
            .into_boxed_slice(),
        })
        .unwrap();
        assert_eq!(despawn.server_tick(), 14);
        assert_eq!(despawn.ids().len(), 2);
    }
}
