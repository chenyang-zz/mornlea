use super::*;

impl PlayerViewRecord {
    pub fn try_new(
        header: RecordHeader,
        confirmed_pose: Pose,
        predicted_pose: Option<Pose>,
        look_ray: Option<FiniteRay>,
        movement: MovementIntent,
        correction: Option<Correction>,
        mining: MiningState,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            header,
            confirmed_pose,
            predicted_pose,
            look_ray,
            movement,
            correction,
            mining,
            mining_feedback: mining.into(),
        })
    }

    pub fn header(&self) -> &RecordHeader {
        &self.header
    }

    pub fn confirmed_pose(&self) -> &Pose {
        &self.confirmed_pose
    }

    pub fn predicted_pose(&self) -> Option<&Pose> {
        self.predicted_pose.as_ref()
    }

    pub fn look_ray(&self) -> Option<&FiniteRay> {
        self.look_ray.as_ref()
    }

    pub fn movement(&self) -> &MovementIntent {
        &self.movement
    }

    pub fn correction(&self) -> Option<&Correction> {
        self.correction.as_ref()
    }

    pub fn with_mining_feedback(mut self, feedback: MiningFeedback) -> Result<Self, ClientError> {
        if matches!(feedback, MiningFeedback::Crack { stage: 10.., .. }) {
            return Err(ClientError::InvalidInput);
        }
        self.mining_feedback = feedback;
        Ok(self)
    }

    pub fn mining_feedback(&self) -> MiningFeedback {
        self.mining_feedback
    }

    pub fn mining(&self) -> &MiningState {
        &self.mining
    }
}
