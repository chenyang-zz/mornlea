//! Shared transport admission for the Memory and TCP adapters.
//!
//! This module owns the one connection path both adapters call: frame
//! decoding, hello validation, the shared prelogin reservation bounded by
//! [`HandshakeLimits`], login admission through [`TransportAuthority`],
//! semantic conversion into `PlayIntent`, S1 submit, and the outbound
//! control-packet encoder. The adapters duplicate none of it; they move bytes
//! in and out of this core.
//!
//! The connection state machine is `Hello -> Login -> Loading -> Handoff ->
//! Play -> Closed`. The transition into Play happens only when the adapter
//! acknowledges the actual send of the queued `LoginSuccess` frame through
//! [`ConnectionCore::ack_sent`]; a queued success alone is never play. A
//! cancellation that arrives before that acknowledgment retires the prepared
//! session through `cancel_login`, while a committed handoff wins a later
//! cancellation by closing through the ordinary session lane.
//!
//! Ownership note: the seam plan declares `TransportAuthority` and the
//! prelogin `HandshakeLimits` as shared transport declarations, and the
//! contract node landed neither in `core/contracts.rs` (its ledger records
//! that `HandshakeLimits` was deliberately not invented there). This module,
//! as the single owner of the shared transport path, declares both here with
//! the plan's exact signatures so the later adapters consume one seam.
//!
//! The mirrored values come from the Go sources: the prelogin ceiling from
//! `hostPreLoginCapacity` in `packages/server/server/host.go`, the two
//! deadlines from `HandshakeTimeout`/`LoginTimeout` in
//! `packages/shared/network/login.go`, the reject codes and messages from
//! the Go login driver, and the receive cap from the seam plan's
//! two-maximal-frame budget.

use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use domain::Identities;
use protocol::{
    AdmittedLogin, ClientPacket, HandshakeReject, LOGIN_ALREADY_ONLINE, LOGIN_INTERNAL_ERROR,
    LOGIN_INVALID_IDENTITY, LOGIN_PLAYER_DATA_CORRUPT, LOGIN_PROTOCOL_VIOLATION, LOGIN_SERVER_FULL,
    LOGIN_STORE_UNAVAILABLE, LoginReject, MAX_FRAME_BYTES, PlayIntent, ProtocolCodec,
    ProtocolError, ServerHello, ServerPacket, State, admit_login, decode_client, read_frame_ref,
    validate_hello, write_frame,
};

use crate::contracts::{
    Clock, CloseReason, ConnectionId, ConnectionProgress, Deadline, LoginPoll, LoginTicket,
    Operation, PublicationPort, Resource, ServerEndpoint, ServerError, SessionKey,
    SubmissionReceipt, TransportKind,
};

/// Ceiling of simultaneous prelogin reservations, mirroring the Go host's
/// `hostPreLoginCapacity` pin. The sixteenth reservation succeeds and the
/// seventeenth is refused with `Capacity`.
pub const MAX_PENDING_LOGINS: usize = 16;
/// Hello negotiation deadline, mirroring the Go `HandshakeTimeout`.
pub const HELLO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// Login deadline including the player load and the success handoff,
/// mirroring the Go `LoginTimeout`.
pub const LOGIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// Total admitted receive storage per connection: one retained maximal frame
/// plus one bounded incoming chunk of the same size. A frame carries at most
/// a 2 MiB body and a 5-byte worst-case length prefix, so the budget is
/// `2 * (2 MiB + 5)` bytes.
pub const RECEIVE_BUFFER_CAP: usize = 2 * (MAX_FRAME_BYTES as usize + 5);
/// Frame ceiling one bounded poll processes before retaining the suffix.
const POLL_FRAME_BUDGET: usize = 64;
/// Byte ceiling one bounded poll processes over frame envelopes before
/// retaining the suffix. A single larger valid frame is processed alone.
const POLL_BYTE_BUDGET: usize = 1 << 20;
/// Terminal diagnostics and queued rejections survive only the newest closes.
const TERMINAL_CONNECTION_CAP: usize = 64;

/// Checked prelogin reservation limits for one connection core.
///
/// The constructor ceilings are the frozen source values; a larger value is
/// refused before the core stores anything, exactly like the checked limit
/// records in the contract module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandshakeLimits {
    pending: usize,
    hello_timeout: std::time::Duration,
    login_timeout: std::time::Duration,
}

