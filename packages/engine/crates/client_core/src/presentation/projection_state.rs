use super::*;

/// One accepted observation staged by the session owner: its source key, the
/// optional source tick, the typed packet and the actor identities the
/// mirror already resolved for it. The pending storage of these values counts
/// toward the measured family and frame-owned byte and count accounting.
#[derive(Clone, Debug, PartialEq)]
pub struct AcceptedObservation {
    key: ObservationKey,
    source_tick: Option<u64>,
    packet: protocol::ServerPacket,
    resolved: Vec<ResolvedActor>,
    suppressed_actor_records: Vec<usize>,
}

/// One prevalidated actor identity resolution: the confirmed live identity a
/// dimensionless state or despawn packet was matched against.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResolvedActor {
    kind: frame::ActorKind,
    id: ActorId,
    dimension: domain::Dimension,
}

impl ResolvedActor {
    pub fn try_new(
        kind: frame::ActorKind,
        id: ActorId,
        dimension: domain::Dimension,
    ) -> Result<Self, ClientError> {
        if id.kind() != kind {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            kind,
            id,
            dimension,
        })
    }

    pub fn kind(&self) -> frame::ActorKind {
        self.kind
    }

    pub fn id(&self) -> &ActorId {
        &self.id
    }

    pub fn dimension(&self) -> domain::Dimension {
        self.dimension
    }
}

impl AcceptedObservation {
    pub fn try_new(
        key: ObservationKey,
        source_tick: Option<u64>,
        packet: protocol::ServerPacket,
        resolved: Vec<ResolvedActor>,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            key,
            source_tick,
            packet,
            resolved,
            suppressed_actor_records: Vec::new(),
        })
    }

    pub fn key(&self) -> &ObservationKey {
        &self.key
    }

    pub fn source_tick(&self) -> Option<u64> {
        self.source_tick
    }

    pub fn packet(&self) -> &protocol::ServerPacket {
        &self.packet
    }

    pub fn resolved(&self) -> &[ResolvedActor] {
        &self.resolved
    }

    /// Suppression preserves checked packet identity and original record ordinals.
    pub(crate) fn actor_record_is_current(&self, index: usize) -> bool {
        self.suppressed_actor_records.binary_search(&index).is_err()
    }

    /// Mirror staging supplies sorted packet ordinals; publication only reads this mask.
    pub(crate) fn suppress_actor_records(&mut self, indices: Vec<usize>) {
        self.suppressed_actor_records = indices.into_boxed_slice().into_vec();
    }

    pub(crate) fn actor_suppression_bytes(&self) -> Result<usize, ClientError> {
        self.suppressed_actor_records
            .capacity()
            .checked_mul(std::mem::size_of::<usize>())
            .ok_or(ClientError::Capacity)
    }
}

/// The private source-order envelope. Confirmed entries sort by actual
/// observation revision and ordinal, then packet record ordinal, then stable
/// key; local or derived entries sort after confirmed entries at their
/// sampled revision, then by local sequence, record ordinal and stable key.
/// Equal or absent source ticks never substitute for this order.
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub enum ProjectionOrder {
    Confirmed {
        observation: ObservationKey,
        record_ordinal: u32,
    },
    AfterConfirmed {
        epoch: SessionEpoch,
        revision: ConfirmedRevision,
        local_sequence: u64,
        record_ordinal: u32,
    },
}

/// The closed typed stable identity derived from the record itself: actor
/// kind plus dimension plus the actual actor id; terrain dimension plus the
/// terrain key; or the inventory/world topic tag plus its actual container
/// or event identity where present. Singleton topic ties keep the existing
/// union variant order, which derived `Ord` preserves.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum StableRecordKey {
    Actor {
        kind: frame::ActorKind,
        dimension: ActorDimension,
        id: ActorId,
    },
    Terrain {
        dimension: domain::Dimension,
        key: crate::preparation::TerrainKey,
    },
    Inventory {
        topic: InventoryTopic,
        identity: Option<domain::ContainerRef>,
    },
    World {
        topic: WorldTopic,
        identity: Option<ObservationKey>,
    },
}

