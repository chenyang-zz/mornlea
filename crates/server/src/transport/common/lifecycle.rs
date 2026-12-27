use super::*;

impl ConnectionCore {
    pub fn new(limits: HandshakeLimits) -> Self {
        Self {
            limits,
            connections: BTreeMap::new(),
            closed_order: VecDeque::new(),
            next_id: 0,
            pending: 0,
        }
    }
    /// Reserves one prelogin slot and opens a connection in the login phase.
    /// The sixteenth simultaneous reservation succeeds; the seventeenth is
    /// refused with `Capacity` before any state is stored. A reservation is
    /// not an active S1 session.
    pub fn open(&mut self, kind: TransportKind, now: Instant) -> Result<ConnectionId, ServerError> {
        if self.pending >= self.limits.pending || self.next_id == u64::MAX {
            return Err(ServerError::Capacity {
                resource: Resource::PendingLogins,
                limit: self.limits.pending,
                observed: self.pending + 1,
            });
        }
        let deadline = Deadline::after(now, self.limits.login_timeout)?;
        let codec =
            ProtocolCodec::new().map_err(|_| ServerError::InvalidInput { field: "packet" })?;
        self.next_id += 1;
        let id = ConnectionId::try_from_raw(self.next_id)?;
        self.connections
            .insert(id.get(), Connection::new(kind, deadline, codec));
        self.pending += 1;
        Ok(id)
    }
    /// Closes one connection. Queued frames stay drainable while its terminal
    /// diagnostic is among the newest retained closes, so a rejection can
    /// reach the peer. A login whose handoff was never acknowledged is
    /// cancelled (the prepared session retires); a committed
    /// connection closes through the ordinary session lane, so a late
    /// cancellation never un-commits a handoff.
    pub fn close(
        &mut self,
        id: ConnectionId,
        reason: CloseReason,
        endpoint: &mut dyn TransportAuthority,
    ) {
        self.shut(id, reason, None, endpoint);
    }
    pub fn retained_connections(&self) -> usize {
        self.connections.len()
    }
    pub(crate) fn active_session(&self, id: ConnectionId) -> Option<SessionKey> {
        match self.connections.get(&id.get())?.phase {
            Phase::Play { session } => Some(session),
            _ => None,
        }
    }
    pub fn retained_len(&self, id: ConnectionId) -> Option<usize> {
        self.connections
            .get(&id.get())
            .map(|conn| conn.inbound.len())
    }
    pub fn pending_control_len(&self, id: ConnectionId) -> Option<usize> {
        self.connections
            .get(&id.get())
            .map(|conn| conn.outbound.len())
    }
    pub(super) fn replay_or_expire(
        &mut self,
        id: ConnectionId,
        endpoint: &mut dyn TransportAuthority,
        clock: &dyn Clock,
    ) -> Option<ConnectionProgress> {
        if let Some(closed) = self.replay(id) {
            return Some(closed);
        }
        let now = clock.monotonic();
        let expired = self
            .connections
            .get(&id.get())
            .and_then(|conn| conn.deadline())
            .is_some_and(|deadline| deadline.expired(now));
        if expired {
            let timeout = ServerError::Timeout {
                operation: Operation::Transport,
            };
            Some(self.shut(id, CloseReason::PeerGone, Some(timeout), endpoint))
        } else {
            None
        }
    }
    pub(super) fn replay(&self, id: ConnectionId) -> Option<ConnectionProgress> {
        self.connections.get(&id.get()).and_then(|conn| conn.closed)
    }
    pub(super) fn shut(
        &mut self,
        id: ConnectionId,
        reason: CloseReason,
        class: Option<ServerError>,
        endpoint: &mut dyn TransportAuthority,
    ) -> ConnectionProgress {
        let cancel = {
            let Some(conn) = self.connections.get_mut(&id.get()) else {
                return unknown_connection();
            };
            if let Some(closed) = conn.closed {
                return closed;
            }
            match conn.phase {
                Phase::Loading { ticket, .. } | Phase::Handoff { ticket, .. } => Some(ticket),
                Phase::Play { session } => {
                    let _ = endpoint.close_session(session, reason);
                    None
                }
                Phase::Login { .. } | Phase::Closed => None,
            }
        };
        if let Some(ticket) = cancel {
            endpoint.cancel_login(ticket);
        }
        self.record_close(id, reason, class)
    }
    pub(super) fn shut_with(
        &mut self,
        id: ConnectionId,
        close: Close,
        endpoint: &mut dyn TransportAuthority,
    ) -> ConnectionProgress {
        self.shut(id, close.0, close.1, endpoint)
    }
    pub(super) fn record_close(
        &mut self,
        id: ConnectionId,
        reason: CloseReason,
        class: Option<ServerError>,
    ) -> ConnectionProgress {
        let progress = ConnectionProgress::Closed { reason, class };
        let Some(conn) = self.connections.get_mut(&id.get()) else {
            return unknown_connection();
        };
        if let Some(closed) = conn.closed {
            return closed;
        }
        conn.phase = Phase::Closed;
        self.release_reservation(id);
        let conn = self
            .connections
            .get_mut(&id.get())
            .expect("connection exists");
        conn.inbound = Vec::new();
        conn.codec.take();
        conn.closed = Some(progress);
        self.closed_order.push_back(id.get());
        while self.closed_order.len() > TERMINAL_CONNECTION_CAP {
            let oldest = self
                .closed_order
                .pop_front()
                .expect("terminal record exists");
            if self
                .connections
                .get(&oldest)
                .is_some_and(|conn| matches!(conn.phase, Phase::Closed))
            {
                self.connections.remove(&oldest);
            }
        }
        progress
    }
    pub(super) fn release_reservation(&mut self, id: ConnectionId) {
        if let Some(conn) = self.connections.get_mut(&id.get())
            && conn.reservation
        {
            conn.reservation = false;
            self.pending = self.pending.saturating_sub(1);
        }
    }
    pub(super) fn queue_control(
        &mut self,
        id: ConnectionId,
        packet: &ServerPacket,
    ) -> Result<usize, Close> {
        self.connections
            .get_mut(&id.get())
            .expect("connection exists")
            .queue_packet(packet)
            .map_err(|error| (CloseReason::PeerGone, Some(error)))
    }
}
