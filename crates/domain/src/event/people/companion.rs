use super::*;

#[derive(Clone, Debug, PartialEq)]
pub struct CompanionSpawn {
    id: CompanionId,
    name: CompanionName,
    server_tick: u64,
    dimension: Dimension,
    position: FiniteVec3,
    look: LookAngles,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompanionSpawnParts {
    pub id: CompanionId,
    pub name: CompanionName,
    pub server_tick: u64,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub look: LookAngles,
}

impl CompanionSpawn {
    /// Checks overworld dimension and pitch within `±FRAC_PI_2`.
    pub fn try_new(parts: CompanionSpawnParts) -> Result<Self, DomainError> {
        if parts.dimension != Dimension::OVERWORLD {
            return Err(DomainError::InvalidCompanionDimension);
        }
        if !companion_pitch_admits(parts.look.pitch()) {
            return Err(DomainError::InvalidCompanionPitch);
        }
        Ok(Self {
            id: parts.id,
            name: parts.name,
            server_tick: parts.server_tick,
            dimension: parts.dimension,
            position: parts.position,
            look: parts.look,
        })
    }

    pub fn id(&self) -> CompanionId {
        self.id
    }

    pub fn name(&self) -> &CompanionName {
        &self.name
    }

    pub fn server_tick(&self) -> u64 {
        self.server_tick
    }

    pub fn dimension(&self) -> Dimension {
        self.dimension
    }

    pub fn position(&self) -> FiniteVec3 {
        self.position
    }

    pub fn look(&self) -> LookAngles {
        self.look
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompanionDespawn {
    id: CompanionId,
}

impl CompanionDespawn {
    pub fn new(id: CompanionId) -> Self {
        Self { id }
    }

    pub fn id(self) -> CompanionId {
        self.id
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompanionState {
    id: CompanionId,
    dimension: Dimension,
    position: FiniteVec3,
    look: LookAngles,
    reset: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompanionStateParts {
    pub id: CompanionId,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub look: LookAngles,
    pub reset: bool,
}

impl CompanionState {
    /// Checks overworld dimension and pitch within `±FRAC_PI_2`.
    pub fn try_new(parts: CompanionStateParts) -> Result<Self, DomainError> {
        if parts.dimension != Dimension::OVERWORLD {
            return Err(DomainError::InvalidCompanionDimension);
        }
        if !companion_pitch_admits(parts.look.pitch()) {
            return Err(DomainError::InvalidCompanionPitch);
        }
        Ok(Self {
            id: parts.id,
            dimension: parts.dimension,
            position: parts.position,
            look: parts.look,
            reset: parts.reset,
        })
    }

    pub fn id(self) -> CompanionId {
        self.id
    }

    pub fn dimension(self) -> Dimension {
        self.dimension
    }

    pub fn position(self) -> FiniteVec3 {
        self.position
    }

    pub fn look(self) -> LookAngles {
        self.look
    }

    pub fn reset(self) -> bool {
        self.reset
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompanionStatesParts {
    pub server_tick: u64,
    pub states: Box<[CompanionState]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompanionStates {
    server_tick: u64,
    states: Box<[CompanionState]>,
}

impl CompanionStates {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: CompanionStatesParts) -> Result<Self, DomainError> {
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

    pub fn states(&self) -> &[CompanionState] {
        &self.states
    }
}
