use super::super::*;

impl PredictionReplay {
    /// Applies one complete authoritative player observation and replays the
    /// still-unconfirmed journal from it.
    ///
    /// A foreign epoch rejects with `StaleEpoch` before anything changes. An
    /// observation at or below the latest seen server tick is a no-op: the
    /// acknowledgement already happened exactly once and a stale tick never
    /// rolls state back. An acknowledgement naming input this epoch never
    /// issued rejects as malformed. A reset observation — or the first ready
    /// one — clears the journal and re-begins at the authority instead of
    /// acknowledging; a not-ready one clears every prediction and leaves
    /// nothing attributable until the next ready observation. Otherwise the
    /// acknowledged prefix leaves the journal, the confirmed base is adopted,
    /// and every remaining entry replays in sequence order from that base
    /// through the frozen kernel.
    pub fn apply_confirmed(
        &mut self,
        key: &ObservationKey,
        state: &PlayerState,
        environment: &StepEnvironment<'_>,
    ) -> Result<CorrectionWitness, ClientError> {
        // Replay and ray validation must succeed before replacing the live owner.
        let mut candidate = self.clone();
        let witness = candidate.apply_confirmed_candidate(
            key,
            state,
            BorrowedEnvironment::Grid(*environment),
        )?;
        *self = candidate;
        Ok(witness)
    }

    /// Corrections read the authority's actual dimension, including Depths.
    pub(crate) fn apply_world(
        &mut self,
        key: &ObservationKey,
        state: &PlayerState,
        world: &WorldConfirmed,
    ) -> Result<CorrectionWitness, ClientError> {
        let mut candidate = self.clone();
        let witness = candidate.apply_confirmed_candidate(
            key,
            state,
            BorrowedEnvironment::World(world, state.dimension()),
        )?;
        *self = candidate;
        Ok(witness)
    }

    /// World changes recast targets at the current mirror revision without
    /// adopting a new authoritative player pose or correction base.
    pub(crate) fn refresh_world_targets(
        &mut self,
        world: &WorldConfirmed,
        dimension: Dimension,
        revision: ConfirmedRevision,
    ) -> Result<(), ClientError> {
        if self
            .confirmed
            .as_ref()
            .is_some_and(|base| revision < base.revision)
        {
            return Err(ClientError::InvalidInput);
        }
        let mut candidate = self.clone();
        candidate
            .refresh_ray_targets(BorrowedEnvironment::World(world, dimension), Some(revision))?;
        *self = candidate;
        Ok(())
    }

    fn apply_confirmed_candidate(
        &mut self,
        key: &ObservationKey,
        state: &PlayerState,
        environment: BorrowedEnvironment<'_>,
    ) -> Result<CorrectionWitness, ClientError> {
        if key.epoch() != self.epoch {
            return Err(ClientError::StaleEpoch);
        }
        if state.server_tick() <= self.last_server_tick {
            // The duplicate-acknowledgement no-op: the same observation is
            // old news, never a second acknowledgement or a rollback.
            return CorrectionWitness::try_new(0, 0, false);
        }
        if matches!(environment, BorrowedEnvironment::Grid(_))
            && state.dimension() != Dimension::OVERWORLD
        {
            return Err(ClientError::InvalidInput);
        }
        let last = state.last_input_sequence();
        if last > self.admitted_high_water {
            // The authority may not confirm input this epoch never issued.
            return Err(ClientError::InvalidInput);
        }
        let motion = state.motion();
        let confirmed_state = PhysicsState {
            position: motion.position().get(),
            velocity: motion.velocity().get(),
            on_ground: motion.on_ground(),
        };
        let base = ConfirmedBase {
            swing: Swing::confirmed(state.mining(), self.held, environment),
            revision: key.confirmed_revision(),
            dimension: state.dimension(),
            state: confirmed_state,
            look: state.look(),
            mining: state.mining(),
            hunger: state.survival().hunger(),
            ready: state.ready(),
        };
        self.last_server_tick = state.server_tick();
        if !state.ready() {
            // A not-ready authority clears every prediction and publishes no
            // correction: nothing is attributable until readiness returns.
            self.confirmed = Some(base);
            self.swing = None;
            self.pending.clear();
            self.predicted = None;
            self.correction = None;
            self.clear_snow();
            self.issued_high_water = last;
            self.last_acknowledged = self.last_acknowledged.max(last);
            self.refresh_ray_targets(environment, None)?;
            return CorrectionWitness::try_new(0, 0, false);
        }
        let reset = self
            .confirmed
            .as_ref()
            .is_none_or(|previous| !previous.ready || previous.dimension != state.dimension())
            || state.reset();
        let acknowledged = if reset {
            0
        } else {
            self.pending
                .iter()
                .filter(|step| step.sequence <= last)
                .count()
        };
        if reset {
            // A reset restarts the epoch's sequence accounting at the
            // authority's own acknowledgement floor, exactly as the accepted
            // predictor's begin does.
            self.pending.clear();
            self.clear_snow();
            self.issued_high_water = last;
            self.last_acknowledged = last;
        } else {
            self.pending.retain(|step| step.sequence > last);
            self.last_acknowledged = self.last_acknowledged.max(last);
        }
        self.retain_snow_sources();
        self.confirmed = Some(base);
        self.replay(environment)?;
        self.correction = Some(Correction::try_new(
            last,
            if reset {
                CorrectionReason::AuthoritativeReset
            } else {
                CorrectionReason::AcknowledgedReplay
            },
        )?);
        CorrectionWitness::try_new(acknowledged, self.pending.len(), reset)
    }

