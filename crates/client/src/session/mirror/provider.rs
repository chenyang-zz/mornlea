use super::*;

impl MirrorProvider {
    pub fn new(epoch: SessionEpoch, limits: ClientLimits) -> Result<Self, ClientError> {
        Self::from_parts(ConfirmedMirrorParts::pending(epoch), limits)
    }

    pub fn from_parts(
        parts: ConfirmedMirrorParts,
        limits: ClientLimits,
    ) -> Result<Self, ClientError> {
        let mirror = ConfirmedMirror::try_new(parts)?;
        check_actor_capacity(mirror.actors(), &limits)?;
        Ok(Self {
            mirror,
            observations: Vec::new(),
            limits,
            freshness: SourceFreshness::default(),
        })
    }

    /// Admits the mirror: the session phase a pending mirror carries until
    /// the login exchange completes. Admission precedes every observation,
    /// so it may only leave the disconnected phase.
    pub fn admit(&mut self) -> Result<(), ClientError> {
        if *self.mirror.phase() != SessionPhase::Disconnected {
            return Err(ClientError::InvalidState);
        }
        self.mirror.set_phase(SessionPhase::Admitted);
        Ok(())
    }

    pub fn mirror(&self) -> &ConfirmedMirror {
        &self.mirror
    }

    pub fn observations(&self) -> &[AcceptedObservation] {
        &self.observations
    }

    pub(crate) fn publication_observations_mut(&mut self) -> &mut Vec<AcceptedObservation> {
        &mut self.observations
    }

    /// Actual retained decoded storage, including spare queue backing.
    /// Consumption releases packet allocations while spare backing stays charged.
    pub fn held_observation_bytes(&self) -> Result<usize, ClientError> {
        observation_queue_bytes(&self.observations)
    }

    /// Consumes the observation prefix one successful publication has
    /// projected.
    pub fn consume(&mut self, consumed: &PublicationConsumption) -> Result<(), ClientError> {
        let count = consumed.observations();
        if count > self.observations.len() {
            return Err(ClientError::InvalidInput);
        }
        self.observations.drain(..count);
        Ok(())
    }

    /// Commits one complete accepted observation and returns its revision.
    /// Stale player facts and wholly stale lenient actor states return the
    /// current revision without queuing an observation. Strict actor batches
    /// reject any stale member; mixed lenient batches retain original ordinals.
    pub fn commit(
        &mut self,
        staged: &AcceptedObservation,
    ) -> Result<ConfirmedRevision, ClientError> {
        let key = *staged.key();
        let event = self.validate_commit_header(key, staged)?;
        let Some(event) = event else {
            return Ok(self.mirror.revision());
        };
        self.commit_validated(key, event, staged.packet().clone())
    }

    pub(crate) fn commit_owned(
        &mut self,
        staged: AcceptedObservation,
    ) -> Result<ConfirmedRevision, ClientError> {
        let key = *staged.key();
        let event = self.validate_commit_header(key, &staged)?;
        let Some(event) = event else {
            return Ok(self.mirror.revision());
        };
        self.commit_validated(key, event, staged.into_packet())
    }

    fn validate_commit_header(
        &self,
        key: ObservationKey,
        staged: &AcceptedObservation,
    ) -> Result<Option<std::sync::Arc<Event>>, ClientError> {
        if key.epoch() != self.mirror.epoch() {
            return Err(ClientError::StaleEpoch);
        }
        if *self.mirror.phase() != SessionPhase::Admitted {
            return Err(ClientError::InvalidState);
        }
        let next = self
            .mirror
            .revision()
            .get()
            .checked_add(1)
            .ok_or(ClientError::Capacity)?;
        if key.confirmed_revision().get() != next {
            return Err(ClientError::InvalidInput);
        }
        let event = staged.event_arc()?;
        if let Event::PlayerState(state) = event.as_ref()
            && self
                .freshness
                .player_tick
                .is_some_and(|tick| state.server_tick() <= tick)
        {
            return Ok(None);
        }
        if self
            .observations
            .len()
            .checked_add(1)
            .ok_or(ClientError::Capacity)?
            > self.limits.inbound_observations()
        {
            return Err(ClientError::Capacity);
        }
        Ok(Some(event))
    }

    fn commit_validated(
        &mut self,
        key: ObservationKey,
        event: std::sync::Arc<Event>,
        packet: protocol::ServerPacket,
    ) -> Result<ConfirmedRevision, ClientError> {
        let revision = ConfirmedRevision::new(key.confirmed_revision().get());
        if is_world_event(&event) {
            let committed = AcceptedObservation::with_event(
                key,
                None,
                packet,
                std::sync::Arc::clone(&event),
                Vec::new(),
            );
            let plan =
                plan_observation_push(&self.observations, &committed, self.limits.inbound_bytes())?;
            apply_world_event(&event, self.mirror.world_mut(), &self.limits)?;
            apply_observation_push(&mut self.observations, plan, committed)?;
            self.mirror.advance_revision(revision);
            return Ok(revision);
        }

        let mut resolved: Vec<ResolvedActor> = Vec::new();
        let staged_actors =
            stage_actor_event(&event, self.mirror.actors(), &self.limits, &mut resolved)?;
        let staged_inventory = stage_inventory_event(&event, self.mirror.inventory(), revision)?;
        let staged_world_ui = stage_world_ui_event(&event, self.mirror.world_ui())?;

        let mut staged_freshness = None;
        let mut suppressed = Vec::new();
        if touches_actor_freshness(&event) {
            let mut freshness = self.freshness.clone();
            let active_actors = staged_actors.as_ref().unwrap_or(self.mirror.actors());
            suppressed = freshness.stage(&event, active_actors, &mut resolved)?;
            if actor_state_len(&event).is_some_and(|len| suppressed.len() == len) {
                return Ok(self.mirror.revision());
            }
            staged_freshness = Some(freshness);
        }

        let mut committed = AcceptedObservation::with_event(
            key,
            source_tick(&event),
            packet,
            std::sync::Arc::clone(&event),
            resolved.into_boxed_slice().into_vec(),
        );
        committed.suppress_actor_records(suppressed);
        let plan =
            plan_observation_push(&self.observations, &committed, self.limits.inbound_bytes())?;
        apply_observation_push(&mut self.observations, plan, committed)?;

        if let Some(actors) = staged_actors {
            self.mirror.replace_actors(actors);
        }
        if let Some(inventory) = staged_inventory {
            self.mirror.replace_inventory(inventory);
        }
        if let Some(world_ui) = staged_world_ui {
            self.mirror.replace_world_ui(world_ui);
        }
        if let Some(freshness) = staged_freshness {
            self.freshness = freshness;
        } else if let Event::PlayerState(state) = event.as_ref() {
            self.freshness.player_tick = Some(state.server_tick());
        }
        self.mirror.advance_revision(revision);
        Ok(revision)
    }
}
