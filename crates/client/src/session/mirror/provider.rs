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
        let epoch = self.mirror.epoch();
        let revision = self.mirror.revision();
        let world = self.mirror.world().clone();
        let actors = self.mirror.actors().clone();
        let inventory = self.mirror.inventory().clone();
        let world_ui = self.mirror.world_ui().clone();
        self.mirror = ConfirmedMirror::try_new(ConfirmedMirrorParts {
            epoch,
            revision,
            phase: SessionPhase::Admitted,
            world: Some(world),
            actors: Some(actors),
            inventory: Some(inventory),
            world_ui: Some(world_ui),
        })?;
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
        let key: ObservationKey = *staged.key();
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
        let event =
            Event::try_from(staged.packet().clone()).map_err(|_| ClientError::InvalidInput)?;
        if let Event::PlayerState(state) = &event
            && self
                .freshness
                .player_tick
                .is_some_and(|tick| state.server_tick() <= tick)
        {
            return Ok(self.mirror.revision());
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
        let revision = ConfirmedRevision::new(next);
        let mut world = self.mirror.world().clone();
        let mut actors = self.mirror.actors().clone();
        let mut inventory = self.mirror.inventory().clone();
        let mut world_ui = self.mirror.world_ui().clone();
        let mut resolved: Vec<ResolvedActor> = Vec::new();
        stage_event(
            &event,
            revision,
            &self.limits,
            StagedMirror {
                world: &mut world,
                actors: &mut actors,
                inventory: &mut inventory,
                world_ui: &mut world_ui,
                resolved: &mut resolved,
            },
        )?;
        check_actor_capacity(&actors, &self.limits)?;
        let mut freshness = self.freshness.clone();
        let suppressed = freshness.stage(&event, &actors, &mut resolved)?;
        if actor_state_len(&event).is_some_and(|len| suppressed.len() == len) {
            return Ok(self.mirror.revision());
        }
        let mut committed = AcceptedObservation::try_new(
            key,
            source_tick(&event),
            staged.packet().clone(),
            resolved.into_boxed_slice().into_vec(),
        )?;
        committed.suppress_actor_records(suppressed);
        let mut observations = self.observations.clone();
        observations.push(committed);
        if observation_queue_bytes(&observations)? > self.limits.inbound_bytes() {
            return Err(ClientError::Capacity);
        }
        self.mirror = ConfirmedMirror::try_new(ConfirmedMirrorParts {
            epoch: self.mirror.epoch(),
            revision,
            phase: *self.mirror.phase(),
            world: Some(world),
            actors: Some(actors),
            inventory: Some(inventory),
            world_ui: Some(world_ui),
        })?;
        self.observations = observations;
        self.freshness = freshness;
        Ok(revision)
    }
}
