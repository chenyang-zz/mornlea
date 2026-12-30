use crate::dimension::Dimension;
use crate::identity::{DomainError, PrimedTntId};
use crate::values::FiniteVec3;

pub const MAX_RESIDENT_PRIMED_TNT: usize = 256;
pub const PRIMED_TNT_BATCH_CAP: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrimedTntSpawnRecordParts {
    pub id: PrimedTntId,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
    pub fuse: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrimedTntSpawnRecord {
    id: PrimedTntId,
    dimension: Dimension,
    position: FiniteVec3,
    velocity: FiniteVec3,
    fuse: u16,
}

impl PrimedTntSpawnRecord {
    pub fn new(parts: PrimedTntSpawnRecordParts) -> Self {
        Self {
            id: parts.id,
            dimension: parts.dimension,
            position: parts.position,
            velocity: parts.velocity,
            fuse: parts.fuse,
        }
    }

    pub fn id(self) -> PrimedTntId {
        self.id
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

    pub fn fuse(self) -> u16 {
        self.fuse
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrimedTntSpawnParts {
    pub server_tick: u64,
    pub spawns: Box<[PrimedTntSpawnRecord]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrimedTntSpawn {
    server_tick: u64,
    spawns: Box<[PrimedTntSpawnRecord]>,
}

impl PrimedTntSpawn {
    /// Rejects batches above `PRIMED_TNT_BATCH_CAP`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: PrimedTntSpawnParts) -> Result<Self, DomainError> {
        if parts.spawns.len() > PRIMED_TNT_BATCH_CAP {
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

    pub fn spawns(&self) -> &[PrimedTntSpawnRecord] {
        &self.spawns
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrimedTntStateRecordParts {
    pub id: PrimedTntId,
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
    pub fuse: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrimedTntStateRecord {
    id: PrimedTntId,
    position: FiniteVec3,
    velocity: FiniteVec3,
    fuse: u16,
}

impl PrimedTntStateRecord {
    pub fn new(parts: PrimedTntStateRecordParts) -> Self {
        Self {
            id: parts.id,
            position: parts.position,
            velocity: parts.velocity,
            fuse: parts.fuse,
        }
    }

    pub fn id(self) -> PrimedTntId {
        self.id
    }

    pub fn position(self) -> FiniteVec3 {
        self.position
    }

    pub fn velocity(self) -> FiniteVec3 {
        self.velocity
    }

    pub fn fuse(self) -> u16 {
        self.fuse
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrimedTntStateParts {
    pub server_tick: u64,
    pub states: Box<[PrimedTntStateRecord]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrimedTntState {
    server_tick: u64,
    states: Box<[PrimedTntStateRecord]>,
}

impl PrimedTntState {
    /// Rejects batches above `PRIMED_TNT_BATCH_CAP`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: PrimedTntStateParts) -> Result<Self, DomainError> {
        if parts.states.len() > PRIMED_TNT_BATCH_CAP {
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

    pub fn states(&self) -> &[PrimedTntStateRecord] {
        &self.states
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrimedTntDespawnParts {
    pub server_tick: u64,
    pub ids: Box<[PrimedTntId]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrimedTntDespawn {
    server_tick: u64,
    ids: Box<[PrimedTntId]>,
}

impl PrimedTntDespawn {
    /// Rejects batches above `PRIMED_TNT_BATCH_CAP`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: PrimedTntDespawnParts) -> Result<Self, DomainError> {
        if parts.ids.len() > PRIMED_TNT_BATCH_CAP {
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

    pub fn ids(&self) -> &[PrimedTntId] {
        &self.ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn_record(id: u64, fuse: u16) -> PrimedTntSpawnRecord {
        PrimedTntSpawnRecord::new(PrimedTntSpawnRecordParts {
            id: PrimedTntId::try_new(id).unwrap(),
            dimension: Dimension::OVERWORLD,
            position: FiniteVec3::try_new([1.5, 65.0, -2.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.02, 0.2, -0.02]).unwrap(),
            fuse,
        })
    }

    fn state_record(id: u64, fuse: u16) -> PrimedTntStateRecord {
        PrimedTntStateRecord::new(PrimedTntStateRecordParts {
            id: PrimedTntId::try_new(id).unwrap(),
            position: FiniteVec3::try_new([1.5, 64.8, -2.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.01, 0.16, -0.01]).unwrap(),
            fuse,
        })
    }

    #[test]
    fn primed_tnt_id_and_records_preserve_fields_and_fuse_boundaries() {
        assert_eq!(PrimedTntId::try_new(0), Err(DomainError::InvalidIdentity));
        for fuse in [0u16, 80, u16::MAX] {
            let spawn = spawn_record(7, fuse);
            assert_eq!(spawn.id().get(), 7);
            assert_eq!(spawn.dimension(), Dimension::OVERWORLD);
            assert_eq!(spawn.position().get(), [1.5, 65.0, -2.5]);
            assert_eq!(spawn.velocity().get(), [0.02, 0.2, -0.02]);
            assert_eq!(spawn.fuse(), fuse);

            let state = state_record(7, fuse);
            assert_eq!(state.id().get(), 7);
            assert_eq!(state.position().get(), [1.5, 64.8, -2.5]);
            assert_eq!(state.velocity().get(), [0.01, 0.16, -0.01]);
            assert_eq!(state.fuse(), fuse);
        }
    }

    #[test]
    fn primed_tnt_batches_enforce_non_empty_cap_and_strict_id_order() {
        assert_eq!(
            PrimedTntSpawn::try_new(PrimedTntSpawnParts {
                server_tick: 1,
                spawns: Vec::new().into_boxed_slice(),
            }),
            Err(DomainError::EmptyStateBatch)
        );
        assert_eq!(
            PrimedTntSpawn::try_new(PrimedTntSpawnParts {
                server_tick: 1,
                spawns: vec![spawn_record(2, 80), spawn_record(2, 79)].into_boxed_slice(),
            }),
            Err(DomainError::InvalidStateOrder)
        );
        let max_spawns: Vec<_> = (1..=PRIMED_TNT_BATCH_CAP as u64)
            .map(|id| spawn_record(id, 80))
            .collect();
        let batch = PrimedTntSpawn::try_new(PrimedTntSpawnParts {
            server_tick: 12,
            spawns: max_spawns.into_boxed_slice(),
        })
        .unwrap();
        assert_eq!(batch.server_tick(), 12);
        assert_eq!(batch.spawns().len(), PRIMED_TNT_BATCH_CAP);

        let too_many: Vec<_> = (1..=(PRIMED_TNT_BATCH_CAP as u64 + 1))
            .map(|id| spawn_record(id, 80))
            .collect();
        assert_eq!(
            PrimedTntSpawn::try_new(PrimedTntSpawnParts {
                server_tick: 12,
                spawns: too_many.into_boxed_slice(),
            }),
            Err(DomainError::BatchTooLarge)
        );

        assert_eq!(
            PrimedTntState::try_new(PrimedTntStateParts {
                server_tick: 2,
                states: Vec::new().into_boxed_slice(),
            }),
            Err(DomainError::EmptyStateBatch)
        );
        assert_eq!(
            PrimedTntState::try_new(PrimedTntStateParts {
                server_tick: 2,
                states: vec![state_record(5, 40), state_record(4, 39)].into_boxed_slice(),
            }),
            Err(DomainError::InvalidStateOrder)
        );
        let state_batch = PrimedTntState::try_new(PrimedTntStateParts {
            server_tick: 13,
            states: vec![state_record(3, 40), state_record(9, 12)].into_boxed_slice(),
        })
        .unwrap();
        assert_eq!(state_batch.server_tick(), 13);
        assert_eq!(state_batch.states().len(), 2);

        let over_states: Vec<_> = (1..=(PRIMED_TNT_BATCH_CAP as u64 + 1))
            .map(|id| state_record(id, 20))
            .collect();
        assert_eq!(
            PrimedTntState::try_new(PrimedTntStateParts {
                server_tick: 13,
                states: over_states.into_boxed_slice(),
            }),
            Err(DomainError::BatchTooLarge)
        );

        assert_eq!(
            PrimedTntDespawn::try_new(PrimedTntDespawnParts {
                server_tick: 3,
                ids: Vec::new().into_boxed_slice(),
            }),
            Err(DomainError::EmptyStateBatch)
        );
        assert_eq!(
            PrimedTntDespawn::try_new(PrimedTntDespawnParts {
                server_tick: 3,
                ids: vec![
                    PrimedTntId::try_new(4).unwrap(),
                    PrimedTntId::try_new(4).unwrap(),
                ]
                .into_boxed_slice(),
            }),
            Err(DomainError::InvalidStateOrder)
        );
        let over_ids: Vec<_> = (1..=(PRIMED_TNT_BATCH_CAP as u64 + 1))
            .map(|id| PrimedTntId::try_new(id).unwrap())
            .collect();
        assert_eq!(
            PrimedTntDespawn::try_new(PrimedTntDespawnParts {
                server_tick: 14,
                ids: over_ids.into_boxed_slice(),
            }),
            Err(DomainError::BatchTooLarge)
        );
        let despawn = PrimedTntDespawn::try_new(PrimedTntDespawnParts {
            server_tick: 14,
            ids: vec![
                PrimedTntId::try_new(1).unwrap(),
                PrimedTntId::try_new(8).unwrap(),
            ]
            .into_boxed_slice(),
        })
        .unwrap();
        assert_eq!(despawn.server_tick(), 14);
        assert_eq!(despawn.ids().len(), 2);
    }
}
