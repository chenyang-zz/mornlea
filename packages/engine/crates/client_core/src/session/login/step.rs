use super::*;

impl ClientEndpoint for LoginSession {
    fn connect(
        &mut self,
        endpoint: Endpoint,
        identity: ClientIdentity,
    ) -> Result<SessionEpoch, ClientError> {
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.terminal.is_none())
        {
            return Err(ClientError::InvalidState);
        }
        let connector = match &endpoint {
            Endpoint::Memory { connector_id } => self
                .connectors
                .resolve(*connector_id)
                .ok_or(ClientError::InvalidInput)?,
            Endpoint::Tcp(_) => Arc::clone(&self.tcp),
        };
        // The hello frame is encoded before the transport is acquired, so an
        // encoding refusal can never leak a ticket.
        let epoch = self.owner.next_epoch()?;
        let hello = hello_frame_bytes()?;
        let ticket = connector.try_connect(&endpoint, &identity)?;
        // Everything fallible after the ticket acquisition is guarded: a
        // refused construction releases the freshly acquired transport, so an
        // error leaves no leaked ticket behind.
        let mut session = match self.build_live_session(
            endpoint,
            identity,
            Arc::clone(&connector),
            ticket,
            epoch,
        ) {
            Ok(session) => session,
            Err(error) => {
                let _ = connector.close(ticket);
                return Err(error);
            }
        };
        // The current-version hello goes out immediately. A `Capacity` or
        // `Io` refusal retains the complete frame for the next step's retry;
        // nothing partial is ever sent.
        match session.connector.try_send(session.ticket, &hello) {
            Ok(()) => {}
            Err(ClientError::Capacity) | Err(ClientError::Io) => {
                if let Err(error) = queue_control(&mut session, hello) {
                    let _ = connector.close(ticket);
                    return Err(error);
                }
            }
            Err(error) => {
                let _ = session.connector.close(session.ticket);
                return Err(error);
            }
        }
        let frame = match prepare_frame(
            &session,
            session.phase,
            None,
            vec![open_projection(epoch)?],
            0,
            &self.limits,
        ) {
            Ok(frame) => frame,
            Err(error) => {
                let _ = connector.close(ticket);
                return Err(error);
            }
        };
        if let Err(error) = self
            .owner
            .open(ticket, &mut session.admission, &mut session.lifecycle)
        {
            let _ = connector.close(ticket);
            return Err(error);
        }
        install_frame(&mut session, frame);
        self.session = Some(session);
        Ok(epoch)
    }

    fn submit_input(
        &mut self,
        epoch: SessionEpoch,
        input: InputBatch,
    ) -> Result<InputReceipt, ClientError> {
        let session = self.session.as_mut().ok_or(ClientError::InvalidState)?;
        if session.epoch != epoch {
            return Err(ClientError::StaleEpoch);
        }
        if session.terminal.is_some() {
            return Err(ClientError::Disconnected);
        }
        // The landed admission path is state-checked: a mirror that has not
        // been admitted by a complete login rejects with `InvalidState`
        // before any sequence, queue or journal changes.
        let validated =
            InputTranslator::validate_batch(&input, session.mirror.mirror(), &session.limits)?;
        session.check_input_capacity(usize::from(validated.sequenced_count()))?;
        let control_count = session.outbound.len();
        let control_bytes: usize = session.outbound.iter().map(Vec::len).sum();
        let receipt = InputTranslator::commit_with_reserved(
            validated,
            &mut session.admission,
            control_count,
            control_bytes,
        )?;
        session
            .prediction
            .admit_through(session.admission.next_sequence() - 1)?;
        publication::observe_queues(session);
        Ok(receipt)
    }

    fn step(
        &mut self,
        epoch: SessionEpoch,
        work: ClientWorkBudget,
    ) -> Result<StepReport, ClientError> {
        let (terminal, processed) = {
            let session = self.session.as_mut().ok_or(ClientError::InvalidState)?;
            if session.epoch != epoch {
                return Err(ClientError::StaleEpoch);
            }
            if session.terminal.is_some() {
                // One terminal publication per session: the terminal step
                // already published it and released the transport.
                return Err(ClientError::Disconnected);
            }
            if usize::from(work.messages()) > session.limits.message_work()
                || usize::from(work.meshes()) > session.limits.mesh_work()
            {
                return Err(ClientError::Capacity);
            }
            // The monotonic deadlines are checked at step entry, before any
            // frame is processed: a hello or login answer that only arrives
            // after its deadline cannot extend the phase, exactly as a
            // blocking read under the same deadline would fail instead.
            // Each deadline covers its own phase from the instant that phase
            // began, and an admitted session has none.
            let now = self.clock.now();
            let mut terminal = session
                .pending_terminal
                .clone()
                .or_else(|| match session.phase {
                    SessionPhase::Connecting if now >= session.hello_deadline => {
                        Some(CloseReason::Timeout)
                    }
                    SessionPhase::Handshaking
                        if session
                            .login_deadline
                            .is_some_and(|deadline| now >= deadline) =>
                    {
                        Some(CloseReason::Timeout)
                    }
                    _ => None,
                });
            let mut processed = 0u16;
            if terminal.is_none() {
                // Retry the retained outbound head first; a still-refused
                // head stays queued for the next step.
                for _ in 0..work.messages() {
                    let control = session.outbound.front();
                    let frame = match control {
                        Some(frame) => frame.as_slice(),
                        None if session.phase == SessionPhase::Admitted => {
                            match session.admission.outbound_head_frame() {
                                Some(frame) => frame,
                                None => break,
                            }
                        }
                        None => break,
                    };
                    match session.connector.try_send(session.ticket, frame) {
                        Ok(()) => {
                            if control.is_some() {
                                session.outbound.pop_front();
                            } else {
                                session.admission.sent_head()?;
                            }
                        }
                        Err(ClientError::Capacity) | Err(ClientError::Io) => break,
                        Err(error) => {
                            terminal = Some(transport_close_reason(error)?);
                            break;
                        }
                    }
                }
                while terminal.is_none() && processed < work.messages() {
                    match session.connector.poll(session.ticket) {
                        // Connection-established and idle are both "no frame
                        // now": the bounded loop stops instead of spinning on
                        // a connector that never produces a frame.
                        TransportPoll::Connected | TransportPoll::Pending => break,
                        TransportPoll::Closed(error) => {
                            terminal = Some(transport_close_reason(error)?);
                            break;
                        }
                        TransportPoll::Frame(bytes) => {
                            processed += 1;
                            let now = self.clock.now();
                            handle_frame(session, &bytes, now, self.login_timeout, &mut terminal)?;
                            if terminal.is_some() {
                                break;
                            }
                        }
                    }
                }
            }
            (terminal, processed)
        };
        let mut processed_meshes = 0;
        match terminal {
            Some(reason) => self.terminate(reason)?,
            None => {
                let next = self
                    .session
                    .as_ref()
                    .expect("live session")
                    .frame_index
                    .checked_add(1)
                    .ok_or(ClientError::Capacity)?;
                match self.publish(next, work) {
                    Ok(processed) => processed_meshes = processed,
                    Err(error) => {
                        let reason = self
                            .session
                            .as_ref()
                            .and_then(|live| live.pending_terminal.clone());
                        if let Some(reason) = reason {
                            self.terminate(reason)?;
                        } else {
                            return Err(error);
                        }
                    }
                }
            }
        }
        let session = self.session.as_ref().expect("live session");
        StepReport::try_new(
            session.epoch,
            session.mirror.mirror().revision(),
            session.frame_index,
            processed,
            processed_meshes,
            session.admission.outbound_records(),
            session.mirror.observations().len(),
            session.preparation.pending_jobs(),
            session.terminal.clone(),
        )
    }

    fn snapshot(&self, epoch: SessionEpoch) -> Result<Arc<PresentationFrame>, ClientError> {
        let session = self.session.as_ref().ok_or(ClientError::InvalidState)?;
        if session.epoch != epoch {
            return Err(ClientError::StaleEpoch);
        }
        session.visible.clone().ok_or(ClientError::InvalidState)
    }

    fn prepared_resource(
        &self,
        key: &crate::preparation::PreparedResourceKey,
    ) -> Result<Arc<crate::preparation::PreparedGeometry>, ClientError> {
        LoginSession::prepared_resource(self, key)
    }
    fn reset(&mut self, epoch: SessionEpoch) -> Result<SessionEpoch, ClientError> {
        let session = self.session.as_mut().ok_or(ClientError::InvalidState)?;
        if session.epoch != epoch {
            return Err(ClientError::StaleEpoch);
        }
        if session.terminal.is_some() {
            return Err(ClientError::Disconnected);
        }
        self.owner.next_epoch()?;
        let next = session
            .frame_index
            .checked_add(1)
            .ok_or(ClientError::Capacity)?;
        let mut records = session.lifecycle.pending().to_vec();
        records.extend(reset_projection(epoch, session.mirror.mirror().revision())?);
        // The fixed facade returns the fresh epoch; the dying publication is
        // validated and consumed internally before a new generation opens.
        let dying = prepare_frame(session, session.phase, None, records, next, &self.limits)?;
        let owners = LifecycleInvalidation::try_new(
            session.mirror.publication_observations_mut(),
            &mut session.admission,
            &mut session.audio,
            &mut session.lifecycle,
        )?;
        self.owner.reset(
            epoch,
            session.connector.as_ref(),
            owners,
            &mut session.preparation,
        )?;
        session.outbound.clear();
        install_frame(session, dying);
        let endpoint = session.endpoint;
        let identity = session.identity.clone();
        self.session = None;
        self.connect(endpoint, identity)
    }

    fn close(&mut self) -> Result<(), ClientError> {
        let Some(session) = self.session.as_ref() else {
            return Ok(());
        };
        if session.terminal.is_some() {
            return Ok(());
        }
        self.terminate(
            session
                .pending_terminal
                .clone()
                .unwrap_or(CloseReason::LocalClose),
        )
    }
}
