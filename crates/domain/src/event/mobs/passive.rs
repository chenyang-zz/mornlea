use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassiveSpawnRecord {
    id: PassiveId,
    dimension: Dimension,
    position: FiniteVec3,
    yaw: f32,
    health: u8,
    kind: PassiveKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassiveSpawnRecordParts {
    pub id: PassiveId,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub yaw: f32,
    pub health: u8,
    pub kind: PassiveKind,
}

impl PassiveSpawnRecord {
    /// Checks dimension (overworld), finite yaw, and health in `1..=MAX_HEALTH`.
    pub fn try_new(parts: PassiveSpawnRecordParts) -> Result<Self, DomainError> {
        if parts.dimension != Dimension::OVERWORLD {
            return Err(DomainError::InvalidDimension);
        }
        if !parts.yaw.is_finite() {
            return Err(DomainError::NonFiniteRotation);
        }
        if parts.health == 0 || parts.health > MAX_HEALTH {
            return Err(DomainError::InvalidSurvivalValue);
        }
        Ok(Self {
            id: parts.id,
            dimension: parts.dimension,
            position: parts.position,
            yaw: parts.yaw,
            health: parts.health,
            kind: parts.kind,
        })
    }

    pub fn id(self) -> PassiveId {
        self.id
    }

    pub fn dimension(self) -> Dimension {
        self.dimension
    }

    pub fn position(self) -> FiniteVec3 {
        self.position
    }

    pub fn yaw(self) -> f32 {
        self.yaw
    }

    pub fn health(self) -> u8 {
        self.health
    }

    pub fn kind(self) -> PassiveKind {
        self.kind
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassiveStateRecord {
    id: PassiveId,
    position: FiniteVec3,
    velocity: FiniteVec3,
    yaw: f32,
    health: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassiveStateRecordParts {
    pub id: PassiveId,
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
    pub yaw: f32,
    pub health: u8,
}

impl PassiveStateRecord {
    /// Checks finite yaw and health in `1..=MAX_HEALTH`.
    pub fn try_new(parts: PassiveStateRecordParts) -> Result<Self, DomainError> {
        if !parts.yaw.is_finite() {
            return Err(DomainError::NonFiniteRotation);
        }
        if parts.health == 0 || parts.health > MAX_HEALTH {
            return Err(DomainError::InvalidSurvivalValue);
        }
        Ok(Self {
            id: parts.id,
            position: parts.position,
            velocity: parts.velocity,
            yaw: parts.yaw,
            health: parts.health,
        })
    }

    pub fn id(self) -> PassiveId {
        self.id
    }

    pub fn position(self) -> FiniteVec3 {
        self.position
    }

    pub fn velocity(self) -> FiniteVec3 {
        self.velocity
    }

    pub fn yaw(self) -> f32 {
        self.yaw
    }

    pub fn health(self) -> u8 {
        self.health
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PassiveDespawnRecord {
    id: PassiveId,
    reason: PassiveDespawnReason,
}

impl PassiveDespawnRecord {
    pub fn new(id: PassiveId, reason: PassiveDespawnReason) -> Self {
        Self { id, reason }
    }

    pub fn id(self) -> PassiveId {
        self.id
    }

    pub fn reason(self) -> PassiveDespawnReason {
        self.reason
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassiveSpawnParts {
    pub server_tick: u64,
    pub spawns: Box<[PassiveSpawnRecord]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassiveSpawn {
    server_tick: u64,
    spawns: Box<[PassiveSpawnRecord]>,
}

impl PassiveSpawn {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: PassiveSpawnParts) -> Result<Self, DomainError> {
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

    pub fn spawns(&self) -> &[PassiveSpawnRecord] {
        &self.spawns
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassiveStateParts {
    pub server_tick: u64,
    pub states: Box<[PassiveStateRecord]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassiveState {
    server_tick: u64,
    states: Box<[PassiveStateRecord]>,
}

impl PassiveState {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: PassiveStateParts) -> Result<Self, DomainError> {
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

    pub fn states(&self) -> &[PassiveStateRecord] {
        &self.states
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PassiveDespawnParts {
    pub server_tick: u64,
    pub despawns: Box<[PassiveDespawnRecord]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PassiveDespawn {
    server_tick: u64,
    despawns: Box<[PassiveDespawnRecord]>,
}

impl PassiveDespawn {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: PassiveDespawnParts) -> Result<Self, DomainError> {
        if parts.despawns.len() > crate::MAX_SEMANTIC_BATCH_RECORDS {
            return Err(DomainError::BatchTooLarge);
        }
        if parts.despawns.is_empty() {
            return Err(DomainError::EmptyStateBatch);
        }
        if parts
            .despawns
            .windows(2)
            .any(|pair| pair[0].id >= pair[1].id)
        {
            return Err(DomainError::InvalidStateOrder);
        }
        Ok(Self {
            server_tick: parts.server_tick,
            despawns: parts.despawns,
        })
    }

    pub fn server_tick(&self) -> u64 {
        self.server_tick
    }

    pub fn despawns(&self) -> &[PassiveDespawnRecord] {
        &self.despawns
    }
}
