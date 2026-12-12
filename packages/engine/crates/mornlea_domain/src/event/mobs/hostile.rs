use super::*;

/// One hostile the subscriber can newly see.
///
/// The record is the complete body of one mob at the tick it entered the
/// subscribed chunks: the spawn names the dimension the state batch omits,
/// and the kind because a mob keeps its behaviour category for its whole
/// life.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostileSpawnRecord {
    id: HostileId,
    dimension: Dimension,
    position: FiniteVec3,
    yaw: f32,
    health: u8,
    kind: HostileKind,
}

/// Parts of one hostile spawn record.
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
    /// Wraps one hostile spawn, checking dimension, yaw and health in that
    /// order.
    ///
    /// A hostile spawns in the overworld alone, which is the Go dimension
    /// rule; the yaw is a raw `f32` on this record, so its finiteness is
    /// checked here as `NonFiniteRotation` because a rotation is what the
    /// value names; and health has to sit inside `1..=MAX_HEALTH`, because a
    /// mob at zero health is removed rather than published. Identity and
    /// position finiteness are already enforced by the checked parts. The
    /// order is the Go validator's, so a record violating several rules
    /// reports the first one.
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

/// One hostile's body at one tick inside a visibility batch.
///
/// The record omits the enclosing tick because the batch owns it, and it
/// omits the dimension because a dimension change always goes through a
/// despawn/spawn pair. The velocity is the per-tick delta the mirror
/// interpolates with; the kind repeats so a state batch alone names the
/// behaviour category of every record it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostileStateRecord {
    id: HostileId,
    position: FiniteVec3,
    velocity: FiniteVec3,
    yaw: f32,
    health: u8,
    kind: HostileKind,
}

/// Parts of one hostile state record.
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
    /// Wraps one hostile state record, checking yaw then health.
    ///
    /// The rules are the spawn's minus the dimension one, which the spawn
    /// alone carries, and the order stays the Go validator's: a non-finite
    /// yaw reports `NonFiniteRotation` before an out-of-range health reports
    /// `InvalidSurvivalValue`. Identity and both vector finiteness rules are
    /// already enforced by the checked parts.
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

/// Parts of one hostile spawn batch.
#[derive(Clone, Debug, PartialEq)]
pub struct HostileSpawnParts {
    pub server_tick: u64,
    pub spawns: Box<[HostileSpawnRecord]>,
}

/// The spawn batch for the hostiles entering a subscriber's visibility.
#[derive(Clone, Debug, PartialEq)]
pub struct HostileSpawn {
    server_tick: u64,
    spawns: Box<[HostileSpawnRecord]>,
}

impl HostileSpawn {
    /// Wraps one batch, checking the work cap, emptiness and strict identity
    /// order in that order.
    ///
    /// Every record is already a validated `HostileSpawnRecord`, so this
    /// constructor owns only the batch relations. The 64-record packet
    /// maximum is a transport budget the protocol layer applies, not a
    /// domain rule: the domain bounds work with the shared
    /// `MAX_SEMANTIC_BATCH_RECORDS` cap first, then rejects an empty batch
    /// (`EmptyStateBatch`) and a non-strictly-increasing identity sequence
    /// (`InvalidStateOrder`). Submitted order is preserved with no copy or
    /// sort, and a zero tick is admitted because the tick is the publish
    /// instant rather than a liveness marker.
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

    /// The batch's records in the order the authority published them.
    pub fn spawns(&self) -> &[HostileSpawnRecord] {
        &self.spawns
    }
}

/// Parts of one hostile state batch.
#[derive(Clone, Debug, PartialEq)]
pub struct HostileStateParts {
    pub server_tick: u64,
    pub states: Box<[HostileStateRecord]>,
}

/// The per-tick body batch for the hostiles one subscriber can see.
#[derive(Clone, Debug, PartialEq)]
pub struct HostileState {
    server_tick: u64,
    states: Box<[HostileStateRecord]>,
}

impl HostileState {
    /// Wraps one batch, applying the same cap, emptiness and strict identity
    /// order sequence as the spawn batch.
    ///
    /// Every record is already a validated `HostileStateRecord`, and the
    /// 64-record packet maximum stays a transport budget in the protocol
    /// layer, so the relations this constructor owns are exactly the shared
    /// batch ones. Submitted order is preserved with no copy or sort, and a
    /// zero tick is admitted.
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

    /// The batch's records in the order the authority published them.
    pub fn states(&self) -> &[HostileStateRecord] {
        &self.states
    }
}

/// Parts of one hostile despawn batch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostileDespawnParts {
    pub server_tick: u64,
    pub ids: Box<[HostileId]>,
}

/// The despawn batch for the hostiles leaving a subscriber's visibility.
///
/// The batch carries identities alone because the Go packet publishes
/// identity removal only: a hostile despawn names no reason, no position and
/// no cause, so the mirror has nothing to forget but the body.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostileDespawn {
    server_tick: u64,
    ids: Box<[HostileId]>,
}

impl HostileDespawn {
    /// Wraps one batch, applying the same cap, emptiness and strict identity
    /// order sequence as the other hostile batches.
    ///
    /// Every identity is already a checked `HostileId`, so the relations this
    /// constructor owns are exactly the shared batch ones. The 64-record
    /// packet maximum stays a transport budget in the protocol layer, the
    /// submitted order is preserved with no copy or sort, and a zero tick is
    /// admitted.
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

    /// The batch's identities in the order the authority published them.
    pub fn ids(&self) -> &[HostileId] {
        &self.ids
    }
}
