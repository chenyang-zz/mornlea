use super::super::*;

impl PredictionReplay {
    /// Applies one complete authoritative player observation and replays the
    /// still-unconfirmed journal from it without cloning `self`.
    pub fn apply_world(
        &mut self,
        key: &ObservationKey,
        state: &PlayerState,
        world: &WorldConfirmed,
    ) -> Result<CorrectionWitness, ClientError> {
        if key.epoch() != self.epoch {
            return Err(ClientError::StaleEpoch);
        }
        if state.server_tick() <= self.last_server_tick {
            return CorrectionWitness::try_new(0, 0, false);
        }
        let last = state.last_input_sequence();
        if last > self.admitted_high_water {
            return Err(ClientError::InvalidInput);
        }
        let environment = BorrowedEnvironment::new(world, state.dimension());
        let motion = state.motion();
        let confirmed_state = PhysicsState {
            position: motion.position().get(),
            velocity: motion.velocity().get(),
            on_ground: motion.on_ground(),
        };
        let reset = self
            .confirmed
            .as_ref()
            .is_none_or(|previous| !previous.ready || previous.dimension != state.dimension())
            || state.reset();
        let confirmed_in_fluid = if !state.ready() || reset || confirmed_state.on_ground {
            false
        } else {
            environment.body_in_fluid(confirmed_state.position, state.locomotion().pose)?
        };
        let confirmed_fall_distance =
            if !state.ready() || reset || confirmed_state.on_ground || confirmed_in_fluid {
                0.0
            } else if let Some(ack_step) = self.pending.iter().find(|step| step.sequence == last)
                && (ack_step.post_position[0] - confirmed_state.position[0]).abs() < 1.0e-3
                && (ack_step.post_position[1] - confirmed_state.position[1]).abs() < 1.0e-3
                && (ack_step.post_position[2] - confirmed_state.position[2]).abs() < 1.0e-3
            {
                ack_step.post_fall_distance
            } else {
                self.confirmed.as_ref().map_or(0.0, |previous| {
                    domain::survival::advance_fall_distance(
                        previous.fall_distance,
                        confirmed_state.position[1] - previous.state.position[1],
                        false,
                        false,
                    )
                    .0
                })
            };
        let base = ConfirmedBase {
            mining_base: PredictedMining::from_confirmed(
                state.mining(),
                self.selected_slot,
                self.held,
                environment,
            ),
            revision: key.confirmed_revision(),
            dimension: state.dimension(),
            state: confirmed_state,
            locomotion: state.locomotion(),
            fall_distance: confirmed_fall_distance,
            look: state.look(),
            mining: state.mining(),
            hunger: state.survival().hunger(),
            health: state.survival().health(),
            ready: state.ready(),
        };
        if !state.ready() {
            let (next_mining, confirmed_target, predicted_target) =
                Self::compute_targets(&base, None, None, PredictedMining::Idle, environment, None)?;
            self.last_server_tick = state.server_tick();
            self.confirmed = Some(base);
            self.mining = next_mining;
            self.pending.clear();
            self.predicted = None;
            self.predicted_locomotion = None;
            self.predicted_fall_distance = None;
            self.correction = None;
            self.confirmed_target = confirmed_target;
            self.predicted_target = predicted_target;
            self.clear_snow();
            self.issued_high_water = last;
            self.last_acknowledged = self.last_acknowledged.max(last);
            return CorrectionWitness::try_new(0, 0, false);
        }
        let acknowledged = if reset {
            0
        } else {
            self.pending
                .iter()
                .filter(|step| step.sequence <= last)
                .count()
        };
        let remaining: &[PendingStep] = if reset {
            &[]
        } else {
            let first = self
                .pending
                .iter()
                .position(|step| step.sequence > last)
                .unwrap_or(self.pending.len());
            &self.pending[first..]
        };
        let outcome = Self::compute_replay(&base, remaining, environment)?;
        let reason = if reset {
            CorrectionReason::AuthoritativeReset
        } else {
            CorrectionReason::AcknowledgedReplay
        };
        let correction = Correction::try_new(last, reason)?;
        let replayed = remaining.len();
        self.last_server_tick = state.server_tick();
        if reset {
            self.pending.clear();
            self.clear_snow();
            self.issued_high_water = last;
            self.last_acknowledged = last;
        } else {
            self.pending.retain(|step| step.sequence > last);
            self.last_acknowledged = self.last_acknowledged.max(last);
            self.retain_snow_sources();
        }
        self.confirmed = Some(base);
        self.predicted = outcome.predicted;
        self.predicted_locomotion = outcome.predicted_locomotion;
        self.predicted_fall_distance = outcome.predicted_fall_distance;
        self.mining = outcome.mining;
        self.confirmed_target = outcome.confirmed_target;
        self.predicted_target = outcome.predicted_target;
        self.correction = Some(correction);
        CorrectionWitness::try_new(acknowledged, replayed, reset)
    }

