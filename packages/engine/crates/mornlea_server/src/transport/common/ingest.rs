use super::*;

impl ConnectionCore {
    /// Offers one owned incoming chunk. A chunk that would push the retained
    /// unconsumed bytes past [`RECEIVE_BUFFER_CAP`] is refused before any of
    /// it is appended and the connection closes `Capacity` silently;
    /// otherwise the bytes are appended and one bounded poll runs. `terminal`
    /// marks end-of-stream evidence: a still-truncated tail then closes the
    /// connection silently.
    pub fn ingest(
        &mut self,
        id: ConnectionId,
        bytes: Vec<u8>,
        terminal: bool,
        endpoint: &mut dyn TransportAuthority,
        clock: &dyn Clock,
    ) -> ConnectionProgress {
        if let Some(progress) = self.replay_or_expire(id, endpoint, clock) {
            return progress;
        }
        let cap_refused = self.connections.get(&id.get()).is_some_and(|conn| {
            conn.inbound.len().saturating_add(bytes.len()) > RECEIVE_BUFFER_CAP
        });
        if cap_refused {
            return self.shut(id, CloseReason::Capacity, None, endpoint);
        }
        let Some(conn) = self.connections.get_mut(&id.get()) else {
            return unknown_connection();
        };
        conn.inbound.extend_from_slice(&bytes);
        let progress = self.drive(id, endpoint, clock);
        // End-of-stream evidence: no further bytes can arrive, so an
        // unconsumed tail can never complete. The connection ends without a
        // wire answer, like the Go driver's EOF path.
        if terminal
            && self
                .connections
                .get(&id.get())
                .is_some_and(|conn| conn.closed.is_none())
        {
            return self.shut(id, CloseReason::PeerGone, None, endpoint);
        }
        progress
    }
    /// Drives one connection without new bytes: it advances an in-flight
    /// login by one `poll_login`, otherwise re-runs one bounded poll over
    /// retained input, and reports deadline expiry. Play-phase liveness
    /// probing stays with the adapter; this poll never blocks.
    pub fn poll(
        &mut self,
        id: ConnectionId,
        endpoint: &mut dyn TransportAuthority,
        clock: &dyn Clock,
    ) -> ConnectionProgress {
        if let Some(progress) = self.replay_or_expire(id, endpoint, clock) {
            return progress;
        }
        let loading = self
            .connections
            .get(&id.get())
            .is_some_and(|conn| matches!(conn.phase, Phase::Loading { .. }));
        if !loading {
            return self.drive(id, endpoint, clock);
        }
        let (ticket, deadline) = match &self.connections[&id.get()].phase {
            Phase::Loading { ticket, deadline } => (*ticket, *deadline),
            _ => return unknown_connection(),
        };
        match endpoint.poll_login(ticket) {
            LoginPoll::Pending => ConnectionProgress::AwaitMore,
            LoginPoll::Ready {
                session: _,
                success,
            } => match self.queue_control(id, &success) {
                Ok(index) => {
                    let conn = self
                        .connections
                        .get_mut(&id.get())
                        .expect("connection exists");
                    conn.success_index = Some(index);
                    conn.phase = Phase::Handoff { ticket, deadline };
                    ConnectionProgress::Advanced { frames: 1 }
                }
                Err(close) => self.shut_with(id, close, endpoint),
            },
            LoginPoll::Failed { error, reject } => {
                // The endpoint already cancelled the load and retired the
                // prepared slot before reporting the failure, so the close
                // records only: cancelling again would double-retire. The
                // best-effort reject still reaches the peer first.
                let queued = (|| {
                    let record = LoginReject::new(reject, reject_message(reject))
                        .map_err(|_| (CloseReason::PeerGone, Some(reject_error(reject))))?;
                    self.queue_control(id, &ServerPacket::LoginReject(record))
                        .map(|_| ())
                })();
                let close = queued.err().unwrap_or((CloseReason::PeerGone, Some(error)));
                self.record_close(id, close.0, close.1)
            }
        }
    }
    /// Marks `frames` queued frames as actually sent by the adapter. When the
    /// acknowledgment covers the queued `LoginSuccess` frame, the handoff
    /// commits exactly once and the connection enters Play; a commit failure
    /// closes the connection with the typed error.
    pub fn ack_sent(
        &mut self,
        id: ConnectionId,
        frames: usize,
        endpoint: &mut dyn TransportAuthority,
    ) -> ConnectionProgress {
        if let Some(closed) = self.replay(id) {
            return closed;
        }
        let Some(conn) = self.connections.get_mut(&id.get()) else {
            return unknown_connection();
        };
        let markable = conn.taken_total.saturating_sub(conn.acked_total);
        let marked = frames.min(markable);
        conn.acked_total += marked;
        let success_acked = conn
            .success_index
            .is_some_and(|index| index < conn.acked_total);
        let handoff = match conn.phase {
            Phase::Handoff {
                ticket,
                deadline: _,
            } => Some(ticket),
            _ => None,
        };
        let Some(ticket) = handoff.filter(|_| success_acked) else {
            return if marked > 0 {
                ConnectionProgress::Advanced { frames: marked }
            } else {
                ConnectionProgress::AwaitMore
            };
        };
        match endpoint.commit_login(ticket) {
            Ok(session) => {
                let conn = self
                    .connections
                    .get_mut(&id.get())
                    .expect("connection exists");
                conn.phase = Phase::Play { session };
                // A committed connection no longer holds a prelogin slot; it
                // holds an active session slot instead.
                self.release_reservation(id);
                ConnectionProgress::Advanced {
                    frames: marked.max(1),
                }
            }
            Err(error) => self.shut(id, CloseReason::PeerGone, Some(error), endpoint),
        }
    }
    /// Hands the adapter up to `max_frames` queued frames and up to
    /// `max_bytes` of frame envelope, always delivering a nonempty queue's
    /// first frame even when it alone exceeds the byte budget. Ownership of
    /// the returned buffers transfers to the caller; the acknowledgment
    /// ledger keeps the send order.
    pub fn take_frames(
        &mut self,
        id: ConnectionId,
        max_frames: usize,
        max_bytes: usize,
    ) -> Vec<Vec<u8>> {
        let Some(conn) = self.connections.get_mut(&id.get()) else {
            return Vec::new();
        };
        let mut taken = Vec::new();
        let mut bytes = 0usize;
        while taken.len() < max_frames {
            let Some(next) = conn.outbound.front() else {
                break;
            };
            let next_bytes = bytes.saturating_add(next.frame.len());
            if !taken.is_empty() && next_bytes > max_bytes {
                break;
            }
            bytes = next_bytes;
            taken.push(conn.outbound.pop_front().expect("front frame exists").frame);
        }
        conn.taken_total += taken.len();
        taken
    }
}
