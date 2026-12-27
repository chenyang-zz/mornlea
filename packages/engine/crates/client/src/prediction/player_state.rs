use super::*;

/// The checked player prediction state: the confirmed pose beside its
/// explicitly attributed predicted pose, the correction that caused the last
/// replay, the finite look ray, the movement intent and the source mining
/// state. The predicted pose is always tagged; a correction never relabels
/// it confirmed. The mining is the persisted source `MiningState` of the
/// latest confirmed authority: it survives observation-queue consumption and
/// every correction replay unchanged, and only an authoritative confirmation
/// — never a prediction, rejection or duplicate delivery — replaces it.
/// Beside each pose rides the recorded ray target of that pose's own look
/// ray, derived at step time against the grid the step borrows: the
/// confirmed target is confirmed data, the predicted target is explicitly
/// unconfirmed data whose attribution belongs to the consumer.
#[derive(Clone, Debug)]
pub struct PlayerProjectionState {
    epoch: SessionEpoch,
    revision: ConfirmedRevision,
    confirmed_pose: Pose,
    predicted_pose: Option<Pose>,
    journal: Vec<JournalEntry>,
    correction: Option<Correction>,
    look_ray: Option<FiniteRay>,
    movement: MovementIntent,
    mining: MiningState,
    pub(super) mining_feedback: MiningFeedback,
    confirmed_target: Option<RayTarget>,
    predicted_target: Option<RayTarget>,
    predicted_snow_cues: Vec<u64>,
    world_dimension: Option<Dimension>,
    pose: domain::PlayerPose,
    eye_height: f32,
}

impl PlayerProjectionState {
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        epoch: SessionEpoch,
        revision: ConfirmedRevision,
        confirmed_pose: Pose,
        predicted_pose: Option<Pose>,
        journal: Vec<JournalEntry>,
        correction: Option<Correction>,
        look_ray: Option<FiniteRay>,
        movement: MovementIntent,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            epoch,
            revision,
            confirmed_pose,
            predicted_pose,
            journal,
            correction,
            look_ray,
            movement,
            // A directly constructed state carries the idle authority; the
            // projection owner publishes the persisted confirmed-base value
            // through `with_mining`, so no caller of the frozen constructor
            // changes behavior.
            mining: MiningState::Idle,
            mining_feedback: MiningFeedback::Idle,
            confirmed_target: None,
            predicted_target: None,
            predicted_snow_cues: Vec::new(),
            world_dimension: None,
            pose: domain::PlayerPose::Standing,
            eye_height: domain::mining::DEFAULT_EYE_HEIGHT,
        })
    }

    pub fn with_pose(mut self, pose: domain::PlayerPose) -> Self {
        self.pose = pose;
        self.eye_height = pose.eye_height(domain::mining::DEFAULT_EYE_HEIGHT);
        self
    }

    pub fn pose(&self) -> domain::PlayerPose {
        self.pose
    }

    pub fn eye_height(&self) -> f32 {
        self.eye_height
    }

    /// Publishes the persisted source mining state alongside the rest of the
    /// projection. The replay owner sets it from its confirmed base; the
    /// value is a checked authority record, so there is nothing further to
    /// validate here.
    pub fn with_mining(mut self, mining: MiningState) -> Self {
        self.mining = mining;
        self.mining_feedback = mining.into();
        self
    }

    pub fn mining_feedback(&self) -> MiningFeedback {
        self.mining_feedback
    }

    /// Names the confirmed world's actual dimension for derived block readers.
    pub fn with_world_dimension(mut self, dimension: Dimension) -> Self {
        self.world_dimension = Some(dimension);
        self
    }

    pub fn world_dimension(&self) -> Option<Dimension> {
        self.world_dimension
    }

    /// Publishes the recorded target of the confirmed pose's look ray. The
    /// replay owner derives it at step time against the grid the step
    /// borrows; a directly constructed state carries no hit.
    pub fn with_confirmed_target(mut self, target: Option<RayTarget>) -> Self {
        self.confirmed_target = target;
        self
    }

    /// Publishes the recorded target of the predicted pose's look ray. It is
    /// data only — the attribution of an unconfirmed target is the
    /// consumer's, never a claim of confirmation.
    pub fn with_predicted_target(mut self, target: Option<RayTarget>) -> Self {
        self.predicted_target = target;
        self
    }

    /// Attaches only cue facts attributed to still-pending prediction sources.
    pub fn with_predicted_snow_cues(mut self, cues: Vec<u64>) -> Result<Self, ClientError> {
        if cues.len() > ClientLimits::MAX_PREDICTION_JOURNAL {
            return Err(ClientError::Capacity);
        }
        for (index, sequence) in cues.iter().enumerate() {
            if *sequence == 0
                || cues[..index].contains(sequence)
                || !self.journal.iter().any(|entry| {
                    entry.epoch == self.epoch && entry.sequence == *sequence && !entry.acknowledged
                })
            {
                return Err(ClientError::InvalidInput);
            }
        }
        self.predicted_snow_cues = cues;
        Ok(self)
    }

    pub fn predicted_snow_cues(&self) -> &[u64] {
        &self.predicted_snow_cues
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn revision(&self) -> ConfirmedRevision {
        self.revision
    }

    pub fn confirmed_pose(&self) -> &Pose {
        &self.confirmed_pose
    }

    pub fn predicted_pose(&self) -> Option<&Pose> {
        self.predicted_pose.as_ref()
    }

    pub fn journal(&self) -> &[JournalEntry] {
        &self.journal
    }

    pub fn correction(&self) -> Option<&Correction> {
        self.correction.as_ref()
    }

    pub fn look_ray(&self) -> Option<&FiniteRay> {
        self.look_ray.as_ref()
    }

    pub fn movement(&self) -> &MovementIntent {
        &self.movement
    }

    /// The persisted source mining state of the latest confirmed authority.
    pub fn mining(&self) -> &MiningState {
        &self.mining
    }

    /// The recorded target of the confirmed pose's look ray, when the
    /// step-borrowed grid put a target cell on it.
    pub fn confirmed_target(&self) -> Option<&RayTarget> {
        self.confirmed_target.as_ref()
    }

    /// The recorded target of the predicted pose's own look ray, when the
    /// step-borrowed grid put a target cell on it. Unconfirmed data.
    pub fn predicted_target(&self) -> Option<&RayTarget> {
        self.predicted_target.as_ref()
    }
}
