use super::*;

/// Sorted active player sessions: the per-actor line, the sleep roster and
/// every interest derivation share this single ascending source.
pub(super) fn active_players(context: &TickContext<'_>) -> Vec<SessionKey> {
    let mut players: Vec<SessionKey> = context
        .read()
        .online_players()
        .filter_map(|actor| match actor.key {
            ActorKey::Player(session) => Some(session),
            _ => None,
        })
        .collect();
    players.sort_unstable();
    players
}

/// Human and companion actors in key order for the mining pass. Any other
/// kind refuses inside the provider.
pub(super) fn mining_actors(context: &TickContext<'_>) -> Vec<ActorKey> {
    let mut actors = Vec::new();
    for record in context.read().actors() {
        if matches!(record.key, ActorKey::Player(_) | ActorKey::Companion(_)) {
            actors.push(record.key);
        }
    }
    actors.sort_unstable();
    actors
}

/// Radius-two chunk columns around every active player in its dimension,
/// sorted and deduped. Eight players cap the set at two hundred columns
/// structurally, so the providers' refusal bound never fires here.
pub(super) fn active_keys(context: &TickContext<'_>) -> Vec<ChunkKey> {
    let mut keys = BTreeSet::new();
    for actor in context.read().actors() {
        let ActorKey::Player(_) = actor.key else {
            continue;
        };
        if actor.lifecycle != ActorLifecycle::Active {
            continue;
        }
        let position = actor.motion.position().get();
        let center_x = (position[0].floor() as i32) >> 4;
        let center_z = (position[2].floor() as i32) >> 4;
        for dz in -ACTIVE_KEY_RADIUS..=ACTIVE_KEY_RADIUS {
            for dx in -ACTIVE_KEY_RADIUS..=ACTIVE_KEY_RADIUS {
                keys.insert(ChunkKey {
                    dimension: actor.dimension,
                    pos: ChunkPos::new(center_x.saturating_add(dx), center_z.saturating_add(dz)),
                });
            }
        }
    }
    keys.into_iter().collect()
}

/// One Ready flight square per active player sharing the active-set radius.
/// More online players than the player limit refuse the tick with a typed
/// capacity error instead of silently dropping scopes.
pub(super) fn projectile_scopes(
    context: &TickContext<'_>,
) -> Result<Vec<projectiles::ProjectileScope>, ServerError> {
    let players = active_players(context);
    if players.len() > MAX_SCOPES {
        return Err(ServerError::Capacity {
            resource: Resource::Players,
            limit: MAX_SCOPES,
            observed: players.len(),
        });
    }
    let mut scopes = Vec::with_capacity(players.len());
    for session in players {
        let Some(actor) = context.read().actor(ActorKey::Player(session)) else {
            continue;
        };
        let position = actor.motion.position().get();
        scopes.push(projectiles::ProjectileScope {
            dimension: actor.dimension,
            center: ChunkPos::new(
                (position[0].floor() as i32) >> 4,
                (position[2].floor() as i32) >> 4,
            ),
            radius: PROJECTILE_SCOPE_RADIUS,
        });
    }
    Ok(scopes)
}

/// Container references under the active keys whose staged record is a
/// furnace, deduped. Chest references never enter the interest set: the
/// furnace batch refuses a chest as a sequencing bug.
pub(super) fn furnace_interest(
    context: &TickContext<'_>,
    active: &[ChunkKey],
) -> Vec<ContainerRef> {
    let view = context.read();
    let mut refs = BTreeSet::new();
    for key in active {
        for reference in view.container_refs(*key) {
            if reference.kind() != domain::ContainerKind::Furnace {
                continue;
            }
            if view
                .container(reference)
                .is_some_and(|record| matches!(record.slots, ContainerSlots::Furnace { .. }))
            {
                refs.insert(reference);
            }
        }
    }
    refs.into_iter().collect()
}

/// Per-dimension attribution of one spent lane. Only dimensions with charged
/// work appear; an idle tick reports neither.
pub(super) fn dimension_counters(
    context: &TickContext<'_>,
    spent: impl Fn(&TickContext<'_>, Dimension) -> usize,
) -> Vec<(Dimension, usize)> {
    let mut counters = Vec::new();
    for dimension in [Dimension::OVERWORLD, Dimension::DEPTHS] {
        let used = spent(context, dimension);
        if used > 0 {
            counters.push((dimension, used));
        }
    }
    counters
}
