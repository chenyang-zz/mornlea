use super::*;

/// Handles one complete inbound frame against the current phase.
///
/// A frame that cannot be parsed under the landed framer (including a
/// declared body over the accepted frame cap) or decoded under the phase's
/// protocol state is rejected in place: counted, dropped and leaving every
/// owner unchanged. Only a validated packet may transition the phase, and the
/// login success additionally requires the confirmed identity to match the
/// request before admission.
pub(super) fn handle_frame(
    session: &mut LiveSession,
    bytes: &[u8],
    now: Instant,
    login_timeout: Duration,
    terminal: &mut Option<CloseReason>,
) -> Result<(), ClientError> {
    let frame = match read_frame_ref(bytes) {
        Ok(frame) => frame,
        Err(_) => {
            session.rejected_inbound = session.rejected_inbound.saturating_add(1);
            return Ok(());
        }
    };
    let state = decode_state(session.phase);
    let packet = match session
        .codec
        .decode_server(state, frame.packet_id, frame.payload)
    {
        Ok(packet) => packet,
        Err(_) => {
            session.rejected_inbound = session.rejected_inbound.saturating_add(1);
            return Ok(());
        }
    };
    match (session.phase, packet) {
        // The decoder already refused any version but the current one, so a
        // decoded hello is the accepted one by construction.
        (SessionPhase::Connecting, ServerPacket::ServerHello(_)) => {
            session.phase = SessionPhase::Handshaking;
            session.login_deadline = Some(now + login_timeout);
            match session
                .connector
                .try_send(session.ticket, &session.login_frame)
            {
                Ok(()) => {}
                Err(ClientError::Capacity) | Err(ClientError::Io) => {
                    if let Err(error) = queue_control(session, session.login_frame.clone()) {
                        if error == ClientError::Capacity {
                            *terminal = Some(CloseReason::Capacity);
                        } else {
                            return Err(error);
                        }
                    }
                }
                Err(error) => {
                    *terminal = Some(transport_close_reason(error)?);
                }
            }
        }
        (SessionPhase::Connecting, ServerPacket::HandshakeReject(reject)) => {
            *terminal = Some(CloseReason::LoginRejected(control_text(&reject.message)?));
        }
        (SessionPhase::Handshaking, ServerPacket::LoginSuccess(success)) => {
            if success.player_id != session.identity.login().player_id {
                // A confirmed identity that is not the requested one never
                // admits the session; the rejection leaves the handshake
                // waiting for the real answer.
                session.rejected_inbound = session.rejected_inbound.saturating_add(1);
                return Ok(());
            }
            session.phase = SessionPhase::Admitted;
            session.player_id = Some(success.player_id);
            session.mirror.admit()?;
            session.world_seed = Some(success.world_seed);
        }
        (SessionPhase::Handshaking, ServerPacket::LoginReject(reject)) => {
            *terminal = Some(CloseReason::LoginRejected(control_text(&reject.message)?));
        }
        (SessionPhase::Admitted, ServerPacket::Disconnect(disconnect)) => {
            *terminal = Some(CloseReason::RemoteDisconnect(control_text(
                &disconnect.message,
            )?));
        }
        (SessionPhase::Admitted, ServerPacket::KeepAlive(alive)) => {
            let reply = ClientPacket::KeepAliveReply(
                KeepAliveReply::new(alive.token).map_err(encode_failed)?,
            );
            let mut payload = [0; 8];
            let written = encode_client_into(&reply, &mut payload).map_err(encode_failed)?;
            let frame = write_frame(reply.key().id, &payload[..written]).map_err(encode_failed)?;
            if let Err(error) = queue_control(session, frame) {
                if error == ClientError::Capacity {
                    *terminal = Some(CloseReason::Capacity);
                } else {
                    return Err(error);
                }
            }
        }
        (SessionPhase::Admitted, packet) => match stage_observation(session, packet) {
            Ok(()) => {}
            // A complete authoritative packet already left the transport;
            // capacity ends this epoch explicitly rather than losing an update.
            Err(ClientError::Capacity) => *terminal = Some(CloseReason::Capacity),
            Err(ClientError::InvalidInput) => {
                session.rejected_inbound = session.rejected_inbound.saturating_add(1)
            }
            Err(error) => return Err(error),
        },
        _ => {
            session.rejected_inbound = session.rejected_inbound.saturating_add(1);
        }
    }
    Ok(())
}