/// The inventory UI topic tags in variant order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum InventoryTopic {
    Inventory,
    Crafting,
    Furnace,
    Chest,
    Closed,
    Rejected,
}

/// The world UI topic tags in variant order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum WorldTopic {
    Environment,
    Survival,
    Chat,
    Task,
    Prompt,
}

/// One record wrapped with the private order data the serial family
/// assemblies need. The envelope is stripped only when the unchanged record
/// vector is emitted; no external record field or tag changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OrderedRecord<R> {
    order: ProjectionOrder,
    stable_key: StableRecordKey,
    record: R,
}

impl<R> OrderedRecord<R> {
    pub fn try_new(
        order: ProjectionOrder,
        stable_key: StableRecordKey,
        record: R,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            order,
            stable_key,
            record,
        })
    }

    pub fn order(&self) -> &ProjectionOrder {
        &self.order
    }

    pub fn stable_key(&self) -> &StableRecordKey {
        &self.stable_key
    }

    pub fn record(&self) -> &R {
        &self.record
    }

    pub fn into_record(self) -> R {
        self.record
    }

    /// The source order used by the serial assemblies' deterministic merge.
    pub(crate) fn sort_key(&self) -> &ProjectionOrder {
        &self.order
    }
}

/// The checked audio dedup key families, per provenance class.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AudioDedupKey {
    Confirmed {
        epoch: SessionEpoch,
        observation: ObservationKey,
        authoritative_event_id: Option<u64>,
        cue: CueId,
    },
    Predicted {
        epoch: SessionEpoch,
        input_sequence: u64,
        cue: CueId,
    },
    Local {
        epoch: SessionEpoch,
        local_event_sequence: u64,
        cue: CueId,
    },
}

/// The proposed audio dedup delta of one publication: the keys to commit and
/// the pending predicted keys a rejected input or consumed correction
/// cancels. It is a checked proposal, never a direct mutation of the
/// committed audio state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioDedupDelta {
    insertions: Vec<AudioDedupKey>,
    cancellations: Vec<AudioDedupKey>,
    retirements: Vec<AudioDedupKey>,
}

impl AudioDedupDelta {
    pub fn try_new(
        insertions: Vec<AudioDedupKey>,
        cancellations: Vec<AudioDedupKey>,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            insertions,
            cancellations,
            retirements: Vec::new(),
        })
    }

    pub fn insertions(&self) -> &[AudioDedupKey] {
        &self.insertions
    }

    pub fn cancellations(&self) -> &[AudioDedupKey] {
        &self.cancellations
    }

    /// Only departed prediction sources may retire their provenance history.
    pub fn with_retirements(
        mut self,
        retirements: Vec<AudioDedupKey>,
    ) -> Result<Self, ClientError> {
        if retirements
            .iter()
            .any(|key| !matches!(key, AudioDedupKey::Predicted { .. }))
        {
            return Err(ClientError::InvalidInput);
        }
        self.retirements = retirements;
        Ok(self)
    }

    pub fn retirements(&self) -> &[AudioDedupKey] {
        &self.retirements
    }

    pub(crate) fn extend(&mut self, other: AudioDedupDelta) {
        self.insertions.extend(other.insertions);
        self.cancellations.extend(other.cancellations);
        self.retirements.extend(other.retirements);
    }
}

/// The audio projection proposal: the checked records plus the dedup delta
/// that a successful publication would commit. It is not a mutation.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioProjection {
    records: Vec<frame::AudioCueRecord>,
    proposed_dedup: AudioDedupDelta,
}

