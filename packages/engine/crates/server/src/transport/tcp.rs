//! Loopback TCP adapter over the shared transport admission core.
//!
//! This module owns the socket half of the remote transport: a loopback
//! listener with ephemeral ports, one nonblocking stream per accepted peer,
//! and the pump calls that move bytes between those streams and the single
//! shared [`ConnectionCore`]. Every decoded frame travels through the core,
//! so hello validation, the prelogin reservation, login admission, and play
//! conversion are never duplicated here; the adapter moves opaque envelopes
//! in and out.
//!
//! The serving model is synchronous and caller-driven: the owner calls
//! `accept_one`, `pump_in`, `flush_out`, and `poll` as its loop schedules
//! them. No call blocks and no call sleeps; each does bounded work per
//! connection. All deadlines come from the injected clock the caller passes
//! through, so virtual time alone drives the hello and login expiries.
//!
//! Outbound traffic has three ownership lanes. Control frames the core queues
//! (hello answers, rejects, the login success record) are already complete
//! envelopes and leave through `flush_out`, which reports them sent through
//! the core acknowledgment ledger; only the acknowledged success handoff
//! admits play. Publication frames already own their packet identity and
//! canonical framing. `forward_outbox` transfers them to the committed
//! session's socket without reconstructing packet IDs or re-encoding bytes.
//! `forward_prepared_outbox` moves immutable prepared owners without copying
//! encoded bodies. All lanes share one per-connection send queue with the same
//! frame bound the authority applies per session, so a peer that stops reading cannot
//! grow the adapter without limit.
//!
//! Saturation detection stays with the publication owner: when the
//! authority retires a receiver, the serving loop reaps the connection
//! through `close_slow_receiver`. The adapter owns the close mechanics for
//! that reap and never appends a disconnect frame of its own.

mod queue;
use queue::{Queued, drain_queue};

use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};

use crate::contracts::{
    Clock, CloseReason, ConnectionId, ConnectionProgress, SessionKey, TransportKind,
};
use crate::core::publication::{PreparedFrame, PreparedPublicationPort};
use crate::transport::common::{ConnectionCore, HandshakeLimits, TransportAuthority};

/// Bytes read per nonblocking socket read.
const READ_CHUNK: usize = 4096;
/// Reads attempted per `pump_in` call, bounding one pump's socket work.
const READS_PER_PUMP: usize = 16;
/// Core frames moved per `flush_out` call, matching the core poll budget.
const FLUSH_FRAME_BUDGET: usize = 64;
/// Envelope bytes moved per `flush_out` call, matching the core poll budget.
const FLUSH_BYTE_BUDGET: usize = 1 << 20;
/// Every write, including interrupted attempts, consumes one unit of work.
const WRITE_ATTEMPT_BUDGET: usize = 64;
/// Per-connection queued send frames, mirroring the per-session outbox bound
/// the authority enforces. A peer that stops reading trips this ceiling
/// instead of growing the adapter without limit.
const MAX_QUEUED_SEND_FRAMES: usize = 512;

/// One accepted peer: its nonblocking stream, the ordered send queue shared
/// by all outbound lanes, and the written prefix of the queue head.
struct TcpConn {
    stream: TcpStream,
    queue: VecDeque<Queued>,
    head: usize,
}

/// Completed core frames remain acknowledgeable even if a later write fails.
struct DrainResult {
    sent_core: usize,
    fatal: Option<io::Error>,
}

impl TcpConn {
    fn fill_prepared(
        &mut self,
        session: SessionKey,
        endpoint: &mut dyn PreparedPublicationPort,
        max_frames: usize,
        max_bytes: usize,
    ) -> io::Result<usize> {
        let available = MAX_QUEUED_SEND_FRAMES.saturating_sub(self.queue.len());
        if available == 0 || max_frames == 0 {
            return Ok(0);
        }
        let envelopes = endpoint
            .take_prepared_outbox(session, max_frames.min(available), max_bytes)
            .map_err(|_| io::Error::new(io::ErrorKind::NotConnected, "session outbox is gone"))?;
        let moved = envelopes.len();
        for frame in envelopes {
            self.queue.push_back(Queued::Prepared(frame));
        }
        debug_assert!(self.queue.len() <= MAX_QUEUED_SEND_FRAMES);
        Ok(moved)
    }

    fn drain_queue(&mut self) -> DrainResult {
        drain_queue(&mut self.stream, &mut self.queue, &mut self.head)
    }
}

