use super::*;

/// Online player snapshot collected once per phase and shared across spawn,
/// targeting, look-at, and despawn queries.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlayerFact {
    pub(crate) session: SessionKey,
    pub(crate) id: [u8; 16],
    pub(crate) position: [f32; 3],
    pub(crate) dimension: Dimension,
    pub(crate) alive: bool,
}

pub(crate) fn collect_active_players(
    view: &AuthorityReadView<'_>,
) -> Result<Vec<PlayerFact>, ServerError> {
    let mut players = Vec::new();
    for actor in view.online_players() {
        let ActorKey::Player(session) = actor.key else {
            continue;
        };
        let ActorBody::Player(body) = &actor.body else {
            return Err(ServerError::InvalidInput { field: "actor" });
        };
        players.push(PlayerFact {
            session,
            id: body.player_id.to_bytes(),
            position: actor.motion.position().get(),
            dimension: actor.dimension,
            alive: actor.survival.health() != 0,
        });
    }
    players.sort_by_key(|player| player.session);
    Ok(players)
}

/// Resolves an already-owned target, dropping it if dead, in another dimension,
/// or beyond `follow_range` (3D Euclidean distance).
pub(super) fn owned_target_in(
    players: &[PlayerFact],
    entry: &HostileEntry,
    follow_range: f32,
) -> Option<PlayerFact> {
    if !entry.body.has_target {
        return None;
    }
    let range_sq = follow_range * follow_range;
    let target_id = entry.body.player_id.to_bytes();
    players.iter().copied().find(|candidate| {
        candidate.alive
            && candidate.dimension == entry.dimension
            && candidate.id == target_id
            && distance_sq_3d(entry.body.position, candidate.position) <= range_sq
    })
}

/// Nearest alive same-dimension player within `follow_range` (3D), breaking exact
/// distance ties by smaller `PlayerId` bytes for replay determinism.
pub(crate) fn nearest_target_in(
    players: &[PlayerFact],
    dimension: Dimension,
    position: [f32; 3],
    follow_range: f32,
) -> Option<PlayerFact> {
    let range_sq = follow_range * follow_range;
    let mut nearest: Option<(PlayerFact, f32)> = None;
    for &candidate in players {
        if !candidate.alive || candidate.dimension != dimension {
            continue;
        }
        let dist_sq = distance_sq_3d(position, candidate.position);
        if dist_sq > range_sq {
            continue;
        }
        let better = match nearest {
            None => true,
            Some((current, best_sq)) => {
                dist_sq < best_sq || (dist_sq == best_sq && candidate.id < current.id)
            }
        };
        if better {
            nearest = Some((candidate, dist_sq));
        }
    }
    nearest.map(|(player, _)| player)
}

/// Nearest alive same-dimension player for idle `LookAtPlayer`.
pub(super) fn nearest_look_player(
    players: &[PlayerFact],
    dimension: Dimension,
    position: [f32; 3],
    max_range: f32,
) -> Option<PlayerFact> {
    nearest_target_in(players, dimension, position, max_range)
}

/// Minimum 3D squared distance to any active same-dimension player for despawn.
pub(super) fn nearest_player_dist_sq_3d(
    players: &[PlayerFact],
    dimension: Dimension,
    position: [f32; 3],
) -> Option<f32> {
    let mut best: Option<f32> = None;
    for candidate in players {
        if candidate.dimension != dimension {
            continue;
        }
        let dist_sq = distance_sq_3d(position, candidate.position);
        best = Some(match best {
            Some(current) if current <= dist_sq => current,
            _ => dist_sq,
        });
    }
    best
}
