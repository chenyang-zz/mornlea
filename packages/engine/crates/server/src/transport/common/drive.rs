use super::*;

impl ConnectionCore {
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
                Err(ProtocolError::Truncated) => break,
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
    pub(super) fn process_frame(
        &mut self,
        id: ConnectionId,
        packet_id: u32,
        payload: Vec<u8>,
        endpoint: &mut dyn TransportAuthority,
        now: Instant,
    ) -> Result<(), Close> {
        let _ = now;
        let (kind, phase) = {
            let Some(conn) = self.connections.get(&id.get()) else {
                return Err((CloseReason::InvalidPlay, None));
            };
            (conn.kind, conn.phase)
        };
        match phase {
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
    pub(super) fn queue_login_reject(&mut self, id: ConnectionId, code: u8) -> Result<(), Close> {
        let record = LoginReject::new(code, reject_message(code)).map_err(|_| packet_refused())?;
        self.queue_control(id, &ServerPacket::LoginReject(record))?;
        Err((CloseReason::PeerGone, Some(reject_error(code))))
    }
}
