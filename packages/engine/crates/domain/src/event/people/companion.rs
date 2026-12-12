use super::*;

/// One companion the subscriber can newly see.
///
/// The Go spawn joins `companion.Definition` with the body, so the record
/// carries the name and the identity and nothing else from the definition: the
/// profile and the persona stay in the Agent service and never reach the wire.
#[derive(Clone, Debug, PartialEq)]
pub struct CompanionSpawn {
    id: CompanionId,
    name: CompanionName,
    server_tick: u64,
    dimension: Dimension,
    position: FiniteVec3,
    look: LookAngles,
}

/// Parts of one companion spawn.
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
    /// Wraps one companion spawn, checking the two companion-only rules.
    ///
    /// A companion lives in the overworld alone and looks inside the inclusive
    /// vertical range, which are the Go `CompanionSpawn.Validate` dimension
    /// rule and its `validCompanionPose` pitch rule. Everything else is
    /// already validated: the identity is a checked `CompanionId`, the name a
    /// canonical `CompanionName`, and the pose and the look already finite. A
    /// zero tick is admitted, exactly as on the remote-player records.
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

/// One companion that left the subscriber's visibility.
///
/// Like the remote-player despawn this is derived from the visibility
/// difference, so it carries the identity alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompanionDespawn {
    id: CompanionId,
}

impl CompanionDespawn {
    /// Wraps one companion despawn.
    ///
    /// Construction is total because the identity is already a checked
    /// `CompanionId`, which is the whole Go `CompanionDespawn.Validate` rule.
    pub fn new(id: CompanionId) -> Self {
        Self { id }
    }

    pub fn id(self) -> CompanionId {
        self.id
    }
}

/// One companion's body at one tick inside a visibility batch.
///
/// The record omits the enclosing tick for the same reason as the
/// remote-player record, and it omits the velocity, the ground bit and the
/// mining block the Go `CompanionUpdate` keeps for the simulation: those are
/// authority-side quantities the companion wire never carries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompanionState {
    id: CompanionId,
    dimension: Dimension,
    position: FiniteVec3,
    look: LookAngles,
    reset: bool,
}

/// Parts of one companion state record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompanionStateParts {
    pub id: CompanionId,
    pub dimension: Dimension,
    pub position: FiniteVec3,
    pub look: LookAngles,
    pub reset: bool,
}

impl CompanionState {
    /// Wraps one companion state record, checking the same two companion-only
    /// rules the spawn checks.
    ///
    /// The rules are shared with `CompanionSpawn::try_new` because the Go
    /// `CompanionState.validate` reads the same `validCompanionPose` predicate
    /// and the same overworld-only dimension rule, so a record the batch
    /// publishes can never be one the spawn would have refused.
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

/// Parts of one companion state batch.
#[derive(Clone, Debug, PartialEq)]
pub struct CompanionStatesParts {
    pub server_tick: u64,
    pub states: Box<[CompanionState]>,
}

/// The per-tick body batch for the companions one subscriber can see.
#[derive(Clone, Debug, PartialEq)]
pub struct CompanionStates {
    server_tick: u64,
    states: Box<[CompanionState]>,
}

impl CompanionStates {
    /// Wraps one companion batch, requiring a nonempty batch of strictly
    /// increasing identities.
    ///
    /// Every record is already a validated `CompanionState`, so the two
    /// companion-only rules were checked when the record was built and this
    /// constructor owns only the batch relations: the Go
    /// `CompanionStates.Validate` count and order rules. A zero tick is
    /// admitted, exactly as on the remote-player batch.
    ///
    /// The 4-record wire maximum is not checked here: it is the companion
    /// activity limit the protocol layer applies, and a domain rule refusing a
    /// fifth record would disagree with an authority that publishes the
    /// companions it has in more than one frame. The shared
    /// `MAX_SEMANTIC_BATCH_RECORDS` work cap is the domain's own bound and is
    /// checked before the emptiness and identity-order relations.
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

    /// The batch's records in the order the authority published them.
    pub fn states(&self) -> &[CompanionState] {
        &self.states
    }
}
