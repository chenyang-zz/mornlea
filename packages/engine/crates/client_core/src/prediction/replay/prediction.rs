use super::super::*;

impl PredictionReplay {
    /// Publishes the empty owner for one epoch under the frozen limits. The
    /// sequence space starts empty: nothing is issued or acknowledged until
    /// the first authority begins prediction.
    pub fn try_new(epoch: SessionEpoch, limits: ClientLimits) -> Result<Self, ClientError> {
        Ok(Self {
            epoch,
            limits,
            confirmed: None,
            predicted: None,
            pending: Vec::new(),
            held: 0,
            swing: None,
            issued_high_water: 0,
            admitted_high_water: 0,
            last_acknowledged: 0,
            last_server_tick: 0,
            correction: None,
            frame_steps: 0,
            confirmed_target: None,
            predicted_target: None,
            snow_stride: SnowStride::default(),
            snow_cues: Vec::new(),
            snow_sampled: false,
        })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    /// The highest input sequence this epoch has acknowledged. Everything at
    /// or below it left the journal through confirmation, not rejection.
    pub fn last_acknowledged_sequence(&self) -> u64 {
        self.last_acknowledged
    }

    /// The source mining state of the latest confirmed authority. It is a
    /// purely authoritative value this owner mirrors and never reconstructs
    /// from elapsed local time.
    pub fn source_mining(&self) -> Option<MiningState> {
        self.confirmed.as_ref().map(|base| base.mining)
    }

    /// The recorded target of the confirmed pose's look ray at the latest
    /// step-time derivation. Unlike the projection field, this reads even
    /// while no confirmed base exists, so an emptied owner reports its
    /// emptiness directly.
    pub fn confirmed_target(&self) -> Option<RayTarget> {
        self.confirmed_target
    }

    /// The recorded target of the predicted pose's own look ray at the
    /// latest step-time derivation, readable the same way.
    pub fn predicted_target(&self) -> Option<RayTarget> {
        self.predicted_target
    }

    pub(crate) fn select_item(&mut self, held: u16) {
        self.held = held;
    }

    /// The immutable projection input for the `player-view` family: the
    /// checked confirmed pose beside the explicitly attributed predicted
    /// pose, the retained correction, the finite look ray, the movement
    /// intent and the journal of still-pending predictions. Before the first
    /// confirmed authority nothing can be projected.
    pub fn projection(&self) -> Result<PlayerProjectionState, ClientError> {
        let base = self.confirmed.as_ref().ok_or(ClientError::InvalidState)?;
        let confirmed_pose = Pose::try_new(
            base.state.position.map(f64::from),
            f64::from(base.look.yaw()),
            f64::from(base.look.pitch()),
        )?;
        let last_control = self.pending.last().map(|step| step.control);
        // The predicted pose exists only while unconfirmed steps are
        // attributed; a correction that acknowledges everything relabels
        // nothing and leaves the confirmed pose alone.
        let predicted_pose = match (self.predicted, last_control) {
            (Some(state), Some(control)) => Some(Pose::try_new(
                state.position.map(f64::from),
                f64::from(control.look().yaw()),
                f64::from(control.look().pitch()),
            )?),
            _ => None,
        };
        let journal = self
            .pending
            .iter()
            .map(|step| JournalEntry::try_new(self.epoch, step.sequence, false))
            .collect::<Result<Vec<_>, _>>()?;
        let position = self
            .predicted
            .map(|state| state.position)
            .unwrap_or(base.state.position)
            .map(f64::from);
        let look = last_control
            .map(|control| control.look())
            .unwrap_or(base.look);
        let look_ray = FiniteRay::try_new(position, look, FiniteRay::MAX_REACH)?;
        let on_ground = self
            .predicted
            .map(|state| state.on_ground)
            .unwrap_or(base.state.on_ground);
        let movement = MovementIntent::try_new(last_control, on_ground)?;
        let mut projection = PlayerProjectionState::try_new(
            self.epoch,
            base.revision,
            confirmed_pose,
            predicted_pose,
            journal,
            self.correction,
            Some(look_ray),
            movement,
        )?
        // The persisted source mining of the confirmed base rides beside the
        // poses so the projection input role carries it; the owner-level
        // accessor reports the same value.
        .with_mining(base.mining)
        .with_world_dimension(base.dimension)
        // The step-time recorded ray targets ride beside their poses. The
        // re-derivation happened inside the step or replay that borrowed the
        // grid; reporting here is pure, so a repeated projection is equal.
        .with_confirmed_target(self.confirmed_target)
        .with_predicted_target(self.predicted_target)
        .with_predicted_snow_cues(self.snow_cues.clone())?;
        projection.mining_feedback = self.swing.map_or(MiningFeedback::Idle, Swing::feedback);
        Ok(projection)
    }

    /// Opens the next rendered frame's step budget. The per-frame ceiling
    /// exists so one long frame cannot journal an unbounded burst of steps;
    /// the ceiling-plus-one step rejects typed until this runs.
    pub fn begin_frame(&mut self) {
        self.frame_steps = 0;
        self.snow_sampled = false;
    }

    /// Samples snow feedback after the final physics step of a rendered frame.
    pub fn observe_snow_step(&mut self, foot_block: Option<u16>) -> Result<(), ClientError> {
        if self.snow_sampled {
            return Ok(());
        }
        let Some(base) = self.confirmed.as_ref().filter(|base| base.ready) else {
            self.snow_sampled = true;
            return Ok(());
        };
        let mut stride = self.snow_stride;
        let sounds = stride.observe(self.predicted.unwrap_or(base.state), foot_block);
        let sequence = self.pending.last().map(|step| step.sequence);
        let cue = sequence.filter(|sequence| sounds && !self.snow_cues.contains(sequence));
        if cue.is_some()
            && (self.snow_cues.len() >= self.limits.queued_input_events()
                || self.snow_cues.len() >= self.limits.prediction_journal())
        {
            return Err(ClientError::Capacity);
        }
        self.snow_stride = stride;
        self.snow_sampled = true;
        if let Some(sequence) = cue {
            self.snow_cues.push(sequence);
        }
        Ok(())
    }

    /// Consumes only an admitted FIFO prefix after successful publication.
    pub fn consume_snow_cues(&mut self, count: usize) -> Result<(), ClientError> {
        if count > self.snow_cues.len() {
            return Err(ClientError::InvalidInput);
        }
        self.snow_cues.drain(..count);
        Ok(())
    }

    /// Journals and steps one predicted fixed step under the sequence the
    /// admission owner issued for it.
    ///
    /// Every bound and range rejects before any mutation: the movement axes
    /// must be the frozen kernel's `-1..=1` domain, the sequence must be
    /// nonzero and strictly newer than anything issued this epoch, the frame
    /// budget and the frozen journal ceiling must admit one more step, and a
    /// ready confirmed authority must exist to step from. The step itself is
    /// the frozen F1 kernel's; the sprint bit is gated by the confirmed
    /// hunger before journaling so the replayed input is exactly the input
    /// that was stepped.
    pub fn predict_step(
        &mut self,
        sequence: u64,
        control: PlayerControl,
        environment: &StepEnvironment<'_>,
    ) -> Result<StepWitness, ClientError> {
        let mut candidate = self.clone();
        candidate.admit_through(candidate.admitted_high_water.max(sequence))?;
        let witness = candidate.predict_candidate(
            sequence,
            control,
            BorrowedEnvironment::Grid(*environment),
        )?;
        *self = candidate;
        Ok(witness)
    }

    /// Tracks real input admission independently of movement; zero and equal
    /// marks are valid, while a decrease leaves admission unchanged.
    pub(crate) fn admit_through(&mut self, sequence: u64) -> Result<(), ClientError> {
        if sequence < self.admitted_high_water {
            return Err(ClientError::InvalidInput);
        }
        self.admitted_high_water = sequence;
        Ok(())
    }

    /// Stages world reads and numerical results before advancing prediction ownership.
    pub(crate) fn predict_world(
        &mut self,
        sequence: u64,
        control: PlayerControl,
        world: &WorldConfirmed,
        dimension: Dimension,
    ) -> Result<StepWitness, ClientError> {
        let mut candidate = self.clone();
        let witness = candidate.predict_candidate(
            sequence,
            control,
            BorrowedEnvironment::World(world, dimension),
        )?;
        *self = candidate;
        Ok(witness)
    }

    fn predict_candidate(
        &mut self,
        sequence: u64,
        control: PlayerControl,
        environment: BorrowedEnvironment<'_>,
    ) -> Result<StepWitness, ClientError> {
        let base = self
            .confirmed
            .as_ref()
            .filter(|base| base.ready)
            .ok_or(ClientError::InvalidState)?;
        let movement = control.movement();
        if !(-1..=1).contains(&movement.move_x) || !(-1..=1).contains(&movement.move_z) {
            return Err(ClientError::InvalidInput);
        }
        if sequence == 0
            || sequence <= self.issued_high_water
            || sequence <= self.last_acknowledged
            || sequence > self.admitted_high_water
        {
            return Err(ClientError::InvalidInput);
        }
        if self.frame_steps >= MAX_STEPS_PER_FRAME {
            return Err(ClientError::Capacity);
        }
        if self.pending.len() + 1 > self.limits.prediction_journal() {
            return Err(ClientError::Capacity);
        }
        let effective = effective_control(control, base.hunger);
        let current = self.predicted.unwrap_or(base.state);
        let (state, clipped, used_step, hit_unknown) = environment.step(current, &effective)?;
        let look = effective.look();
        let pose = Pose::try_new(
            state.position.map(f64::from),
            f64::from(look.yaw()),
            f64::from(look.pitch()),
        )?;
        let witness = StepWitness {
            sequence,
            pose,
            velocity: state.velocity,
            on_ground: state.on_ground,
            clipped,
            used_step,
            hit_unknown,
        };
        self.swing = Swing::advance(
            self.swing,
            &effective,
            self.held,
            state.position,
            environment,
            base.revision,
        )?;
        self.pending.push(PendingStep {
            sequence,
            control: effective,
            held: self.held,
            mined: self.swing.map(Swing::identity),
        });
        self.issued_high_water = sequence;
        self.frame_steps += 1;
        self.predicted = Some(state);
        // Both targets must validate before this staged owner replaces live state.
        self.refresh_ray_targets(environment, None)?;
        Ok(witness)
    }
}
