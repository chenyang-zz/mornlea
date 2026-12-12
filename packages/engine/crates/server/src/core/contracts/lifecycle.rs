use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShutdownPhase {
    StopAdmission,
    FlushPlayers,
    FinalTick,
    Freeze,
    WaitWorkers,
    FinalizeMemory,
    FlushCompanions,
    FlushHostiles,
    FlushPassives,
    FlushWorld,
    FlushMetadata,
    StoreSync,
    ReleaseAgent,
    AgentClose,
    McpClose,
    StoreClose,
    CloseWorkers,
    Closed,
}

impl ShutdownPhase {
    pub fn successors() -> &'static [Self] {
        &[
            Self::StopAdmission,
            Self::FlushPlayers,
            Self::FinalTick,
            Self::Freeze,
            Self::WaitWorkers,
            Self::FinalizeMemory,
            Self::FlushCompanions,
            Self::FlushHostiles,
            Self::FlushPassives,
            Self::FlushWorld,
            Self::FlushMetadata,
            Self::StoreSync,
            Self::ReleaseAgent,
            Self::AgentClose,
            Self::McpClose,
            Self::StoreClose,
            Self::CloseWorkers,
            Self::Closed,
        ]
    }

    pub fn next(self) -> Self {
        let phases = Self::successors();
        phases
            .iter()
            .position(|phase| *phase == self)
            .and_then(|index| phases.get(index + 1).copied())
            .unwrap_or(Self::Closed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShutdownReport {
    pub final_tick: Option<u64>,
    pub completed: Vec<ShutdownPhase>,
    pub next: ShutdownPhase,
    pub durable: usize,
    pub failed: usize,
    pub outstanding: usize,
    pub retryable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShutdownFailure {
    pub error: ServerError,
    pub report: ShutdownReport,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MemoryFinalizationReport {
    pub completed: usize,
    pub outstanding: usize,
}

pub trait FinalReducer {
    fn reduce_final(
        &mut self,
        authority: &mut crate::core::state::AuthorityState,
    ) -> Result<u64, ServerError>;
}

pub trait WorkerLifecycle {
    fn stop_new(&mut self) -> Result<(), ServerError>;
    fn cancel(&mut self) -> Result<(), ServerError>;
    fn wait(&mut self, deadline: Deadline) -> Result<(), ServerError>;
    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError>;
}

pub trait ActorPersistence {
    fn flush(&mut self, family: SaveKey, deadline: Deadline) -> Result<FlushReport, ServerError>;
    /// Flushes one save key against the authority that owns its snapshots;
    /// the shutdown machine calls only this entry point. The default forwards
    /// to the authority-free `flush` and exists for doubles that keep no
    /// store. A production store must override it: without the authority it
    /// cannot select the family's snapshot, so the fallback would write
    /// nothing.
    fn flush_authority(
        &mut self,
        authority: &mut crate::core::state::AuthorityState,
        family: SaveKey,
        deadline: Deadline,
    ) -> Result<FlushReport, ServerError> {
        let _ = authority;
        self.flush(family, deadline)
    }
}

pub trait McpLifecycle {
    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError>;
}

pub trait MemoryFinalizer {
    /// Transfers the exact lease retained by the Agent for finalization and release.
    fn bind_frozen_lease(&mut self, _lease: &FrozenLease) -> Result<(), ServerError> {
        Ok(())
    }

    /// Pure retained ownership snapshot, available even after an attempt fails.
    /// A semantic operation and its current RPC count once; cleanup joins remain owned.
    fn pending(&self) -> MemoryFinalizationReport;
    fn begin_attempt(&mut self, deadline: Deadline) -> Result<(), ServerError>;
    fn drain(&mut self, deadline: Deadline) -> Result<MemoryFinalizationReport, ServerError>;
    /// Configured finalizers settle against the same authority before its aggregate flush.
    /// Pure provider controls and lifecycle doubles retain their authority-free drain.
    fn drain_authority(
        &mut self,
        authority: &mut crate::core::state::AuthorityState,
        deadline: Deadline,
    ) -> Result<MemoryFinalizationReport, ServerError> {
        if authority.companion_persistence_enabled() {
            return Err(ServerError::InvalidInput {
                field: "memory_authority",
            });
        }
        self.drain(deadline)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionProgress {
    AwaitMore,
    Advanced {
        frames: usize,
    },
    Closed {
        reason: CloseReason,
        class: Option<ServerError>,
    },
}

// The login success packet is carried whole so the poll hands the caller one
// owned record; login lanes are bounded by the pending-login ceiling.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum LoginPoll {
    Pending,
    Ready {
        session: SessionKey,
        success: ServerPacket,
    },
    Failed {
        error: ServerError,
        reject: u8,
    },
}

// A missing player initializes a canonical new player; the loaded record is
// transferred whole to the session installer without a second copy.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum LoadPoll {
    Pending,
    Loaded(Option<PlayerSave>),
    Failed(ServerError),
}

pub trait PlayerLoadPort {
    fn start(&mut self, player: PlayerId, deadline: Deadline) -> Result<LoginTicket, ServerError>;
    fn poll(&mut self, ticket: LoginTicket) -> LoadPoll;
    fn cancel(&mut self, ticket: LoginTicket) -> Result<(), ServerError>;
}

/// A chunk load transfers its checked compact base and source durability facts.
/// Only a typed missing file is absence; failed decoding never means generation.
// The eight-entry chunk lane transfers prepared records whole; their large
// compact storage stays shared rather than adding a second payload allocation.
#[allow(clippy::large_enum_variant)]
pub enum ChunkLoadPoll {
    Pending,
    Loaded(Option<crate::core::world::PreparedChunk>),
    Failed(ServerError),
}

/// Nonblocking load ownership; the same disk owner also executes player loads.
/// Cancellation of started work retains its resources until its reply is drained.
pub trait ChunkLoadPort {
    fn start_chunk(
        &mut self,
        key: ChunkKey,
        generation: u64,
        deadline: Deadline,
    ) -> Result<ChunkRequestId, ServerError>;
    fn poll_chunk(&mut self, request: ChunkRequestId) -> ChunkLoadPoll;
    fn cancel_chunk(&mut self, request: ChunkRequestId) -> Result<(), ServerError>;
}

/// Generation transfers one prepared base whole from an independent CPU owner.
// The eight-entry generation lane follows the compact load lane's whole-record
// convention without another payload allocation on the tick.
#[allow(clippy::large_enum_variant)]
pub enum GenerationPoll {
    Pending,
    Ready(crate::core::world::PreparedChunk),
    Failed(ServerError),
}

/// Nonblocking generation ownership; cancellation suppresses publication while
/// retaining started CPU work until its real completion has been collected.
pub trait GenerationPort {
    fn start_generation(
        &mut self,
        key: ChunkKey,
        generation: u64,
    ) -> Result<ChunkRequestId, ServerError>;
    fn poll_generation(&mut self, request: ChunkRequestId) -> GenerationPoll;
    fn cancel_generation(&mut self, request: ChunkRequestId) -> Result<(), ServerError>;
}

pub trait SessionPort {
    fn allocate(
        &mut self,
        login: AdmittedLogin,
        kind: TransportKind,
    ) -> Result<SessionKey, ServerError>;
    fn prepare(
        &mut self,
        login: AdmittedLogin,
        kind: TransportKind,
    ) -> Result<SessionKey, ServerError>;
    fn install(
        &mut self,
        session: SessionKey,
        loaded: Option<PlayerSave>,
    ) -> Result<(), ServerError>;
    fn activate(&mut self, session: SessionKey) -> Result<(), ServerError>;
    fn session(&self, key: SessionKey) -> Option<SessionFacts>;
    fn retire(&mut self, key: SessionKey, reason: CloseReason) -> Result<(), ServerError>;
    fn accept(
        &mut self,
        session: SessionKey,
        intent: PlayIntent,
    ) -> Result<SubmissionReceipt, ServerError>;
    fn apply_sequence(&mut self, session: SessionKey, sequence: u64) -> bool;
}

pub trait MailboxPort {
    fn freeze_eligible(&mut self, tick: u64) -> Vec<CommandEnvelope>;
    fn carry(&mut self, batch: Vec<CommandEnvelope>) -> Result<(), ServerError>;
    // Refusal returns the original owned chunk result so the producer keeps
    // ownership; the mailbox never stores or copies a rejected record.
    #[allow(clippy::result_large_err)]
    fn admit_chunk(&mut self, result: ChunkResult) -> Result<(), ChunkResult>;
    fn drain_chunks(&mut self, max: usize) -> Vec<ChunkResult>;
    fn cancel_chunk(&mut self, request: ChunkRequestId);
    fn drain_companions(&mut self, max: usize) -> Vec<CompanionActionEnvelope>;
    fn enqueue_interaction(&mut self, value: AuthorityInteraction) -> Result<(), ServerError>;
}

pub trait PublicationPort {
    fn publish(&mut self, publication: TickPublication) -> Result<(), ServerError>;
    /// Transfers complete canonical wire frames, including packet identity.
    /// The byte budget counts the whole frame; adapters never reconstruct IDs.
    fn take_outbox(
        &mut self,
        session: SessionKey,
        max_frames: usize,
        max_bytes: usize,
    ) -> Result<Vec<Vec<u8>>, ServerError>;
    fn close_outbox(&mut self, session: SessionKey, reason: CloseReason);
}

pub trait LifecyclePort {
    fn begin_close(&mut self) -> bool;
    fn run_final(&mut self, reducer: &mut dyn FinalReducer) -> Result<u64, ServerError>;
    fn freeze(&mut self) -> FrozenAuthority;
    fn shutdown_progress(&self) -> ShutdownReport;
    fn record_progress(&mut self, report: ShutdownReport);
    fn mark_closed(&mut self);
}
