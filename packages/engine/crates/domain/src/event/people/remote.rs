use super::*;

/// One remote player the subscriber can newly see.
///
/// The record is the complete identity and body of a peer session at the tick
/// it became visible, which is why it carries the name a spawn needs and the
/// state batch does not repeat.
#[derive(Clone, Debug, PartialEq)]
pub struct RemotePlayerSpawn {
    player_id: PlayerId,
    display_name: DisplayName,
    server_tick: u64,
    dimension: Dimension,
    position: FiniteVec3,
    look: LookAngles,
}

/// Parts of one remote-player spawn.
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
    /// Wraps one remote-player spawn.
    ///
    /// Construction is total and named `new` rather than `try_new` because
    /// every part is an already-validated domain value: the identity is a
    /// checked `PlayerId`, the name a canonical `DisplayName`, the dimension
    /// one of the two playable ones, and the pose and the look already finite.
    /// Together those are the exact Go `RemotePlayerSpawn.Validate` rule,
    /// including the absent pitch bound and the admitted zero tick.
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

/// One remote player that left the subscriber's visibility.
///
/// The Go packet is derived from the visibility difference rather than from a
/// liveness event, so it carries no reason and no position: the identity alone
/// names what the mirror has to forget.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemotePlayerDespawn {
    player_id: PlayerId,
}

impl RemotePlayerDespawn {
    /// Wraps one remote-player despawn.
    ///
    /// Construction is total because the identity is already a checked
    /// `PlayerId`, which is the whole Go `RemotePlayerDespawn.Validate` rule.
    pub fn new(player_id: PlayerId) -> Self {
        Self { player_id }
    }

    pub fn player_id(self) -> PlayerId {
        self.player_id
    }
}

/// One remote player's body at one tick inside a visibility batch.
///
/// The record omits the enclosing tick because the batch owns it: a batch is
/// one publish instant, so a record carrying its own tick could disagree with
/// the batch that holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemotePlayerState {
    player_id: PlayerId,
    dimension: Dimension,
    position: FiniteVec3,
    look: LookAngles,
    reset: bool,
}

/// Parts of one remote-player state record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemotePlayerStateParts {
    pub player_id: PlayerId,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub look: LookAngles,
    pub reset: bool,
}

impl RemotePlayerState {
    /// Wraps one remote-player state record.
    ///
    /// Construction is total for the same reason as the spawn: every part is
    /// already validated, and the Go `RemotePlayerState.validate` rule adds
    /// nothing beyond that. The reset bit is the per-record replay marker a
    /// mirror needs, so the record keeps it rather than the batch collapsing
    /// it into one flag.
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

/// Parts of one remote-player state batch.
#[derive(Clone, Debug, PartialEq)]
pub struct RemotePlayerStatesParts {
    pub server_tick: u64,
    pub states: Box<[RemotePlayerState]>,
}

/// The per-tick body batch for the remote players one subscriber can see.
#[derive(Clone, Debug, PartialEq)]
pub struct RemotePlayerStates {
    server_tick: u64,
    states: Box<[RemotePlayerState]>,
}

impl RemotePlayerStates {
    /// Wraps one batch, requiring a nonempty batch of strictly increasing
    /// identities.
    ///
    /// The order is the Go rule: the authority publishes the batch sorted by
    /// raw UUID bytes, so a mirror that applied the records in the order given
    /// would reach the same end state only if the order is the published one.
    /// Strictness rules out a duplicate as well, which would otherwise apply
    /// one record on top of itself. A zero tick is admitted because the tick is
    /// the publish instant rather than a liveness marker.
    ///
    /// The 7-record wire maximum is not checked here: it is a transport budget
    /// the protocol layer applies when it splits a batch for a frame, and a
    /// domain rule refusing eight records would disagree with an authority
    /// that publishes them in two frames. The shared
    /// `MAX_SEMANTIC_BATCH_RECORDS` work cap is the domain's own bound and is
    /// checked before the emptiness and identity-order relations.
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

    /// The batch's records in the order the authority published them.
    pub fn states(&self) -> &[RemotePlayerState] {
        &self.states
    }
}