impl AudioProjection {
    pub fn try_new(
        records: Vec<frame::AudioCueRecord>,
        proposed_dedup: AudioDedupDelta,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            records,
            proposed_dedup,
        })
    }

    pub fn records(&self) -> &[frame::AudioCueRecord] {
        &self.records
    }

    pub fn proposed_dedup(&self) -> &AudioDedupDelta {
        &self.proposed_dedup
    }
}

/// The audio state owner's immutable projection input: committed epoch-scoped
/// dedup keys and pending predicted cancellations. No device handle exists
/// here; device absence does not alter record generation.
#[derive(Clone, Debug, Default)]
pub struct AudioProjectionState {
    committed: Vec<AudioDedupKey>,
    pending_cancellations: Vec<AudioDedupKey>,
}

impl AudioProjectionState {
    pub(super) fn from_history(
        committed: Vec<AudioDedupKey>,
        pending_cancellations: Vec<AudioDedupKey>,
        limits: &ClientLimits,
    ) -> Result<Self, ClientError> {
        // Normalize retained allocations so their capacity charge matches the owned replacement.
        let committed = committed.into_boxed_slice().into_vec();
        let pending_cancellations = pending_cancellations.into_boxed_slice().into_vec();
        let count = committed
            .len()
            .checked_add(pending_cancellations.len())
            .ok_or(ClientError::Capacity)?;
        let bytes = committed
            .capacity()
            .checked_add(pending_cancellations.capacity())
            .and_then(|count| count.checked_mul(std::mem::size_of::<AudioDedupKey>()))
            .ok_or(ClientError::Capacity)?;
        if count > limits.family_records() || bytes > limits.frame_bytes() {
            return Err(ClientError::Capacity);
        }
        Ok(Self {
            committed,
            pending_cancellations,
        })
    }

    pub fn try_new() -> Result<Self, ClientError> {
        Ok(Self::default())
    }

    pub fn committed(&self) -> &[AudioDedupKey] {
        &self.committed
    }

    pub fn pending_cancellations(&self) -> &[AudioDedupKey] {
        &self.pending_cancellations
    }

    /// Checked constructor surface the owner uses to publish a committed
    /// dedup state; publication itself stays with the serial assembler.
    pub fn with_committed(mut self, committed: Vec<AudioDedupKey>) -> Self {
        self.committed = committed;
        self
    }
}

/// The lifecycle state owner's projection input: bounded pending transition
/// records and the checked core-owned generation and resource order. No
/// feature or native handle identity is fabricated here.
#[derive(Clone, Debug, Default)]
pub struct LifecycleProjectionState {
    pending: Vec<frame::LifecycleRecord>,
    generation: u64,
}

impl LifecycleProjectionState {
    pub fn try_new(generation: u64) -> Result<Self, ClientError> {
        Ok(Self {
            pending: Vec::new(),
            generation,
        })
    }

    pub fn pending(&self) -> &[frame::LifecycleRecord] {
        &self.pending
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn retire_prefix(&mut self, published: usize) {
        self.pending.drain(..published);
    }

    pub fn with_pending(mut self, pending: Vec<frame::LifecycleRecord>) -> Self {
        self.pending = pending;
        self
    }
}

/// The diagnostics state owner's projection input: the checked producer
/// identity and an immutable counter snapshot from the input, I/O,
/// preparation, publication and lifetime owners.
#[derive(Clone, Debug)]
pub struct DiagnosticProjectionState {
    producer: ProducerIdentity,
    queues: QueueCounters,
    rejected: ErrorClassCounters,
}

impl DiagnosticProjectionState {
    pub fn try_new(
        producer: ProducerIdentity,
        queues: QueueCounters,
        rejected: ErrorClassCounters,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            producer,
            queues,
            rejected,
        })
    }

    pub fn producer(&self) -> &ProducerIdentity {
        &self.producer
    }

    pub fn queues(&self) -> &QueueCounters {
        &self.queues
    }

    pub fn rejected(&self) -> &ErrorClassCounters {
        &self.rejected
    }
}