    /// World changes recast targets at the current mirror revision without
    /// adopting a new authoritative player pose or correction base.
    pub(crate) fn refresh_world_targets(
        &mut self,
        world: &WorldConfirmed,
        dimension: Dimension,
        revision: ConfirmedRevision,
    ) -> Result<(), ClientError> {
        let Some(base) = self.confirmed.as_ref() else {
            self.confirmed_target = None;
            self.predicted_target = None;
            return Ok(());
        };
        if revision < base.revision {
            return Err(ClientError::InvalidInput);
        }
        let environment = BorrowedEnvironment::new(world, dimension);
        let (next_mining, confirmed_target, predicted_target) = Self::compute_targets(
            base,
            self.predicted,
            self.pending.last(),
            self.mining,
            environment,
            Some(revision),
        )?;
        self.mining = next_mining;
        self.confirmed_target = confirmed_target;
        self.predicted_target = predicted_target;
        Ok(())
    }

    /// Removes one rejected input's pending prediction and replays the remaining
    /// entries against the confirmed world without cloning `self`.
    pub fn reject_world(
        &mut self,
        sequence: u64,
        world: &WorldConfirmed,
        dimension: Dimension,
    ) -> Result<Option<RejectedPrediction>, ClientError> {
        let Some(remove_at) = self
            .pending
            .iter()
            .position(|step| step.sequence == sequence)
        else {
            return Ok(None);
        };
        let Some(base) = self.confirmed.as_ref() else {
            return Ok(None);
        };
        let environment = BorrowedEnvironment::new(world, dimension);
        let mut state = base.state;
        let mut locomotion = base.locomotion;
        let mut fall_distance = base.fall_distance;
        let mut mining = base.mining_base.reconcile_world(environment);
        let mut last_kept = None;
        for (idx, step) in self.pending.iter().enumerate() {
            if idx == remove_at {
                continue;
            }
            let (stepped, next_locomotion, next_fall_distance) = environment.step(
                StepInput {
                    state,
                    locomotion,
                    fall_distance,
                    hunger: base.hunger,
                    bow_drawing: step.bow_drawing && base.health > 0,
                },
                &step.control,
            )?;
            state = stepped.state;
            locomotion = next_locomotion;
            fall_distance = next_fall_distance;
            mining = mining
                .advance(
                    AdvanceInput {
                        active: step.mining_active && base.health > 0,
                        look: step.control.look(),
                        tool_slot: step.tool_slot,
                        held: step.held,
                        position: state.position,
                        pose: locomotion.pose,
                        on_ground: state.on_ground,
                        revision: base.revision,
                    },
                    environment,
                )?
                .retain_if_matching(step.mined);
            last_kept = Some(step);
        }
        let has_remaining = last_kept.is_some();
        let predicted = has_remaining.then_some(state);
        let predicted_locomotion = has_remaining.then_some(locomotion);
        let predicted_fall_distance = has_remaining.then_some(fall_distance);
        let confirmed_target = environment.target(base.state.position, base.look, base.revision)?;
        let predicted_target = match (predicted, last_kept) {
            (Some(pstate), Some(step)) => {
                environment.target(pstate.position, step.control.look(), base.revision)?
            }
            _ => None,
        };
        let correction = Correction::try_new(sequence, CorrectionReason::RejectedInput)?;
        let rejected = RejectedPrediction::try_new(self.epoch, sequence)?;
        self.pending.remove(remove_at);
        self.retain_snow_sources();
        self.predicted = predicted;
        self.predicted_locomotion = predicted_locomotion;
        self.predicted_fall_distance = predicted_fall_distance;
        self.mining = mining;
        self.confirmed_target = confirmed_target;
        self.predicted_target = predicted_target;
        self.correction = Some(correction);
        Ok(Some(rejected))
    }

    /// Opens a new epoch: every epoch-scoped owner is cleared.
    pub fn reset_epoch(&mut self, epoch: SessionEpoch) -> Result<(), ClientError> {
        self.epoch = epoch;
        self.confirmed = None;
        self.mining = PredictedMining::Idle;
        self.selected_slot = domain::HotbarSlot::new(0).expect("slot 0");
        self.held = 0;
        self.has_arrows = false;
        self.container_open = false;
        self.predicted = None;
        self.predicted_locomotion = None;
        self.predicted_fall_distance = None;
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
