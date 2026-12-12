use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransportKind {
    Memory,
    Tcp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerPhase {
    Running,
    Closing,
    Closed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionPhase {
    Prepared,
    Active,
    Retired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resource {
    Players,
    Actors,
    Commands,
    Arrivals,
    ChunkResults,
    ChunkWants,
    ResidentChunks,
    ChunkRequests,
    ChunkEncodes,
    ChunkRetirements,
    Outbox,
    PendingLogins,
    SaveChunks,
    SaveBytes,
    AgentRuns,
    Snapshots,
    RuleEffects,
    /// Support-layer cells captured for one tick's trample settlement. The
    /// limit and observed values count cells, not players. Server-internal:
    /// no protocol code or cross-language mapping carries this variant.
    TrampleCells,
    /// Concurrent trusted-observer attachments. Bound is `MAX_TRUSTED_OBSERVERS`
    /// (Go's singular slot). Server-internal; not a wire code.
    TrustedObservers,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Load,
    Encode,
    Retire,
    WritePayload,
    SyncPayload,
    WriteBank,
    SyncBank,
    Replace,
    DirectorySync,
    Flush,
    Sync,
    ReleaseAgent,
    Close,
    Shutdown,
    AgentRpc,
    Transport,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentErrorCode {
    InvalidRequest,
    Unauthorized,
    UnsupportedVersion,
    NamespaceConflict,
    Overloaded,
    DeadlineExceeded,
    AgentUnavailable,
    InvalidModelOutput,
    MemoryConflict,
    NotFound,
    InternalError,
}

impl AgentErrorCode {
    pub fn status(self) -> u16 {
        match self {
            Self::InvalidRequest => 400,
            Self::Unauthorized => 401,
            Self::UnsupportedVersion => 426,
            Self::NamespaceConflict | Self::MemoryConflict => 409,
            Self::Overloaded => 429,
            Self::DeadlineExceeded => 504,
            Self::AgentUnavailable => 503,
            Self::InvalidModelOutput => 422,
            Self::NotFound => 404,
            Self::InternalError => 500,
        }
    }
}

/// Stable codec failure classes; descriptive codec text is not a wire version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageFailure {
    Corrupt,
    FutureVersion,
    OutputTooSmall,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerError {
    InvalidInput {
        field: &'static str,
    },
    IncompatibleVersion {
        family: &'static str,
        found: u32,
    },
    InvalidState {
        phase: ServerPhase,
    },
    StaleSession {
        session: SessionKey,
    },
    Capacity {
        resource: Resource,
        limit: usize,
        observed: usize,
    },
    Timeout {
        operation: Operation,
    },
    Cancelled,
    Disconnected,
    Io {
        operation: Operation,
        kind: std::io::ErrorKind,
    },
    Storage {
        family: &'static str,
        kind: StorageFailure,
    },
    Agent {
        code: AgentErrorCode,
        status: u16,
    },
    Internal {
        invariant: &'static str,
    },
}

impl ServerError {
    pub fn agent(code: AgentErrorCode, status: u16) -> Result<Self, Self> {
        if code.status() != status {
            return Err(Self::InvalidInput {
                field: "agent_status",
            });
        }
        Ok(Self::Agent { code, status })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleReject {
    Wire(RejectReason),
    StaleObservation,
    DuplicateProvenance,
    CancelledGeneration,
    ResourceFull(Resource),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloseReason {
    PeerGone,
    InvalidPlay,
    HeartbeatMismatch,
    HeartbeatTimeout,
    SlowReceiver,
    Capacity,
    Shutdown,
}
