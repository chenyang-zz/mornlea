use super::*;

impl MirrorProvider {
    /// Builds the pending mirror owner for one epoch: revision zero, no
    /// confirmed stores, disconnected until the login provider admits the
    /// session.
    pub fn new(epoch: SessionEpoch, limits: ClientLimits) -> Result<Self, ClientError> {
        Self::from_parts(ConfirmedMirrorParts::pending(epoch), limits)
    }

    /// Adopts an already-validated mirror. The controller uses this to carry
    /// confirmed state across an owner handover; the next commit continues
    /// from the adopted revision exactly.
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

    /// The current confirmed mirror: the read-only projection input every
    /// family provider borrows.
    pub fn mirror(&self) -> &ConfirmedMirror {
        &self.mirror
    }

    /// The committed observations no publication has consumed yet, in actual
    /// source order.
    pub fn observations(&self) -> &[AcceptedObservation] {
        &self.observations
    }

    /// Lends retained observations only to the exclusive serial publication transaction.
    pub(crate) fn publication_observations_mut(&mut self) -> &mut Vec<AcceptedObservation> {
        &mut self.observations
    }

    /// Actual retained decoded storage, including spare queue backing.
    /// Consumption releases packet allocations while spare backing stays charged.
    pub fn held_observation_bytes(&self) -> Result<usize, ClientError> {
        observation_queue_bytes(&self.observations)
    }

    /// Consumes the observation prefix one successful publication has
    /// projected. The other consumption counts belong to their own owners;
    /// only the observation cursor is read here, and an over-long cursor is
    /// an invalid input that consumes nothing.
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
    ///
    /// The staged key supplies the epoch, the expected next revision and the
    /// retained ordinal; the staged tick and resolution entries are
    /// re-derived here, because this owner — not the structural stager — is
    /// responsible for them. Every failure class leaves the mirror, the
    /// revision and the observation queue exactly as they were.
    pub fn commit(
        &mut self,
        staged: &AcceptedObservation,
    ) -> Result<ConfirmedRevision, ClientError> {
        let key: ObservationKey = *staged.key();
        if key.epoch() != self.mirror.epoch() {
            // An observation from another epoch never enters this mirror,
            // however valid its packet is; old epochs never resurrect.
            return Err(ClientError::StaleEpoch);
        }
        if *self.mirror.phase() != SessionPhase::Admitted {
            // Nothing is confirmed before the login exchange completes.
            return Err(ClientError::InvalidState);
        }
        let next = self
            .mirror
            .revision()
            .get()
            .checked_add(1)
            .ok_or(ClientError::Capacity)?;
        if key.confirmed_revision().get() != next {
            // A duplicate, backward or ahead-of-sequence staged key is a
            // malformed observation identity, never a partial commit.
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
        // Count refusal precedes store cloning; stale player facts need no queue slot.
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
            &mut world,
            &mut actors,
            &mut inventory,
            &mut world_ui,
            &mut resolved,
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
            // Normalization makes the private resolved capacity equal its
            // borrowed slice length, so retained accounting needs no hidden getter.
            resolved.into_boxed_slice().into_vec(),
        )?;
        committed.suppress_actor_records(suppressed);
        // Copying the bounded prior queue stages one complete addition while
        // preserving its allocation and mirror state on every refusal.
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
