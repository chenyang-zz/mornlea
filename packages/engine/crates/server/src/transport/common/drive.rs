use super::*;

impl ConnectionCore {
    /// Runs one bounded poll over the retained inbound bytes: at most
    /// [`POLL_FRAME_BUDGET`] frames and [`POLL_BYTE_BUDGET`] bytes of frame
    /// envelope per call, with a single larger valid frame processed alone,
    /// and the unconsumed suffix retained for the next poll.
    pub(super) fn drive(
        &mut self,
        id: ConnectionId,
        endpoint: &mut dyn TransportAuthority,
        clock: &dyn Clock,
    ) -> ConnectionProgress {
        let mut frames = 0usize;
        let mut bytes = 0usize;
        loop {
            let parsed = {
                let Some(conn) = self.connections.get(&id.get()) else {
                    return unknown_connection();
                };
                if conn.closed.is_some() {
                    break;
                }
                read_frame_ref(&conn.inbound)
            };
            let frame = match parsed {
                Ok(frame) => frame,
                // An incomplete frame waits for more bytes; the caller's
                // terminal evidence decides whether that wait ever ends.
                Err(ProtocolError::Truncated) => break,
                // Every other framing refusal is a malformed frame: the
                // connection closes silently before any payload is used.
                Err(_) => {
                    self.shut(
                        id,
                        CloseReason::InvalidPlay,
                        Some(ServerError::InvalidInput { field: "frame" }),
                        endpoint,
                    );
                    break;
                }
            };
            if frames > 0
                && (frames + 1 > POLL_FRAME_BUDGET
                    || bytes.saturating_add(frame.consumed) > POLL_BYTE_BUDGET)
            {
                break;
            }
            let (packet_id, payload) = (frame.packet_id, frame.payload.to_vec());
            let consumed = frame.consumed;
            {
                let Some(conn) = self.connections.get_mut(&id.get()) else {
                    return unknown_connection();
                };
                conn.inbound.drain(..consumed);
            }
            frames += 1;
            bytes += consumed;
            if let Err(close) =
                self.process_frame(id, packet_id, payload, endpoint, clock.monotonic())
            {
                self.shut_with(id, close, endpoint);
                break;
            }
        }
        let Some(conn) = self.connections.get(&id.get()) else {
            return unknown_connection();
        };
        if let Some(closed) = conn.closed {
            return closed;
        }
        if frames > 0 {
            ConnectionProgress::Advanced { frames }
        } else {
            ConnectionProgress::AwaitMore
        }
    }
    /// Advances the state machine by exactly one decoded frame.
    pub(super) fn process_frame(
        &mut self,
        id: ConnectionId,
        packet_id: u32,
        payload: Vec<u8>,
        endpoint: &mut dyn TransportAuthority,
        now: Instant,
    ) -> Result<(), Close> {
        let (kind, phase) = {
            let Some(conn) = self.connections.get(&id.get()) else {
                return Err((CloseReason::InvalidPlay, None));
            };
            (conn.kind, conn.phase)
        };
        match phase {
            Phase::Hello { .. } => {
                let packet = decode_client(State::Handshake, packet_id, &payload)
                    .map_err(|_| frame_refused())?;
                let ClientPacket::ClientHello(hello) = packet else {
                    return Err(frame_refused());
                };
                match validate_hello(hello) {
                    Ok(()) => {
                        let server = ServerPacket::ServerHello(
                            ServerHello::new(Identities::current().protocol)
                                .map_err(|_| packet_refused())?,
                        );
                        self.queue_control(id, &server)?;
                        let deadline = Deadline::after(now, self.limits.login_timeout)
                            .map_err(|error| (CloseReason::PeerGone, Some(error)))?;
                        let conn = self
                            .connections
                            .get_mut(&id.get())
                            .expect("connection exists");
                        conn.phase = Phase::Login { deadline };
                        Ok(())
                    }
                    Err(protocol::HandshakeRejection::VersionMismatch { server_version }) => {
                        // The negotiated mismatch answer is delivered before
                        // the connection ends; no session work happens.
                        let reject = HandshakeReject::new(
                            server_version,
                            protocol::HANDSHAKE_VERSION_MISMATCH,
                            "协议版本不匹配",
                        )
                        .map_err(|_| packet_refused())?;
                        self.queue_control(id, &ServerPacket::HandshakeReject(reject))?;
                        Err((CloseReason::PeerGone, None))
                    }
                }
            }
            Phase::Login { deadline } => {
                let packet = decode_client(State::Login, packet_id, &payload)
                    .map_err(|_| frame_refused())?;
                let ClientPacket::LoginStart(start) = packet else {
                    return Err(frame_refused());
                };
                let admitted = match admit_login(start) {
                    Ok(admitted) => admitted,
                    Err(protocol::LoginAdmissionError::InvalidIdentity) => {
                        return self.queue_login_reject(id, LOGIN_INVALID_IDENTITY);
                    }
                    Err(protocol::LoginAdmissionError::ProtocolViolation) => {
                        return self.queue_login_reject(id, LOGIN_PROTOCOL_VIOLATION);
                    }
                };
                match endpoint.begin_login(admitted, kind, deadline) {
                    Ok(ticket) => {
                        let conn = self
                            .connections
                            .get_mut(&id.get())
                            .expect("connection exists");
                        conn.phase = Phase::Loading { ticket, deadline };
                        Ok(())
                    }
                    Err(error) => self.queue_login_reject(id, begin_reject_code(&error)),
                }
            }
            // The session is prepared but not active, so any further frame is
            // unauthenticated play and the login is cancelled by the close.
            Phase::Loading { .. } | Phase::Handoff { .. } => Err(frame_refused()),
            Phase::Play { session } => {
                let packet =
                    decode_client(State::Play, packet_id, &payload).map_err(|_| frame_refused())?;
                let intent = PlayIntent::try_from(packet).map_err(|_| frame_refused())?;
                match endpoint.submit(session, intent) {
                    Ok(_) => Ok(()),
                    Err(error) => Err((submit_close_reason(&error), Some(error))),
                }
            }
            Phase::Closed => Ok(()),
        }
    }
    /// Queues the best-effort login rejection for one of the shared failure
    /// gates and reports the follow-on close.
    pub(super) fn queue_login_reject(&mut self, id: ConnectionId, code: u8) -> Result<(), Close> {
        let record = LoginReject::new(code, reject_message(code)).map_err(|_| packet_refused())?;
        self.queue_control(id, &ServerPacket::LoginReject(record))?;
        Err((CloseReason::PeerGone, Some(reject_error(code))))
    }
}
