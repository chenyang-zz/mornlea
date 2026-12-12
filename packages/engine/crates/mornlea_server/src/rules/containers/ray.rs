use super::*;

/// The observation basis the open needs: an active actor record with its
/// current pose and dimension, plus the environment tunables. A missing actor
/// or environment refuses exactly like the accepted resolvers treat an
/// unavailable authority basis.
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
            position[1] + environment.tunables.eye_height(),
            position[2],
        ],
        reach: environment.tunables.interaction_reach(),
    })
}
/// One classified ray hit: the full observation of the first interaction target.
pub(super) struct RayHit {
    pub(super) observed: BlockObservation,
}
pub(super) enum RayFailure {
    Unavailable,
    Invalid,
}
/// Walks the numerical ray kernel batch by batch and classifies every
/// traversed cell against the authority view, the same walk the accepted
/// resolvers perform: an unobserved cell refuses because the authority cannot
/// certify geometry it has not observed. Fluids and open doors pass through
/// under the shared interaction classifier. No hit within reach reports empty.
pub(super) fn cast_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Result<Option<RayHit>, RayFailure> {
    let normalized = normalized_direction(direction).ok_or(RayFailure::Invalid)?;
    let mut cursor = RayCursor::try_new(Ray {
        origin,
        direction: normalized,
        maximum: reach,
    })
    .map_err(|_| RayFailure::Invalid)?;
    loop {
        let batch = NativeRaycast
            .next_batch(&mut cursor)
            .map_err(|_| RayFailure::Invalid)?;
        for record in batch.records() {
            let cell = BlockPos::new(record.cell[0], record.cell[1], record.cell[2]);
            match view.observation(dimension, cell) {
                None => return Err(RayFailure::Unavailable),
                Some(observed) if !target_block(view, dimension, cell, observed.block) => {}
                Some(observed) => return Ok(Some(RayHit { observed })),
            }
        }
        if batch.is_done() {
            return Ok(None);
        }
    }
}
