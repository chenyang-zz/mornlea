//! In-process Memory transport adapter over [`ConnectionCore`](super::common::ConnectionCore).

use std::time::Instant;

use protocol::{ClientPacket, ProtocolError, encode_client_into, write_frame};

use crate::contracts::{
    Clock, CloseReason, ConnectionId, ConnectionProgress, ServerError, SessionKey, TransportKind,
};

use super::common::{ConnectionCore, HandshakeLimits, TransportAuthority};
use crate::core::publication::{PreparedFrame, PreparedPublicationPort};

/// In-process transport endpoint over the shared connection core.
pub struct MemoryTransport {
    core: ConnectionCore,
}

impl MemoryTransport {
    pub fn new() -> Self {
        Self {
            core: ConnectionCore::new(HandshakeLimits::source()),
        }
    }

    pub fn connect(&mut self, now: Instant) -> Result<ConnectionId, ServerError> {
        self.core.open(TransportKind::Memory, now)
    }

    pub fn send(
        &mut self,
        id: ConnectionId,
        bytes: Vec<u8>,
        endpoint: &mut dyn TransportAuthority,
        clock: &dyn Clock,
    ) -> ConnectionProgress {
        self.core.ingest(id, bytes, false, endpoint, clock)
    }

    pub fn poll(
        &mut self,
        id: ConnectionId,
        endpoint: &mut dyn TransportAuthority,
        clock: &dyn Clock,
    ) -> ConnectionProgress {
        self.core.poll(id, endpoint, clock)
    }

    /// Hands the peer up to `max_frames` queued control frames in queue order.
    /// Ownership transfers to the caller; the send ledger keeps the order for
    /// a later `acknowledge`.
    pub fn receive(
        &mut self,
        id: ConnectionId,
        max_frames: usize,
        max_bytes: usize,
    ) -> Vec<Vec<u8>> {
        self.core.take_frames(id, max_frames, max_bytes)
    }

    /// Marks `frames` taken frames as consumed by the peer. A mark covering
    /// the queued success commits the handoff exactly once and admits play.
    pub fn acknowledge(
        &mut self,
        id: ConnectionId,
        frames: usize,
        endpoint: &mut dyn TransportAuthority,
    ) -> ConnectionProgress {
        self.core.ack_sent(id, frames, endpoint)
    }

    /// Closes one connection. Queued control frames stay drainable; an
    /// unacknowledged login cancels while a committed session closes through
    /// the ordinary session lane.
    pub fn close(
        &mut self,
        id: ConnectionId,
        reason: CloseReason,
        endpoint: &mut dyn TransportAuthority,
    ) {
        self.core.close(id, reason, endpoint)
    }

    pub fn retained_len(&self, id: ConnectionId) -> Option<usize> {
        self.core.retained_len(id)
    }

    /// Drains complete canonical protocol frames under explicit budgets in
    /// publication order; the undelivered suffix stays queued for the next drain. The only
    /// authority surface touched is the publication port, so delivery observes
    /// frames without mutating world state.
    pub fn drain_session(
        endpoint: &mut dyn TransportAuthority,
        session: SessionKey,
        max_frames: usize,
        max_bytes: usize,
    ) -> Result<Vec<Vec<u8>>, ServerError> {
        endpoint.take_outbox(session, max_frames, max_bytes)
    }

    /// Moves prepared owners through the narrow publication port only.
    /// Queue receipts and this observation do not acknowledge peer consumption.
    pub fn drain_prepared_session(
        endpoint: &mut dyn PreparedPublicationPort,
        session: SessionKey,
        max_frames: usize,
        max_bytes: usize,
    ) -> Result<Vec<PreparedFrame>, ServerError> {
        endpoint.take_prepared_outbox(session, max_frames, max_bytes)
    }

    /// Frames one owned client packet into its length-prefixed wire envelope:
    /// the packet's registry key names the packet id and the protocol codec
    /// writes the payload, matching the control-frame composition the core
    /// uses for its own answers.
    pub fn encode_frame(packet: &ClientPacket) -> Result<Vec<u8>, ServerError> {
        let mut buffer = vec![0u8; 64];
        let payload = loop {
            match encode_client_into(packet, &mut buffer) {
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
}

impl Default for MemoryTransport {
    fn default() -> Self {
        Self::new()
    }
}
