use super::*;

impl LoginSession {
    /// Resolves only the live owning epoch; reset cannot resurrect an old geometry.
    pub fn prepared_resource(
        &self,
        key: &crate::preparation::PreparedResourceKey,
    ) -> Result<Arc<crate::preparation::PreparedGeometry>, ClientError> {
        let session = self.session.as_ref().ok_or(ClientError::InvalidInput)?;
        if key.epoch() != session.epoch {
            return Err(ClientError::StaleEpoch);
        }
        session.preparation.prepared_resource(key)
    }

    pub fn crosshair_target(
        &self,
        epoch: SessionEpoch,
        look: domain::LookAngles,
    ) -> Result<crate::prediction::CrosshairTarget, ClientError> {
        let session = self.session.as_ref().ok_or(ClientError::InvalidState)?;
        if session.epoch != epoch {
            return Err(ClientError::StaleEpoch);
        }
        let Some((eye, dimension)) = session.prediction.current_eye_and_dimension() else {
            return Ok(crate::prediction::CrosshairTarget::default());
        };
        Ok(crate::prediction::query_crosshair_target(
            session.mirror.mirror().world(),
            dimension,
            eye,
            look,
        ))
    }

    pub fn camera_pullback(
        &self,
        epoch: SessionEpoch,
        eye: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Result<f32, ClientError> {
        let session = self.session.as_ref().ok_or(ClientError::InvalidState)?;
        if session.epoch != epoch {
            return Err(ClientError::StaleEpoch);
        }
        let Some((_, dimension)) = session.prediction.current_eye_and_dimension() else {
            return Ok(max_distance.max(0.0));
        };
        Ok(crate::prediction::query_camera_pullback(
            session.mirror.mirror().world(),
            dimension,
            eye,
            direction,
            max_distance,
        ))
    }

    pub fn new(config: ClientConfig) -> Result<Self, ClientError> {
        Ok(Self {
            parallel_near: false,
            limits: *config.limits(),
            login_timeout: config.login_timeout(),
            clock: Arc::clone(config.clock()),
            connectors: Arc::clone(config.connectors()),
            tcp: Arc::new(TcpConnector::new(
                NonZeroU64::MAX,
                *config.limits(),
                config.hello_timeout(),
            )?),
            owner: LifecycleOwner::try_new(*config.limits())?,
            session: None,
        })
    }

    pub(super) fn build_live_session(
        &self,
        endpoint: Endpoint,
        identity: ClientIdentity,
        connector: Arc<dyn Connector>,
        ticket: TransportTicket,
        epoch: SessionEpoch,
    ) -> Result<LiveSession, ClientError> {
        let codec = ProtocolCodec::new().map_err(|_| ClientError::Internal)?;
        let mirror = MirrorProvider::new(epoch, self.limits)?;
        let admission = InputAdmissionState::try_new(epoch, self.limits)?;
        let lifecycle = LifecycleProjectionState::try_new(epoch.get())?;
        let now = self.clock.now();
        Ok(LiveSession {
            epoch,
            phase: SessionPhase::Connecting,
            endpoint,
            identity,
            connector,
            ticket,
            login_deadline: now + self.login_timeout,
            outbound: VecDeque::new(),
            codec,
            mirror,
            prediction: PredictionReplay::try_new(epoch, self.limits)?,
            player_source: None,
            effects_cursor: 0,
            world_seed: None,
            world_preset: domain::WorldPreset::Default,
            admission,
            confirmations: Vec::new(),
            limits: self.limits,
            lifecycle,
            player_id: None,
            terminal: None,
            pending_terminal: None,
            audio: AudioProjectionState::try_new()?,
            preparation: PreparationQueue::new(self.limits).parallel_near(self.parallel_near),
            near: NearScheduler::new(epoch, self.limits),
            terrain: TerrainPublisher::try_new()?,
            registry: crate::runtime_data::mesh_registry()?,
            far: None,
            terrain_generation: 0,
            visible: None,
            frame_index: 0,
            queue_high_water: crate::presentation::QueueCounters::default(),
            rejected_inbound: 0,
        })
    }

    pub(super) fn publish(
        &mut self,
        next_index: u64,
        work: ClientWorkBudget,
    ) -> Result<u16, ClientError> {
        let session = self.session.as_mut().ok_or(ClientError::InvalidState)?;
        publication::observe_queues(session);
        if let Err(error) = session.advance_sources() {
            session.pending_terminal = Some(if error == ClientError::Capacity {
                CloseReason::Capacity
            } else {
                CloseReason::Internal
            });
            return Err(error);
        }
        let player = session.player_projection()?;
        let ready = session.player_source.is_some_and(|(_, _, ready)| ready);
        if let Some((_, dimension, _)) = session.player_source
            && (ready || session.far.is_some())
        {
            session.select_terrain(dimension, work.far_terrain())?;
        }
        let position = player
            .predicted_pose()
            .unwrap_or(player.confirmed_pose())
            .position();
        let center = ChunkPos::new(
            (position[0].floor() as i32).div_euclid(16),
            (position[2].floor() as i32).div_euclid(16),
        );
        let admissions = if self.parallel_near {
            let limit = usize::from(work.meshes());
            let room = (2 * limit).saturating_sub(session.preparation.pending_jobs());
            ClientWorkBudget::try_new(work.messages(), limit.min(room) as u16)?
                .with_far_terrain(work.far_terrain())
        } else {
            work
        };
        let near_jobs = if ready {
            session.near.dispatch(
                crate::preparation::near::NearDispatch {
                    world: session.mirror.mirror().world(),
                    dimension: session.player_source.expect("authority").1,
                    center,
                    predicted_break: match player.mining_feedback() {
                        MiningFeedback::Broken { target } => Some(target),
                        _ => None,
                    },
                    registry: &session.registry,
                    budget: admissions,
                },
                &mut session.terrain,
                &mut session.preparation,
            )?
        } else {
            0
        };
        publication::observe_queues(session);
        let diagnostics = publication::diagnostics(session)?;
        let view = ProjectionView::try_new(ProjectionViewParts {
            mirror: session.mirror.mirror(),
            observations: session.mirror.observations(),
            input: session.admission.projection(),
            player: &player,
            audio: &session.audio,
            lifecycle: &session.lifecycle,
            diagnostics: &diagnostics,
            frame_epoch: session.epoch,
            frame_revision: session.mirror.mirror().revision(),
            frame_index: next_index,
            limits: &session.limits,
        })?;
        let far_jobs = if !ready {
            0
        } else {
            let remaining = admissions
                .meshes()
                .saturating_sub(u16::try_from(near_jobs).map_err(|_| ClientError::Internal)?);
            if near_jobs == 0 {
                remaining.min(2)
            } else if near_jobs < usize::from(admissions.meshes()) / 2 {
                remaining.min(1)
            } else {
                0
            }
        };
        let proposal = if let Some((selection, params)) = session.far.as_mut() {
            Some(session.terrain.prepare_with_dispatch_limit(
                &view,
                &mut session.preparation,
                selection,
                crate::presentation::family_terrain::TerrainPrepareRequest {
                    center,
                    params,
                    budget: work,
                    far_jobs,
                },
            )?)
        } else {
            None
        };
        let processed_meshes = proposal
            .as_ref()
            .map_or(0, |proposal| proposal.processed_meshes());
        let built = publication::complete(
            &view,
            publication::FrameInputs {
                phase: session.phase,
                player_id: session.player_id,
                terminal: session.terminal.clone(),
                terrain: proposal
                    .as_ref()
                    .map_or_else(Vec::new, |proposal| proposal.records().to_vec()),
                lifecycle: session.lifecycle.pending().to_vec(),
                emit_player: session.player_source.is_some(),
                confirmations: &session.confirmations,
            },
        )?;
        let consumption = PublicationConsumption::try_new(
            session.mirror.observations().len(),
            session.admission.projection().admitted().len()
                + session.admission.projection().rejected().len(),
            session.admission.pending_local_cues().len(),
            session.lifecycle.pending().len(),
        )?;
        let snow_count = player.predicted_snow_cues().len();
        let visible = session.visible.as_mut().ok_or(ClientError::InvalidState)?;
        let mut owners = PublicationOwners::try_new(
            visible,
            session.mirror.publication_observations_mut(),
            session.admission.publication_input(),
            &mut session.audio,
            &mut session.lifecycle,
        )?;
        let reservation = prepare_publication(
            &owners,
            built.frame,
            built.audio,
            consumption,
            &session.limits,
        )?;
        let frame = commit_publication(&mut owners, reservation);
        session.frame_index = frame.frame_index();
        session.effects_cursor = 0;
        session.confirmations.clear();
        if let Some(proposal) = proposal {
            session.terrain.commit(&mut session.preparation, proposal);
        }
        session
            .prediction
            .consume_snow_cues(snow_count)
            .expect("prevalidated cue prefix");
        publication::observe_queues(session);
        Ok(processed_meshes)
    }

    pub(super) fn terminate(&mut self, reason: CloseReason) -> Result<(), ClientError> {
        let session = self.session.as_mut().ok_or(ClientError::InvalidState)?;
        session.pending_terminal = Some(reason.clone());
        let next = session
            .frame_index
            .checked_add(1)
            .ok_or(ClientError::Capacity)?;
        let mut records = session.lifecycle.pending().to_vec();
        records.extend(close_projection(
            session.epoch,
            session.mirror.mirror().revision(),
        )?);
        let frame = prepare_frame(
            session,
            SessionPhase::Closing,
            Some(reason.clone()),
            records,
            next,
            &self.limits,
        )?;
        let owners = LifecycleInvalidation::try_new(
            session.mirror.publication_observations_mut(),
            &mut session.admission,
            &mut session.audio,
            &mut session.lifecycle,
        )?;
        self.owner.terminate(
            session.epoch,
            reason.clone(),
            session.connector.as_ref(),
            owners,
            &mut session.preparation,
        )?;
        session.outbound.clear();
        session.confirmations.clear();
        session.phase = SessionPhase::Closing;
        session.terminal = Some(reason);
        session.pending_terminal = None;
        install_frame(session, frame);
        Ok(())
    }
}
