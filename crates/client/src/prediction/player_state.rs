use super::*;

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

#[derive(Clone, Debug)]
pub struct PlayerProjectionParts {
    pub epoch: SessionEpoch,
    pub revision: ConfirmedRevision,
    pub confirmed_pose: Pose,
    pub predicted_pose: Option<Pose>,
    pub journal: Vec<JournalEntry>,
    pub correction: Option<Correction>,
    pub look_ray: Option<FiniteRay>,
    pub movement: MovementIntent,
}

impl PlayerProjectionState {
    pub fn try_new(parts: PlayerProjectionParts) -> Result<Self, ClientError> {
        Ok(Self {
            epoch: parts.epoch,
            revision: parts.revision,
            confirmed_pose: parts.confirmed_pose,
            predicted_pose: parts.predicted_pose,
            journal: parts.journal,
            correction: parts.correction,
            look_ray: parts.look_ray,
            movement: parts.movement,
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

    pub fn with_mining(mut self, mining: MiningState) -> Self {
        self.mining = mining;
        self.mining_feedback = mining.into();
        self
    }

    pub fn mining_feedback(&self) -> MiningFeedback {
        self.mining_feedback
    }

    pub fn with_world_dimension(mut self, dimension: Dimension) -> Self {
        self.world_dimension = Some(dimension);
        self
    }

    pub fn world_dimension(&self) -> Option<Dimension> {
        self.world_dimension
    }

    pub fn with_confirmed_target(mut self, target: Option<RayTarget>) -> Self {
        self.confirmed_target = target;
        self
    }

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

    pub fn mining(&self) -> &MiningState {
        &self.mining
    }

    pub fn confirmed_target(&self) -> Option<&RayTarget> {
        self.confirmed_target.as_ref()
    }

    pub fn predicted_target(&self) -> Option<&RayTarget> {
        self.predicted_target.as_ref()
    }
}