    /// Removes one rejected input's pending prediction, publishes its cue
    /// attribution key and replays the remaining entries from the latest
    /// confirmed state in sequence order. A sequence with no pending
    /// prediction has nothing to remove and changes nothing.
    pub fn reject(
        &mut self,
        sequence: u64,
        environment: &StepEnvironment<'_>,
    ) -> Result<Option<RejectedPrediction>, ClientError> {
        // Replay and ray validation must succeed before replacing the live owner.
        let mut candidate = self.clone();
        let witness =
            candidate.reject_candidate(sequence, BorrowedEnvironment::Grid(*environment))?;
        *self = candidate;
        Ok(witness)
    }

    /// Replays remaining inputs against the confirmed world.
    pub(crate) fn reject_world(
        &mut self,
        sequence: u64,
        world: &WorldConfirmed,
        dimension: Dimension,
    ) -> Result<Option<RejectedPrediction>, ClientError> {
        let mut candidate = self.clone();
        let witness =
            candidate.reject_candidate(sequence, BorrowedEnvironment::World(world, dimension))?;
        *self = candidate;
        Ok(witness)
    }

    fn reject_candidate(
        &mut self,
        sequence: u64,
        environment: BorrowedEnvironment<'_>,
    ) -> Result<Option<RejectedPrediction>, ClientError> {
        if self.pending.iter().all(|step| step.sequence != sequence) {
            return Ok(None);
        }
        self.pending.retain(|step| step.sequence != sequence);
        self.retain_snow_sources();
        self.replay(environment)?;
        self.correction = Some(Correction::try_new(
            sequence,
            CorrectionReason::RejectedInput,
        )?);
        RejectedPrediction::try_new(self.epoch, sequence).map(Some)
    }

    /// Opens a new epoch: every epoch-scoped owner — journal, sequence
    /// accounting, confirmed base, predicted pose, correction, tick gate and
    /// both recorded ray targets — is cleared, so neither an old correction
    /// nor an old sequence can affect the new epoch.
    pub fn reset_epoch(&mut self, epoch: SessionEpoch) -> Result<(), ClientError> {
        self.epoch = epoch;
        self.confirmed = None;
        self.swing = None;
        self.held = 0;
        self.predicted = None;
        self.pending.clear();
        self.issued_high_water = 0;
        self.admitted_high_water = 0;
        self.last_acknowledged = 0;
        self.last_server_tick = 0;
        self.correction = None;
        self.frame_steps = 0;
        self.confirmed_target = None;
        self.predicted_target = None;
        self.clear_snow();
        Ok(())
    }

    fn clear_snow(&mut self) {
        self.snow_stride = SnowStride::default();
        self.snow_cues.clear();
        self.snow_sampled = false;
    }

    fn retain_snow_sources(&mut self) {
        self.snow_cues
            .retain(|sequence| self.pending.iter().any(|step| step.sequence == *sequence));
    }
}
