//! Shared transport admission for Memory and TCP adapters.
//!
//! Connection lifecycle is `Login -> Loading -> Handoff -> Play -> Closed`;
//! Play activates only when [`ConnectionCore::ack_sent`] covers `LoginSuccess`.

use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use protocol::{
    AdmittedLogin, ClientPacket, LOGIN_ALREADY_ONLINE, LOGIN_INTERNAL_ERROR,
    LOGIN_INVALID_IDENTITY, LOGIN_PLAYER_DATA_CORRUPT, LOGIN_PROTOCOL_VIOLATION, LOGIN_SERVER_FULL,
    LOGIN_STORE_UNAVAILABLE, LoginReject, MAX_FRAME_BYTES, PlayIntent, ProtocolCodec,
    ProtocolError, ServerPacket, State, admit_login, decode_client, read_frame_ref, write_frame,
};

use crate::contracts::{
    Clock, CloseReason, ConnectionId, ConnectionProgress, Deadline, LoginPoll, LoginTicket,
    Operation, PublicationPort, Resource, ServerEndpoint, ServerError, SessionKey,
    SubmissionReceipt, TransportKind,
};

/// Maximum simultaneous prelogin reservations; further reservations fail with `Capacity`.
pub const MAX_PENDING_LOGINS: usize = 16;
/// Login deadline including `LoginStart`, player load, and the success
/// handoff.
pub const LOGIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// Canonical uvarint length of [`MAX_FRAME_BYTES`]: a 2 MiB body needs four bytes.
pub const MAX_FRAME_PREFIX_BYTES: usize = 4;
/// Total admitted receive storage per connection: one retained maximal frame
/// plus one bounded incoming chunk of the same size.
pub const RECEIVE_BUFFER_CAP: usize = 2 * (MAX_FRAME_BYTES as usize + MAX_FRAME_PREFIX_BYTES);
const POLL_FRAME_BUDGET: usize = 64;
const POLL_BYTE_BUDGET: usize = 1 << 20;
const TERMINAL_CONNECTION_CAP: usize = 64;

/// Checked prelogin reservation limits for one connection core.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandshakeLimits {
    pending: usize,
    login_timeout: std::time::Duration,
}

impl HandshakeLimits {
    pub fn try_new(
        pending: usize,
        login_timeout: std::time::Duration,
    ) -> Result<Self, ServerError> {
        if pending == 0 || pending > MAX_PENDING_LOGINS {
            return Err(ServerError::Capacity {
                resource: Resource::PendingLogins,
                limit: MAX_PENDING_LOGINS,
                observed: pending,
            });
        }
        if login_timeout.is_zero() || login_timeout > LOGIN_TIMEOUT {
            return Err(ServerError::InvalidInput {
                field: "login_timeout",
            });
        }
        Ok(Self {
            pending,
            login_timeout,
        })
    }

    pub fn source() -> Self {
        Self {
            pending: MAX_PENDING_LOGINS,
            login_timeout: LOGIN_TIMEOUT,
        }
    }

    pub fn pending(self) -> usize {
        self.pending
    }

    pub fn login_timeout(self) -> std::time::Duration {
        self.login_timeout
    }
}

/// Session operations a transport can borrow without owning ticks or shutdown.
pub trait TransportSessionPort {
    fn submit(
        &mut self,
        session: SessionKey,
        intent: PlayIntent,
    ) -> Result<SubmissionReceipt, ServerError>;
    fn close_session(
        &mut self,
        session: SessionKey,
        reason: CloseReason,
    ) -> Result<(), ServerError>;
}

impl<T: ServerEndpoint + ?Sized> TransportSessionPort for T {
    fn submit(
        &mut self,
        session: SessionKey,
        intent: PlayIntent,
    ) -> Result<SubmissionReceipt, ServerError> {
        ServerEndpoint::submit(self, session, intent)
    }

    fn close_session(
        &mut self,
        session: SessionKey,
        reason: CloseReason,
    ) -> Result<(), ServerError> {
        ServerEndpoint::close_session(self, session, reason)
    }
}

/// The authority seam one connection core drives. It bundles the narrow
/// session and publication ports with the login lifecycle both adapters
/// share: `begin_login` rechecks capacity and identity through the same S1
/// admission, prepares the session, and starts a bounded player load;
/// `poll_login` reports the load outcome; `commit_login` activates exactly
/// once on the acknowledged success handoff; `cancel_login` retires a
/// prepared session whose handoff was never acknowledged. `world_generation`
/// is immutable until close and feeds the `LoginSuccess` payload.
pub trait TransportAuthority: TransportSessionPort + PublicationPort {
    fn begin_login(
        &mut self,
        login: AdmittedLogin,
        kind: TransportKind,
        deadline: Deadline,
    ) -> Result<LoginTicket, ServerError>;
    fn poll_login(&mut self, ticket: LoginTicket) -> LoginPoll;
    fn commit_login(&mut self, ticket: LoginTicket) -> Result<SessionKey, ServerError>;
    fn cancel_login(&mut self, ticket: LoginTicket);
    fn world_generation(&self) -> domain::WorldGenSettings;
}

type Close = (CloseReason, Option<ServerError>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Login {
        deadline: Deadline,
    },
    Loading {
        ticket: LoginTicket,
        deadline: Deadline,
    },
    Handoff {
        ticket: LoginTicket,
        deadline: Deadline,
    },
    Play {
        session: SessionKey,
    },
    Closed,
}

