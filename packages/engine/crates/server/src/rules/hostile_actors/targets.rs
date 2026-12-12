use super::*;

/// The online player facts one decision consumes.
pub(crate) struct PlayerFact {
    pub(crate) session: SessionKey,
    pub(crate) id: [u8; 16],
    pub(crate) position: [f32; 3],
    pub(crate) dimension: Dimension,
}
pub(super) fn active_players(view: &AuthorityReadView<'_>) -> Result<Vec<PlayerFact>, ServerError> {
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
        });
    }
    // Sorted-session order (`sortedActiveSessions` in
    // `packages/server/sim/entity/drop.go:212-222`): the anchor pick indexes
    // this list at `worldtime % len`, so the key is the process session id,
    // never the player uuid. Target selection reorders by its own explicit
    // rule and does not depend on this order.
    players.sort_by_key(|player| player.session);
    Ok(players)
}
/// Resolve only the already selected live UUID for this tick's movement.
pub(super) fn owned_target(
    view: &AuthorityReadView<'_>,
    entry: &HostileEntry,
) -> Result<Option<PlayerFact>, ServerError> {
    if !entry.body.has_target {
        return Ok(None);
    }
    Ok(active_players(view)?.into_iter().find(|candidate| {
        candidate.dimension == entry.dimension
            && candidate.id == entry.body.player_id.to_bytes()
            && view
                .actor(ActorKey::Player(candidate.session))
                .is_some_and(|actor| actor.survival.health() != 0)
    }))
}
pub(crate) fn nearest_target(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> Result<Option<PlayerFact>, ServerError> {
    let players = active_players(view)?;
    let mut nearest: Option<PlayerFact> = None;
    let mut nearest_distance = 0.0f32;
    for candidate in players {
        if candidate.dimension != dimension {
            continue;
        }
        // Target eligibility precedes distance; active dead sessions still
        // remain available to the separate spawn and distant-anchor lists.
        if !view
            .actor(ActorKey::Player(candidate.session))
            .is_some_and(|actor| actor.survival.health() != 0)
        {
            continue;
        }
        let distance = horizontal_distance_sq(position, candidate.position);
        let better = match &nearest {
            None => true,
            Some(current) => {
                distance < nearest_distance
                    || (distance == nearest_distance && candidate.id < current.id)
            }
        };
        if better {
            nearest_distance = distance;
            nearest = Some(candidate);
        }
    }
    Ok(nearest)
}
/// Reports whether any active same-dimension player sits inside the squared
/// horizontal radius (`advanceHostileDistant` within check). An empty
/// player set counts as "outside every radius".
pub(super) fn player_within(
    ctx: &TickContext<'_>,
    dimension: Dimension,
    position: [f32; 3],
    radius_sq: f32,
) -> bool {
    let view = ctx.read();
    for actor in view.online_players() {
        if actor.dimension != dimension {
            continue;
        }
        if horizontal_distance_sq(position, actor.motion.position().get()) <= radius_sq {
            return true;
        }
    }
    false
}
