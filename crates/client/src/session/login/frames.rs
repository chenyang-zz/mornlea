use super::*;

pub(super) fn handle_frame(
    session: &mut LiveSession,
    bytes: &[u8],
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
        (
            SessionPhase::Connecting | SessionPhase::Handshaking,
            ServerPacket::LoginSuccess(success),
        ) => {
            if success.player_id != session.identity.login().player_id {
                session.rejected_inbound = session.rejected_inbound.saturating_add(1);
                return Ok(());
            }
            session.phase = SessionPhase::Admitted;
            session.player_id = Some(success.player_id);
            session.mirror.admit()?;
            session.world_seed = Some(success.world_seed);
            session.world_preset = success.world_preset;
        }
        (
            SessionPhase::Connecting | SessionPhase::Handshaking,
            ServerPacket::LoginReject(reject),
        ) => {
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

fn stage_observation(session: &mut LiveSession, packet: ServerPacket) -> Result<(), ClientError> {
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

fn decode_state(phase: SessionPhase) -> State {
    match phase {
        SessionPhase::Connecting | SessionPhase::Handshaking => State::Login,
        SessionPhase::Admitted | SessionPhase::Closing | SessionPhase::Disconnected => State::Play,
    }
}

pub(super) fn transport_close_reason(error: ClientError) -> Result<CloseReason, ClientError> {
    match error {
        ClientError::Disconnected => Ok(CloseReason::RemoteDisconnect(control_text("")?)),
        ClientError::Timeout => Ok(CloseReason::Timeout),
        ClientError::Capacity => Ok(CloseReason::Capacity),
        _ => Ok(CloseReason::Internal),
    }
}

fn control_text(message: &str) -> Result<BoundedText, ClientError> {
    BoundedText::try_new(message.to_string(), TextKind::Control)
}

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

pub(super) fn install_frame(session: &mut LiveSession, frame: Arc<PresentationFrame>) {
    session.frame_index = frame.frame_index();
    session.visible = Some(frame);
    session.lifecycle =
        LifecycleProjectionState::try_new(session.epoch.get()).expect("checked generation");
}

pub(super) fn login_frame_bytes(identity: &ClientIdentity) -> Result<Vec<u8>, ClientError> {
    let payload = identity.login().encode().map_err(encode_failed)?;
    write_frame(LoginStart::PACKET_ID, &payload).map_err(encode_failed)
}

fn encode_failed(_: ProtocolError) -> ClientError {
    ClientError::Internal
}