struct OutboundFrame {
    frame: Vec<u8>,
}

struct Connection {
    kind: TransportKind,
    phase: Phase,
    codec: Option<ProtocolCodec>,
    inbound: Vec<u8>,
    outbound: VecDeque<OutboundFrame>,
    queued_total: usize,
    taken_total: usize,
    acked_total: usize,
    success_index: Option<usize>,
    reservation: bool,
    closed: Option<ConnectionProgress>,
}

impl Connection {
    fn new(kind: TransportKind, deadline: Deadline, codec: ProtocolCodec) -> Self {
        Self {
            kind,
            phase: Phase::Login { deadline },
            codec: Some(codec),
            inbound: Vec::new(),
            outbound: VecDeque::new(),
            queued_total: 0,
            taken_total: 0,
            acked_total: 0,
            success_index: None,
            reservation: true,
            closed: None,
        }
    }

    fn deadline(&self) -> Option<Deadline> {
        match self.phase {
            Phase::Login { deadline }
            | Phase::Loading { deadline, .. }
            | Phase::Handoff { deadline, .. } => Some(deadline),
            Phase::Play { .. } | Phase::Closed => None,
        }
    }

    fn queue_packet(&mut self, packet: &ServerPacket) -> Result<usize, ServerError> {
        let codec = self.codec.as_mut().ok_or(ServerError::Internal {
            invariant: "connection codec",
        })?;
        let frame = encode_frame(codec, packet)?;
        self.outbound.push_back(OutboundFrame { frame });
        self.queued_total += 1;
        Ok(self.queued_total - 1)
    }
}

/// The shared connection core. One instance serves one transport endpoint
/// (Memory or TCP); it owns the prelogin reservation pool and every
/// connection's state machine. All time flows in through the injected clock.
pub struct ConnectionCore {
    limits: HandshakeLimits,
    connections: BTreeMap<u64, Connection>,
    closed_order: VecDeque<u64>,
    next_id: u64,
    pending: usize,
}

impl ConnectionCore {}

fn encode_frame(codec: &mut ProtocolCodec, packet: &ServerPacket) -> Result<Vec<u8>, ServerError> {
    let mut buffer = vec![0u8; 64];
    let payload = loop {
        match codec.encode_server_into(packet, &mut buffer) {
            Ok(written) => break buffer[..written].to_vec(),
            Err(ProtocolError::OutputTooSmall { needed, .. }) if needed > buffer.len() => {
                buffer.resize(needed, 0);
            }
            Err(_) => return Err(ServerError::InvalidInput { field: "packet" }),
        }
    };
    write_frame(packet.key().id, &payload)
        .map_err(|_| ServerError::InvalidInput { field: "packet" })
}

fn frame_refused() -> Close {
    (
        CloseReason::InvalidPlay,
        Some(ServerError::InvalidInput { field: "frame" }),
    )
}

fn packet_refused() -> Close {
    (
        CloseReason::PeerGone,
        Some(ServerError::InvalidInput { field: "packet" }),
    )
}

fn submit_close_reason(error: &ServerError) -> CloseReason {
    match error {
        ServerError::StaleSession { .. } => CloseReason::PeerGone,
        ServerError::InvalidState { .. } => CloseReason::Shutdown,
        _ => CloseReason::InvalidPlay,
    }
}

fn begin_reject_code(error: &ServerError) -> u8 {
    match error {
        ServerError::Capacity {
            resource: Resource::Players,
            ..
        } => LOGIN_SERVER_FULL,
        ServerError::InvalidInput { field: "player_id" } => LOGIN_ALREADY_ONLINE,
        _ => LOGIN_INTERNAL_ERROR,
    }
}

fn reject_error(code: u8) -> ServerError {
    ServerError::InvalidInput {
        field: match code {
            LOGIN_SERVER_FULL => "login_full",
            LOGIN_INVALID_IDENTITY => "login_identity",
            LOGIN_PLAYER_DATA_CORRUPT => "login_corrupt",
            LOGIN_STORE_UNAVAILABLE => "login_store",
            LOGIN_PROTOCOL_VIOLATION => "login_view",
            LOGIN_ALREADY_ONLINE => "login_duplicate",
            _ => "login_internal",
        },
    }
}

fn reject_message(code: u8) -> &'static str {
    match code {
        LOGIN_SERVER_FULL => "服务器已满",
        LOGIN_INVALID_IDENTITY => "玩家 ID 或昵称非法",
        LOGIN_PLAYER_DATA_CORRUPT => "玩家数据已损坏",
        LOGIN_STORE_UNAVAILABLE => "玩家数据暂不可用",
        LOGIN_PROTOCOL_VIOLATION => "视距非法",
        LOGIN_INTERNAL_ERROR => "服务端无法建立会话",
        LOGIN_ALREADY_ONLINE => "玩家已在线",
        _ => "服务端无法建立会话",
    }
}

fn unknown_connection() -> ConnectionProgress {
    ConnectionProgress::Closed {
        reason: CloseReason::InvalidPlay,
        class: Some(ServerError::Internal {
            invariant: "connection",
        }),
    }
}

mod drive;
mod ingest;
mod lifecycle;

#[cfg(test)]
mod login_capacity_tests;
