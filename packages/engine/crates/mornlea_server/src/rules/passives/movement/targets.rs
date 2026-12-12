use super::*;

/// Nearest same-dimension active player holding wheat in the authoritative
/// selected hotbar slot within 8 blocks inclusive; equal distance keeps the
/// smaller session id because the scan walks ascending sessions and only a
/// strictly nearer player replaces the best (`passiveTemptTarget`).
pub(super) fn tempt_target(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> Option<[f32; 3]> {
    let radius_sq = TEMPT_RADIUS * TEMPT_RADIUS;
    let mut best = None;
    let mut best_sq = radius_sq;
    for (session, player_dimension, player_position) in active_players(view) {
        if player_dimension != dimension {
            continue;
        }
        let Some(inventory) = view.inventory(ActorKey::Player(session)) else {
            continue;
        };
        if inventory.slots[usize::from(inventory.selected.get())].item != ITEM_WHEAT {
            continue;
        }
        let dist_sq = horizontal_distance_sq(player_position, position);
        if dist_sq > radius_sq || (best.is_some() && dist_sq >= best_sq) {
            continue;
        }
        best_sq = dist_sq;
        best = Some(player_position);
    }
    best
}
/// Same scan without the wheat lane and inside the 6-block idle radius
/// (`passiveIdleLookTarget`); the chain order keeps flee, graze and temptation
/// ahead of it.
pub(super) fn idle_target(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> Option<[f32; 3]> {
    let radius_sq = IDLE_LOOK_RADIUS * IDLE_LOOK_RADIUS;
    let mut best = None;
    let mut best_sq = radius_sq;
    for (_, player_dimension, player_position) in active_players(view) {
        if player_dimension != dimension {
            continue;
        }
        let dist_sq = horizontal_distance_sq(player_position, position);
        if dist_sq > radius_sq || (best.is_some() && dist_sq >= best_sq) {
            continue;
        }
        best_sq = dist_sq;
        best = Some(player_position);
    }
    best
}
/// Active players in ascending session order, the deterministic scan shape of
/// `sortedActiveSessions`.
pub(in crate::rules::passives) fn active_players(
    view: &AuthorityReadView<'_>,
) -> Vec<(SessionKey, Dimension, [f32; 3])> {
    let mut players: Vec<(SessionKey, Dimension, [f32; 3])> = view
        .online_players()
        .filter_map(|actor| match actor.key {
            ActorKey::Player(session) => {
                Some((session, actor.dimension, actor.motion.position().get()))
            }
            _ => None,
        })
        .collect();
    players.sort_by_key(|(session, _, _)| *session);
    players
}
