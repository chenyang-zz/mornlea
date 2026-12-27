use crate::contracts::{ClientError, FamilyOperation, RecordHeader};
use crate::presentation::frame::PlayerViewRecord;
use crate::presentation::{FiniteRay, MovementIntent, ProjectionView};

/// Projects the player-view records of one immutable view: exactly one
/// record summarizing the current player projection state, rebased onto the
/// coherent candidate frame identity.
pub fn project_player_view(
    view: &ProjectionView<'_>,
) -> Result<Vec<PlayerViewRecord>, ClientError> {
    let player = view.player();
    if player.epoch() != view.frame_epoch() {
        return Err(ClientError::StaleEpoch);
    }
    for observation in view.observations() {
        if observation.key().epoch() != view.frame_epoch() {
            return Err(ClientError::StaleEpoch);
        }
    }
    let look_ray = match player.look_ray() {
        Some(ray) => Some(FiniteRay::try_new(ray.origin(), ray.look(), ray.reach())?),
        None => None,
    };
    let movement = MovementIntent::try_new(
        player.movement().control().copied(),
        player.movement().on_ground(),
    )?;
    let biome = player.world_dimension().and_then(|dimension| {
        let [x, y, z] = player
            .predicted_pose()
            .unwrap_or(player.confirmed_pose())
            .position();
        let to_block = |coord: f64| {
            let floored = coord.floor();
            (floored >= f64::from(i32::MIN) && floored <= f64::from(i32::MAX))
                .then_some(floored as i32)
        };
        let pos = domain::BlockPos::new(to_block(x)?, to_block(y)?, to_block(z)?);
        view.mirror().world().biome_at(dimension, pos)
    });
    let record = PlayerViewRecord::try_new(
        RecordHeader::try_new(
            view.frame_epoch(),
            view.frame_revision(),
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
    .with_pose(player.pose())
    .with_biome(biome);
    Ok(vec![record])
}
