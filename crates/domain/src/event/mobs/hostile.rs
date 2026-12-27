use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostileSpawnRecord {
    id: HostileId,
    dimension: Dimension,
    position: FiniteVec3,
    yaw: f32,
    health: u8,
    kind: HostileKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostileSpawnRecordParts {
    pub id: HostileId,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub yaw: f32,
    pub health: u8,
    pub kind: HostileKind,
}

impl HostileSpawnRecord {
    /// Checks dimension (overworld), finite yaw, and health in `1..=MAX_HEALTH`.
    pub fn try_new(parts: HostileSpawnRecordParts) -> Result<Self, DomainError> {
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

    pub fn id(self) -> HostileId {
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

    pub fn kind(self) -> HostileKind {
        self.kind
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostileStateRecord {
    id: HostileId,
    position: FiniteVec3,
    velocity: FiniteVec3,
    yaw: f32,
    health: u8,
    kind: HostileKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostileStateRecordParts {
    pub id: HostileId,
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
    pub yaw: f32,
    pub health: u8,
    pub kind: HostileKind,
}

impl HostileStateRecord {
    /// Checks finite yaw and health in `1..=MAX_HEALTH`.
    pub fn try_new(parts: HostileStateRecordParts) -> Result<Self, DomainError> {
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
            kind: parts.kind,
        })
    }

    pub fn id(self) -> HostileId {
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

    pub fn kind(self) -> HostileKind {
        self.kind
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostileSpawnParts {
    pub server_tick: u64,
    pub spawns: Box<[HostileSpawnRecord]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostileSpawn {
    server_tick: u64,
    spawns: Box<[HostileSpawnRecord]>,
}

impl HostileSpawn {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: HostileSpawnParts) -> Result<Self, DomainError> {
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

    pub fn spawns(&self) -> &[HostileSpawnRecord] {
        &self.spawns
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostileStateParts {
    pub server_tick: u64,
    pub states: Box<[HostileStateRecord]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostileState {
    server_tick: u64,
    states: Box<[HostileStateRecord]>,
}

impl HostileState {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: HostileStateParts) -> Result<Self, DomainError> {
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

    pub fn states(&self) -> &[HostileStateRecord] {
        &self.states
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostileDespawnParts {
    pub server_tick: u64,
    pub ids: Box<[HostileId]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostileDespawn {
    server_tick: u64,
    ids: Box<[HostileId]>,
}

impl HostileDespawn {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: HostileDespawnParts) -> Result<Self, DomainError> {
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

    pub fn ids(&self) -> &[HostileId] {
        &self.ids
    }
}
