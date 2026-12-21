//! The confirmed mining record drives the HUD. Reversible feedback drives terrain and cracks.

use crate::contracts::{ClientError, FamilyOperation, RecordHeader};
use crate::presentation::frame::PlayerViewRecord;
use crate::presentation::{FiniteRay, MovementIntent, ProjectionView};

/// Projects the player-view records of one immutable view: exactly one
/// record summarizing the current player projection state, rebased onto the
/// coherent candidate frame identity.
///
/// The singleton record is a whole-view summary, never one record per
/// observation: the player view a frame publishes is the single checked
/// state the prediction owner currently attests, including the persisted
/// source mining of its confirmed base. The retained observation queue is
/// read only for epoch coherence, never for player facts: the persisted
/// owner state owns them.
pub fn project_player_view(
    view: &ProjectionView<'_>,
) -> Result<Vec<PlayerViewRecord>, ClientError> {
    let player = view.player();
    if player.epoch() != view.frame_epoch() {
        // A player state from another epoch never enters this frame,
        // exactly as the confirmed mirror refuses old epochs; the reset
        // path cleared the owner, so nothing stale may republish.
        return Err(ClientError::StaleEpoch);
    }
    for observation in view.observations() {
        if observation.key().epoch() != view.frame_epoch() {
            // An observation from another epoch never enters this frame,
            // however valid its packet is; old epochs never resurrect. The
            // mirror would have refused its commit, so a foreign entry is
            // a queue-contract violation, not player content to project.
            return Err(ClientError::StaleEpoch);
        }
    }
    // The emitted ray passes through the typed constructor again, so a
    // zero, NaN or over-range value rejects this projection with a typed
    // error instead of reaching a record.
    let look_ray = match player.look_ray() {
        Some(ray) => Some(FiniteRay::try_new(ray.origin(), ray.look(), ray.reach())?),
        None => None,
    };
    let movement = MovementIntent::try_new(
        player.movement().control().copied(),
        player.movement().on_ground(),
    )?;
    let record = PlayerViewRecord::try_new(
        RecordHeader::try_new(
            view.frame_epoch(),
            view.frame_revision(),
            // The summary's source is the owner-persisted state, which
            // carries no tick; no tick is invented from a retained
            // observation the drain may already have consumed.
            None,
            FamilyOperation::Upsert,
        )?,
        *player.confirmed_pose(),
        player.predicted_pose().copied(),
        look_ray,
        movement,
        player.correction().copied(),
        *player.mining(),
    )?
    .with_mining_feedback(player.mining_feedback())?
    .with_pose(player.pose());
    Ok(vec![record])
}