/// A read-only peer has no login reservation or player ingress.
pub(crate) struct TcpObserver(TcpConn);

impl TcpObserver {
    pub(crate) fn forward(
        &mut self,
        session: SessionKey,
        source: &mut dyn PreparedPublicationPort,
    ) -> io::Result<()> {
        match self.0.stream.peek(&mut [0; 1]) {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(()),
            Err(error) => return Err(error),
            Ok(_) => return Err(io::ErrorKind::ConnectionAborted.into()),
        }
        self.0
            .fill_prepared(session, source, FLUSH_FRAME_BUDGET, FLUSH_BYTE_BUDGET)?;
        match self.0.drain_queue().fatal {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub(crate) fn close(&self) -> io::Result<()> {
        self.0.stream.shutdown(Shutdown::Both)
    }
}

/// Loopback TCP transport over the shared admission core.
pub struct TcpTransport {
    listener: TcpListener,
    core: ConnectionCore,
    streams: BTreeMap<u64, TcpConn>,
}

impl TcpTransport {
    /// Binds a nonblocking loopback listener on an ephemeral port with the
    /// frozen source handshake limits.
    pub fn bind_loopback() -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        Self::from_listener(listener)
    }

    /// Takes ownership of an already-bound loopback listener (for `--listen`).
    pub fn from_listener(listener: TcpListener) -> io::Result<Self> {
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            core: ConnectionCore::new(HandshakeLimits::source()),
            streams: BTreeMap::new(),
        })
    }

    /// The loopback address peers connect to.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// The play session the core has handed this connection, when Play is live.
    pub fn active_session(&self, id: ConnectionId) -> Option<SessionKey> {
        self.core.active_session(id)
    }

    fn accept_peer(&self) -> io::Result<Option<TcpConn>> {
        let (stream, _) = match self.listener.accept() {
            Ok(pair) => pair,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(error) => return Err(error),
        };
        stream.set_nonblocking(true)?;
        Ok(Some(TcpConn {
            stream,
            queue: VecDeque::new(),
            head: 0,
        }))
    }

    pub(crate) fn accept_observer(&self) -> io::Result<Option<TcpObserver>> {
        self.accept_peer().map(|peer| peer.map(TcpObserver))
    }

    /// Accepts one pending peer and reserves its prelogin slot. Returns
    /// `None` when no peer is waiting; a refused reservation drops the peer
    /// at once and also reports `None`, since the refusal itself is the
    /// observable answer.
    pub fn accept_one(
        &mut self,
        endpoint: &mut dyn TransportAuthority,
        clock: &dyn Clock,
    ) -> io::Result<Option<ConnectionId>> {
        let Some(peer) = self.accept_peer()? else {
            return Ok(None);
        };
        peer.stream.set_nodelay(true)?;
        let _ = endpoint;
        let id = match self.core.open(TransportKind::Tcp, clock.monotonic()) {
            Ok(id) => id,
            Err(_) => return Ok(None),
        };
        self.streams.insert(id.get(), peer);
        Ok(Some(id))
    }

    /// Reads available bytes from one peer and offers them to the core. Each
    /// read chunk runs one bounded core poll, so a coalesced burst processes
    /// under the same frame and byte budgets as any other ingress. A socket
    /// without a live stream delegates to the core poll so timeouts and
    /// replays still report.
    pub fn pump_in(
        &mut self,
        id: ConnectionId,
        endpoint: &mut dyn TransportAuthority,
        clock: &dyn Clock,
    ) -> ConnectionProgress {
        if !self.streams.contains_key(&id.get()) {
            return self.core.poll(id, endpoint, clock);
        }
        enum Outcome {
            Data(Vec<u8>),
            Eof,
            Wait,
            Reset,
        }
        let mut last = ConnectionProgress::AwaitMore;
        for _ in 0..READS_PER_PUMP {
            let outcome = {
                let conn = self
                    .streams
                    .get_mut(&id.get())
                    .expect("stream presence checked above");
                let mut chunk = [0u8; READ_CHUNK];
                match conn.stream.read(&mut chunk) {
                    Ok(0) => Outcome::Eof,
                    Ok(read) => Outcome::Data(chunk[..read].to_vec()),
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => Outcome::Wait,
                    Err(_) => Outcome::Reset,
                }
            };
            match outcome {
                Outcome::Data(bytes) => {
                    let progress = self.core.ingest(id, bytes, false, endpoint, clock);
                    if matches!(progress, ConnectionProgress::Closed { .. }) {
                        // Give a queued rejection one bounded send opportunity,
                        // then release the socket even if the peer cannot read.
                        let _ = self.flush_out(id, endpoint);
                        self.drop_stream(id);
                        return progress;
                    }
                    last = progress;
                }
                Outcome::Eof => {
                    // End of stream is terminal evidence: a truncated tail
                    // can never complete, so the core closes it silently.
                    let progress = self.core.ingest(id, Vec::new(), true, endpoint, clock);
                    self.drop_stream(id);
                    return progress;
                }
                Outcome::Wait => break,
                Outcome::Reset => {
                    // Abrupt peer loss closes the core connection through
                    // the ordinary lane, cancelling an unacknowledged login
                    // or retiring the session, and drops the dead socket so
                    // no half-open reservation survives.
                    self.core.close(id, CloseReason::PeerGone, endpoint);
                    self.drop_stream(id);
                    return ConnectionProgress::Closed {
                        reason: CloseReason::PeerGone,
                        class: None,
                    };
                }
            }
        }
        last
    }

    /// Moves newly queued core frames onto the send queue, writes what the
    /// socket accepts, and acknowledges exactly the fully written core frames
    /// against the core ledger. Returns the fully sent core frame count with
    /// the acknowledgment progress. A send queue past its bound closes the
    /// connection as a slow receiver instead of growing without limit.
    pub fn flush_out(
        &mut self,
        id: ConnectionId,
        endpoint: &mut dyn TransportAuthority,
    ) -> (usize, ConnectionProgress) {
        let fresh = self
            .core
            .take_frames(id, FLUSH_FRAME_BUDGET, FLUSH_BYTE_BUDGET);
        let Some(conn) = self.streams.get_mut(&id.get()) else {
            return (0, self.core.ack_sent(id, 0, endpoint));
        };
        for frame in fresh {
            conn.queue.push_back(Queued::Core(frame));
        }
        if conn.queue.len() > MAX_QUEUED_SEND_FRAMES {
            return (0, self.shut_locked(id, CloseReason::SlowReceiver, endpoint));
        }
        let result = conn.drain_queue();
        // A completed login handoff wins even if a later queued write failed.
        let mut progress = self.core.ack_sent(id, result.sent_core, endpoint);
        if result.fatal.is_some() {
            progress = self.shut_locked(id, CloseReason::PeerGone, endpoint);
        } else if matches!(progress, ConnectionProgress::Closed { .. }) {
            self.drop_stream(id);
        }
        (result.sent_core, progress)
    }

    /// Drives one connection without new bytes: an in-flight login advances
    /// by one load poll and deadline expiry closes the reservation. The
    /// socket gets one bounded rejection flush on closure, then retires.
    pub fn poll(
        &mut self,
        id: ConnectionId,
        endpoint: &mut dyn TransportAuthority,
        clock: &dyn Clock,
    ) -> ConnectionProgress {
        let progress = self.core.poll(id, endpoint, clock);
        if matches!(progress, ConnectionProgress::Closed { .. }) {
            let _ = self.flush_out(id, endpoint);
            self.drop_stream(id);
        }
        progress
    }

    /// Closes one connection through the ordinary lane and releases its
    /// socket. Unsent queued bytes are dropped with the socket; previously
    /// flushed bytes are already with the peer.
    pub fn close(
        &mut self,
        id: ConnectionId,
        reason: CloseReason,
        endpoint: &mut dyn TransportAuthority,
    ) {
        let _ = self.shut_locked(id, reason, endpoint);
    }

    /// Reaps a connection whose session the publication path already retired
    /// as a slow receiver. The core close tolerates the already-retired
    /// session lane, and no disconnect frame is queued: the peer observes
    /// the held frames already flushed, then end of stream. Saturation
    /// detection itself stays with the publication owner; this call owns
    /// only the close mechanics.
    pub fn close_slow_receiver(
        &mut self,
        id: ConnectionId,
        endpoint: &mut dyn TransportAuthority,
    ) -> ConnectionProgress {
        self.shut_locked(id, CloseReason::SlowReceiver, endpoint)
    }

    /// Transfers complete publication frames to their committed connection.
    /// Connection identity and send capacity are checked before the authority
    /// relinquishes ownership; a full socket queue leaves its outbox untouched.
    /// Returned copies are the exact queued bytes and bypass core acknowledgments.
    pub fn forward_outbox(
        &mut self,
        id: ConnectionId,
        session: SessionKey,
        endpoint: &mut dyn TransportAuthority,
        max_frames: usize,
        max_bytes: usize,
    ) -> io::Result<Vec<Vec<u8>>> {
        if self.core.active_session(id) != Some(session) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "connection does not own the session",
            ));
        }
        let Some(conn) = self.streams.get_mut(&id.get()) else {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "connection has no socket",
            ));
        };
        let available = MAX_QUEUED_SEND_FRAMES.saturating_sub(conn.queue.len());
        if available == 0 || max_frames == 0 {
            return Ok(Vec::new());
        }
        let envelopes = endpoint
            .take_outbox(session, max_frames.min(available), max_bytes)
            .map_err(|_| io::Error::new(io::ErrorKind::NotConnected, "session outbox is gone"))?;
        for envelope in &envelopes {
            conn.queue.push_back(Queued::Outbox(envelope.clone()));
        }
        debug_assert!(conn.queue.len() <= MAX_QUEUED_SEND_FRAMES);
        let result = conn.drain_queue();
        let progress = self.core.ack_sent(id, result.sent_core, endpoint);
        if let Some(error) = result.fatal {
            self.shut_locked(id, CloseReason::PeerGone, endpoint);
            return Err(error);
        }
        if matches!(progress, ConnectionProgress::Closed { .. }) {
            self.drop_stream(id);
        }
        Ok(envelopes)
    }

    /// Moves immutable prepared owners into the committed socket's shared FIFO.
    /// Identity and capacity are checked before authority relinquishes ownership.
    /// The count acknowledges transfer alone; only completed core frames settle
    /// the login ledger, and a later fatal write preserves its original I/O error.
    pub fn forward_prepared_outbox<T: TransportAuthority + PreparedPublicationPort>(
        &mut self,
        id: ConnectionId,
        session: SessionKey,
        endpoint: &mut T,
        max_frames: usize,
        max_bytes: usize,
    ) -> io::Result<usize> {
        if self.core.active_session(id) != Some(session) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "connection does not own the session",
            ));
        }
        let Some(conn) = self.streams.get_mut(&id.get()) else {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "connection has no socket",
            ));
        };
        if max_frames == 0 || conn.queue.len() >= MAX_QUEUED_SEND_FRAMES {
            return Ok(0);
        }
        let moved = conn.fill_prepared(session, endpoint, max_frames, max_bytes)?;
        let result = conn.drain_queue();
        let progress = self.core.ack_sent(id, result.sent_core, endpoint);
        if let Some(error) = result.fatal {
            self.shut_locked(id, CloseReason::PeerGone, endpoint);
            return Err(error);
        }
        if matches!(progress, ConnectionProgress::Closed { .. }) {
            self.drop_stream(id);
        }
        Ok(moved)
    }

    /// Number of sockets still owned by the adapter.
    pub fn retained_sockets(&self) -> usize {
        self.streams.len()
    }

    /// Retained unconsumed inbound bytes for one connection, mirroring the
    /// core count. Cases use it to prove a split frame arrived before it
    /// could complete.
    pub fn retained_len(&self, id: ConnectionId) -> Option<usize> {
        self.core.retained_len(id)
    }

    /// Drains queued core frames without acknowledging them. This is an
    /// assertion seam for cases that must observe the queue after a close;
    /// it must not interleave with `flush_out` on a live connection, since
    /// taken-but-unacknowledged frames would skew the send ledger.
    pub fn pending_control_frames(&mut self, id: ConnectionId) -> Vec<Vec<u8>> {
        self.core
            .take_frames(id, FLUSH_FRAME_BUDGET, FLUSH_BYTE_BUDGET)
    }

    /// Closes the core connection and releases its socket, reporting the
    /// terminal view.
    fn shut_locked(
        &mut self,
        id: ConnectionId,
        reason: CloseReason,
        endpoint: &mut dyn TransportAuthority,
    ) -> ConnectionProgress {
        self.core.close(id, reason, endpoint);
        self.drop_stream(id);
        self.core.ack_sent(id, 0, endpoint)
    }

    /// Shuts a socket down and forgets it. Shutdown errors are ignored: a
    /// dead peer needs no graceful goodbye.
    fn drop_stream(&mut self, id: ConnectionId) {
        if let Some(conn) = self.streams.remove(&id.get()) {
            let _ = conn.stream.shutdown(Shutdown::Both);
        }
    }
}

#[cfg(test)]
mod prepared_tests;
#[cfg(test)]
mod tests;