/// Stages one decoded play packet as a pending accepted observation for the
/// mirror provider to consume. The observation key carries the next expected
/// mirror revision and the staged ordinal; source ticks and actor identity
/// resolution belong to that provider, so staging here is structural.
fn stage_observation(session: &mut LiveSession, packet: ServerPacket) -> Result<(), ClientError> {
    // Reject unissued source identities before they enter the retry-owned queue.
    match &packet {
        ServerPacket::PlayerState(state)
            if state.server_tick > session.player_source.map_or(0, |source| source.0)
                && state.last_input_sequence >= session.admission.next_sequence() =>
        {
            return Err(ClientError::InvalidInput);
        }
        ServerPacket::CommandRejected(rejection)
            if rejection.sequence >= session.admission.next_sequence() =>
        {
            return Err(ClientError::InvalidInput);
        }
        _ => {}
    }
    let revision = ConfirmedRevision::new(
        session
            .mirror
            .mirror()
            .revision()
            .get()
            .checked_add(1)
            .ok_or(ClientError::Capacity)?,
    );
    let ordinal =
        u32::try_from(session.mirror.observations().len()).map_err(|_| ClientError::Capacity)?;
    let key = ObservationKey::try_new(session.epoch, revision, ordinal)?;
    session.mirror.commit(&AcceptedObservation::try_new(
        key,
        None,
        packet,
        Vec::new(),
    )?)?;
    Ok(())
}

/// The protocol state the current session phase decodes under: handshake
/// negotiation, login admission, then steady-state play.
fn decode_state(phase: SessionPhase) -> State {
    match phase {
        SessionPhase::Connecting => State::Handshake,
        SessionPhase::Handshaking => State::Login,
        SessionPhase::Admitted | SessionPhase::Closing | SessionPhase::Disconnected => State::Play,
    }
}

/// Maps one transport-reported close to the local terminal reason. The
/// transport carries no disconnect text, so a source disconnect keeps an
/// empty control value rather than invented prose.
pub(super) fn transport_close_reason(error: ClientError) -> Result<CloseReason, ClientError> {
    match error {
        ClientError::Disconnected => Ok(CloseReason::RemoteDisconnect(control_text("")?)),
        ClientError::Timeout => Ok(CloseReason::Timeout),
        ClientError::Capacity => Ok(CloseReason::Capacity),
        _ => Ok(CloseReason::Internal),
    }
}

/// Wraps server control text byte-for-byte as bounded control text. The wire
/// control bound of 256 bytes and 256 runes is exactly the `Control`
/// admission, so a decoded message always fits.
fn control_text(message: &str) -> Result<BoundedText, ClientError> {
    BoundedText::try_new(message.to_string(), TextKind::Control)
}

/// Validates owned publication before transport release or state replacement.
pub(super) fn prepare_frame(
    session: &LiveSession,
    phase: SessionPhase,
    terminal: Option<CloseReason>,
    records: Vec<LifecycleRecord>,
    next_index: u64,
    limits: &ClientLimits,
) -> Result<Arc<PresentationFrame>, ClientError> {
    let revision = session.mirror.mirror().revision();
    let header = RecordHeader::try_new(session.epoch, revision, None, FamilyOperation::Upsert)?;
    let record = SessionRecord::try_new(header, phase, session.player_id, terminal)?;
    let mut families = vec![FamilyFrame::try_new(
        FamilyKey::try_new(FAMILY_SESSION)?,
        FamilyRecords::Session(vec![record]),
    )?];
    for records in [
        FamilyRecords::Input(vec![]),
        FamilyRecords::Terrain(vec![]),
        FamilyRecords::Actors(vec![]),
        FamilyRecords::PlayerView(vec![]),
        FamilyRecords::InventoryUi(vec![]),
        FamilyRecords::WorldUi(vec![]),
        FamilyRecords::AudioCues(vec![]),
        FamilyRecords::Lifecycle(records),
        FamilyRecords::Diagnostics(vec![publication::diagnostic_record(session, next_index)?]),
    ] {
        families.push(FamilyFrame::try_new(records.key(), records)?);
    }
    let frame = PresentationFrame::try_new(session.epoch, revision, next_index, families)?;
    frame.validate(limits)?;
    Ok(Arc::new(frame))
}

/// Installs an already-validated publication and consumes its transitions.
pub(super) fn install_frame(session: &mut LiveSession, frame: Arc<PresentationFrame>) {
    session.frame_index = frame.frame_index();
    session.visible = Some(frame);
    session.lifecycle =
        LifecycleProjectionState::try_new(session.epoch.get()).expect("checked generation");
}

/// The client's current-version hello frame through the landed encoder.
pub(super) fn hello_frame_bytes() -> Result<Vec<u8>, ClientError> {
    let hello = ClientHello::new(Identities::current().protocol).map_err(encode_failed)?;
    let payload = hello.encode().map_err(encode_failed)?;
    write_frame(ClientHello::PACKET_ID, &payload).map_err(encode_failed)
}

/// The client's login start frame for one checked identity.
pub(super) fn login_frame_bytes(identity: &ClientIdentity) -> Result<Vec<u8>, ClientError> {
    let payload = identity.login().encode().map_err(encode_failed)?;
    write_frame(LoginStart::PACKET_ID, &payload).map_err(encode_failed)
}

/// An already-validated record the landed encoder refuses is an internal
/// fault, never a wire condition to report as input.
fn encode_failed(_: ProtocolError) -> ClientError {
    ClientError::Internal
}
