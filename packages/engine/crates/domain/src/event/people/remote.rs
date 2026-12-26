use super::*;

#[derive(Clone, Debug, PartialEq)]
pub struct RemotePlayerSpawn {
    player_id: PlayerId,
    display_name: DisplayName,
    server_tick: u64,
    dimension: Dimension,
    position: FiniteVec3,
    look: LookAngles,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RemotePlayerSpawnParts {
    pub player_id: PlayerId,
    pub display_name: DisplayName,
    pub server_tick: u64,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub look: LookAngles,
}

impl RemotePlayerSpawn {
    pub fn new(parts: RemotePlayerSpawnParts) -> Self {
        Self {
            player_id: parts.player_id,
            display_name: parts.display_name,
            server_tick: parts.server_tick,
            dimension: parts.dimension,
            position: parts.position,
            look: parts.look,
        }
    }

    pub fn player_id(&self) -> PlayerId {
        self.player_id
    }

    pub fn display_name(&self) -> &DisplayName {
        &self.display_name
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
pub struct RemotePlayerDespawn {
    player_id: PlayerId,
}

impl RemotePlayerDespawn {
    pub fn new(player_id: PlayerId) -> Self {
        Self { player_id }
    }

    pub fn player_id(self) -> PlayerId {
        self.player_id
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemotePlayerState {
    player_id: PlayerId,
    dimension: Dimension,
    position: FiniteVec3,
    look: LookAngles,
    reset: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemotePlayerStateParts {
    pub player_id: PlayerId,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub look: LookAngles,
    pub reset: bool,
}

impl RemotePlayerState {
    pub fn new(parts: RemotePlayerStateParts) -> Self {
        Self {
            player_id: parts.player_id,
            dimension: parts.dimension,
            position: parts.position,
            look: parts.look,
            reset: parts.reset,
        }
    }

    pub fn player_id(self) -> PlayerId {
        self.player_id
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
pub struct RemotePlayerStatesParts {
    pub server_tick: u64,
    pub states: Box<[RemotePlayerState]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RemotePlayerStates {
    server_tick: u64,
    states: Box<[RemotePlayerState]>,
}

impl RemotePlayerStates {
    /// Rejects batches above `MAX_SEMANTIC_BATCH_RECORDS`, empty batches, or non-increasing IDs.
    pub fn try_new(parts: RemotePlayerStatesParts) -> Result<Self, DomainError> {
        if parts.states.len() > crate::MAX_SEMANTIC_BATCH_RECORDS {
            return Err(DomainError::BatchTooLarge);
        }
        if parts.states.is_empty() {
            return Err(DomainError::EmptyStateBatch);
        }
        if parts
            .states
            .windows(2)
            .any(|pair| pair[0].player_id >= pair[1].player_id)
        {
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

    pub fn states(&self) -> &[RemotePlayerState] {
        &self.states
    }
}