impl HandshakeLimits {
    pub fn try_new(
        pending: usize,
        hello_timeout: std::time::Duration,
        login_timeout: std::time::Duration,
    ) -> Result<Self, ServerError> {
        if pending == 0 || pending > MAX_PENDING_LOGINS {
            return Err(ServerError::Capacity {
                resource: Resource::PendingLogins,
                limit: MAX_PENDING_LOGINS,
                observed: pending,
            });
        }
        if hello_timeout.is_zero() || hello_timeout > HELLO_TIMEOUT {
            return Err(ServerError::InvalidInput {
                field: "hello_timeout",
            });
        }
        if login_timeout.is_zero() || login_timeout > LOGIN_TIMEOUT {
            return Err(ServerError::InvalidInput {
                field: "login_timeout",
            });
        }
        Ok(Self {
            pending,
            hello_timeout,
            login_timeout,
        })
    }

    /// The frozen source configuration: 16 pending reservations, a 5 s hello
    /// deadline, and a 10 s login deadline.
    pub fn source() -> Self {
        Self {
            pending: MAX_PENDING_LOGINS,
            hello_timeout: HELLO_TIMEOUT,
            login_timeout: LOGIN_TIMEOUT,
        }
    }

    pub fn pending(self) -> usize {
        self.pending
    }

    pub fn hello_timeout(self) -> std::time::Duration {
        self.hello_timeout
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

/// Existing complete endpoints keep their session behavior through this adapter.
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
/// prepared session whose handoff was never acknowledged. `world_seed` is
/// immutable until close and feeds the existing `LoginSuccess` payload.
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
    fn world_seed(&self) -> i64;
}

/// Close diagnostics paired by the state machine: the observable reason and
/// the retained internal class.
type Close = (CloseReason, Option<ServerError>);

/// Connection phase. The login deadline covers `Loading` and `Handoff`:
/// player loading and the success handoff both run inside the same 10 s
/// budget, and its expiry cancels whichever stage is in flight.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    /// Awaiting the peer's `ClientHello` under the hello deadline.
    Hello { deadline: Deadline },
    /// Hello negotiated; awaiting `LoginStart` under the login deadline.
    Login { deadline: Deadline },
    /// Login admitted; the player load is in flight.
    Loading {
        ticket: LoginTicket,
        deadline: Deadline,
    },
    /// Load ready and `LoginSuccess` queued; awaiting the send acknowledgment.
    Handoff {
        ticket: LoginTicket,
        deadline: Deadline,
    },
    /// Acknowledged handoff committed; play traffic is admissible.
    Play { session: SessionKey },
    /// Terminal. The final view replays while its diagnostic remains retained.
    Closed,
}

/// One queued outbound frame. The absolute index of the `LoginSuccess`
/// frame, recorded when it is queued, is what the send-acknowledgment ledger
/// compares against, so the frame itself carries only its bytes.
struct OutboundFrame {
    frame: Vec<u8>,
}

/// One connection's owned state: the retained inbound bytes, the queued
/// outbound frames, the send-acknowledgment ledger, and the phase.
struct Connection {
    kind: TransportKind,
    phase: Phase,
    codec: Option<ProtocolCodec>,
    inbound: Vec<u8>,
    outbound: VecDeque<OutboundFrame>,
    queued_total: usize,
    taken_total: usize,
    acked_total: usize,
    /// Absolute queue index of the `LoginSuccess` frame.
    success_index: Option<usize>,
    reservation: bool,
    closed: Option<ConnectionProgress>,
}

impl Connection {
    fn new(kind: TransportKind, deadline: Deadline, codec: ProtocolCodec) -> Self {
        Self {
            kind,
            phase: Phase::Hello { deadline },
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
            Phase::Hello { deadline }
            | Phase::Login { deadline }
            | Phase::Loading { deadline, .. }
            | Phase::Handoff { deadline, .. } => Some(deadline),
            Phase::Play { .. } | Phase::Closed => None,
        }
    }

    /// Queues one encoded control packet and returns its absolute index.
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

/// Renders one typed server packet into its complete length-prefixed wire
/// frame: the packet's registry key names the frame's packet id and the
/// codec writes the payload, matching the Go `WriteFrame` composition.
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

/// A malformed or wrong-phase frame closes silently; the class keeps the
/// frame diagnostic.
fn frame_refused() -> Close {
    (
        CloseReason::InvalidPlay,
        Some(ServerError::InvalidInput { field: "frame" }),
    )
}

/// An unencodable control packet is an internal transport failure.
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

/// Maps one `begin_login` refusal onto the frozen reject vocabulary. A full
/// player plane answers `LOGIN_SERVER_FULL`, a duplicate live identity
/// answers `LOGIN_ALREADY_ONLINE`, and every other refusal is the internal
/// error, mirroring the Go host's reservation answers.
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

/// The diagnostic class carried beside a queued login rejection, so the
/// transport matrix retains the internal failure for every wire answer.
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

/// The Go login driver's exact reject messages, keyed by the frozen code.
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
