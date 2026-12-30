use super::*;

impl ActorId {
    pub fn kind(&self) -> ActorKind {
        match self {
            ActorId::RemotePlayer(_) => ActorKind::RemotePlayer,
            ActorId::Drop(_) => ActorKind::Drop,
            ActorId::Hostile(_) => ActorKind::Hostile,
            ActorId::Passive(_) => ActorKind::Passive,
            ActorId::Projectile(_) => ActorKind::Projectile,
            ActorId::Companion(_) => ActorKind::Companion,
            ActorId::FallingBlock(_) => ActorKind::FallingBlock,
            ActorId::PrimedTnt(_) => ActorKind::PrimedTnt,
        }
    }
}

impl ActorDetail {
    pub fn kind(&self) -> ActorKind {
        match self {
            ActorDetail::RemotePlayer { .. } => ActorKind::RemotePlayer,
            ActorDetail::Drop { .. } => ActorKind::Drop,
            ActorDetail::Hostile { .. } => ActorKind::Hostile,
            ActorDetail::Passive { .. } => ActorKind::Passive,
            ActorDetail::Projectile { .. } => ActorKind::Projectile,
            ActorDetail::Companion { .. } => ActorKind::Companion,
            ActorDetail::FallingBlock { .. } => ActorKind::FallingBlock,
            ActorDetail::PrimedTnt { .. } => ActorKind::PrimedTnt,
        }
    }
}

impl ActorRecord {
    /// Publishes an actor record after checking that the identity, kind and
    /// dimension tags agree, that every value is finite, and that the raw
    /// drop dimension is used by drops alone.
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        header: RecordHeader,
        kind: ActorKind,
        id: ActorId,
        dimension: ActorDimension,
        position: Option<[f64; 3]>,
        yaw: Option<f64>,
        pitch: Option<f64>,
        velocity: Option<[f64; 3]>,
        detail: Option<ActorDetail>,
    ) -> Result<Self, ClientError> {
        if id.kind() != kind {
            return Err(ClientError::InvalidInput);
        }
        if let Some(detail) = &detail {
            if detail.kind() != kind {
                return Err(ClientError::InvalidInput);
            }
            if let ActorDetail::FallingBlock { block_state } = detail
                && !domain::registered_block(*block_state)
            {
                return Err(ClientError::InvalidInput);
            }
        }
        match (kind, dimension) {
            (ActorKind::Drop, ActorDimension::DropRaw(_))
            | (ActorKind::Drop, ActorDimension::Known(_)) => {}
            (_, ActorDimension::DropRaw(_)) => return Err(ClientError::InvalidInput),
            _ => {}
        }
        let finite = |values: Option<[f64; 3]>| {
            values.is_none_or(|values| values.iter().all(|value| value.is_finite()))
        };
        if !finite(position) || !finite(velocity) {
            return Err(ClientError::InvalidInput);
        }
        if yaw.is_some_and(|value| !value.is_finite())
            || pitch.is_some_and(|value| !value.is_finite())
        {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            header,
            kind,
            id,
            dimension,
            position,
            yaw,
            pitch,
            velocity,
            detail,
        })
    }

    pub fn header(&self) -> &RecordHeader {
        &self.header
    }

    pub fn kind(&self) -> ActorKind {
        self.kind
    }

    pub fn id(&self) -> &ActorId {
        &self.id
    }

    pub fn dimension(&self) -> &ActorDimension {
        &self.dimension
    }

    pub fn position(&self) -> Option<[f64; 3]> {
        self.position
    }

    pub fn yaw(&self) -> Option<f64> {
        self.yaw
    }

    pub fn pitch(&self) -> Option<f64> {
        self.pitch
    }

    pub fn velocity(&self) -> Option<[f64; 3]> {
        self.velocity
    }

    pub fn detail(&self) -> Option<&ActorDetail> {
        self.detail.as_ref()
    }
}
