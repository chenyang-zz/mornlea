use super::*;

pub(super) struct ActorBasis {
    pub(super) dimension: Dimension,
    pub(super) eye: [f32; 3],
    pub(super) reach: f32,
}
pub(super) fn actor_basis(
    view: &AuthorityReadView<'_>,
    record: &ActorRecord,
) -> Option<ActorBasis> {
    let environment = view.environment()?;
    let position = record.motion.position().get();
    Some(ActorBasis {
        dimension: record.dimension,
        eye: [
            position[0],
            position[1]
                + crate::core::actor_motion::actor_eye_height(
                    view,
                    record.key,
                    environment.tunables.eye_height(),
                ),
            position[2],
        ],
        reach: environment.tunables.interaction_reach(),
    })
}
pub(super) struct RayHit {
    pub(super) observed: BlockObservation,
}
pub(super) enum RayFailure {
    Unavailable,
    Invalid,
}
pub(super) fn cast_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Result<Option<RayHit>, RayFailure> {
    match cast_target_ray(view, dimension, origin, direction, reach) {
        Ok(hit) => Ok(hit.map(|hit| RayHit {
            observed: hit.observed,
        })),
        Err(TargetRayError::InvalidRay | TargetRayError::VisitLimit) => Err(RayFailure::Invalid),
        Err(TargetRayError::Unobserved) => Err(RayFailure::Unavailable),
    }
}
