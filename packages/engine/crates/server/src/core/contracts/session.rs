use super::*;

/// Monotonic deadline. Wall time cannot build or extend one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadline(Instant);

impl Deadline {
    pub fn at(instant: Instant) -> Self {
        Self(instant)
    }

    pub fn after(now: Instant, timeout: Duration) -> Result<Self, ServerError> {
        now.checked_add(timeout)
            .map(Self)
            .ok_or(ServerError::InvalidInput { field: "deadline" })
    }

    pub fn expired(self, now: Instant) -> bool {
        now >= self.0
    }

    pub fn instant(self) -> Instant {
        self.0
    }
}

pub trait Clock {
    fn monotonic(&self) -> Instant;
    fn unix_ms(&self) -> i64;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmissionReceipt {
    QueuedForTick { tick: u64, arrival_index: u64 },
    ControlAccepted,
}

/// Admission receipt for one sessionless companion action.
///
/// The seam plans name this receipt and do not list a second field set, so it
/// carries the same earliest-tick and arrival identity as a queued command.
/// It is not a protocol record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompanionReceipt {
    tick: u64,
    arrival_index: u64,
}

impl CompanionReceipt {
    pub(crate) fn new(tick: u64, arrival_index: u64) -> Self {
        Self {
            tick,
            arrival_index,
        }
    }

    pub fn tick(self) -> u64 {
        self.tick
    }

    pub fn arrival_index(self) -> u64 {
        self.arrival_index
    }
}

pub trait ServerEndpoint {
    fn admit(
        &mut self,
        login: AdmittedLogin,
        transport: TransportKind,
    ) -> Result<SessionKey, ServerError>;
    fn submit(
        &mut self,
        session: SessionKey,
        intent: PlayIntent,
    ) -> Result<SubmissionReceipt, ServerError>;
    fn submit_companion(
        &mut self,
        candidate: CompanionActionEnvelope,
    ) -> Result<CompanionReceipt, ServerError>;
    fn advance_tick(&mut self, work: TickBudget) -> Result<TickPublication, ServerError>;
    fn close_session(
        &mut self,
        session: SessionKey,
        reason: CloseReason,
    ) -> Result<(), ServerError>;
    fn shutdown(&mut self, deadline: Deadline) -> Result<ShutdownReport, ShutdownFailure>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionFacts {
    pub player_id: PlayerId,
    pub phase: SessionPhase,
    pub last_applied_sequence: u64,
    pub next_arrival: u64,
}

/// Server-local chunk key. The storage region key is a different codec type.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChunkKey {
    pub dimension: Dimension,
    pub pos: ChunkPos,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChunkResult {
    pub request: ChunkRequestId,
    pub key: ChunkKey,
    pub generation: u64,
    pub result: Result<Chunk, ServerError>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlReply {
    pub session: SessionKey,
    pub packet: ServerPacket,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TickCounters {
    pub executed_tick: u64,
    pub commands: usize,
    pub fluid_by_dimension: Vec<(Dimension, usize)>,
    pub rescan_by_dimension: Vec<(Dimension, usize)>,
    pub farmland_checks: usize,
    pub farmland_reads: usize,
    pub carried: usize,
    pub stale: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TickPublication {
    pub tick: u64,
    pub events: Vec<RoutedEvent>,
    pub control: Vec<ControlReply>,
    pub counters: TickCounters,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SaveKey {
    Chunk(ChunkKey),
    Player(PlayerId),
    Companions,
    Hostiles,
    Passives,
    Metadata,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrozenAuthority {
    pub final_tick: u64,
    pub save_keys: Vec<SaveKey>,
}
