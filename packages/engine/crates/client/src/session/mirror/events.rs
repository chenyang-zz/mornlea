use super::*;

pub(super) fn actor_state_len(event: &Event) -> Option<usize> {
    match event {
        Event::HostileState(states) => Some(states.states().len()),
        Event::PassiveState(states) => Some(states.states().len()),
        Event::ProjectileState(states) => Some(states.states().len()),
        _ => None,
    }
}

/// Fixed compatibility ceilings and the selected aggregate bound limit live retention.
pub(super) fn check_actor_capacity(
    actors: &ActorConfirmed,
    limits: &ClientLimits,
) -> Result<(), ClientError> {
    let counts = [
        (actors.remote_players().len(), limits.family_records()),
        (actors.hostiles().len(), 64),
        (actors.passives().len(), 32),
        (actors.projectiles().len(), 128),
        (actors.companions().len(), 4),
        (actors.drops().len(), 800),
    ];
    let mut total = 0usize;
    for (count, ceiling) in counts {
        if count > ceiling.min(limits.family_records()) {
            return Err(ClientError::Capacity);
        }
        total = total.checked_add(count).ok_or(ClientError::Capacity)?;
    }
    if total > limits.family_records() {
        return Err(ClientError::Capacity);
    }
    Ok(())
}

/// Stages one semantic event onto the staged store copies.
///
/// Every rule below is checked before the matching store changes, and a
/// failure anywhere rejects the whole observation: the caller drops all
/// staged copies, so no partial mirror exists.
#[allow(clippy::too_many_arguments)]
pub(super) fn stage_event(
    event: &Event,
    revision: ConfirmedRevision,
    limits: &ClientLimits,
    world: &mut WorldConfirmed,
    actors: &mut ActorConfirmed,
    inventory: &mut InventoryConfirmed,
    world_ui: &mut WorldUiConfirmed,
    resolved: &mut Vec<ResolvedActor>,
) -> Result<(), ClientError> {
    match event {
        Event::ChunkSnapshot(snapshot) => {
            let dimension = snapshot.dimension();
            let chunk = snapshot.chunk();
            if let Some(stored) = held_revision(world, dimension, chunk)
                && snapshot.revision() <= *stored
            {
                // An at-or-below snapshot is an old chunk generation: a
                // replaced history cannot come back through the snapshot
                // path either.
                return Err(ClientError::InvalidInput);
            }
            // Content and revision enter the same confirmed owner under selected bounds.
            world.apply_snapshot(snapshot, limits)?;
        }
        Event::BlockChanges(batch) => {
            let dimension = batch.dimension();
            let chunk = batch.chunk();
            // The required prior dimension: a delta must continue a chunk the
            // mirror already holds, so it can never invent world state in a
            // dimension no snapshot established.
            let stored = held_revision(world, dimension, chunk).ok_or(ClientError::InvalidInput)?;
            if batch.base_revision() != *stored {
                // Behind the stored revision is an old generation; ahead of
                // it is not a continuation. Both reject.
                return Err(ClientError::InvalidInput);
            }
            world.apply_changes(batch, limits)?;
        }
        Event::ForgetChunks(forget) => {
            let mut staged = world.clone();
            for chunk in forget.chunks() {
                // A forget names retirement, not a lookup: a chunk the
                // mirror does not hold is already retired.
                staged.remove_chunk(forget.dimension(), *chunk);
            }
            *world = staged;
        }
        Event::RemotePlayerSpawn(spawn) => {
            reject_live_identity(actors.remote_players(), &spawn.player_id())?;
            *actors = actors
                .clone()
                .with_remote_player(spawn.player_id(), spawn.dimension());
        }
        Event::RemotePlayerDespawn(despawn) => {
            let dimension = resolve_dimensioned(actors.remote_players(), &despawn.player_id())?;
            resolved.push(resolution(
                ActorKind::RemotePlayer,
                ActorId::RemotePlayer(despawn.player_id()),
                dimension,
            )?);
            *actors = without(actors, ActorRemoval::RemotePlayer(&despawn.player_id()))?;
        }
        Event::RemotePlayerStates(states) => {
            for state in states.states() {
                let dimension = resolve_dimensioned(actors.remote_players(), &state.player_id())?;
                if state.dimension() != dimension {
                    // The record names a dimension the confirmed identity
                    // does not live in; a dimension change is a despawn and
                    // spawn pair, never a state record.
                    return Err(ClientError::InvalidInput);
                }
            }
        }
        Event::CompanionSpawn(spawn) => {
            reject_live_identity(actors.companions(), &spawn.id())?;
            *actors = actors.clone().with_companion(spawn.id(), spawn.dimension());
        }
        Event::CompanionStates(states) => {
            for state in states.states() {
                let dimension = resolve_dimensioned(actors.companions(), &state.id())?;
                if state.dimension() != dimension {
                    return Err(ClientError::InvalidInput);
                }
            }
        }
        Event::CompanionDespawn(despawn) => {
            let dimension = resolve_dimensioned(actors.companions(), &despawn.id())?;
            resolved.push(resolution(
                ActorKind::Companion,
                ActorId::Companion(despawn.id()),
                dimension,
            )?);
            *actors = without(actors, ActorRemoval::Companion(&despawn.id()))?;
        }
        Event::HostileSpawn(spawn) => {
            for record in spawn.spawns() {
                reject_live_identity(actors.hostiles(), &record.id())?;
                *actors = actors.clone().with_hostile(record.id(), record.dimension());
            }
        }
        Event::HostileState(states) => {
            for record in states.states() {
                let dimension = resolve_dimensioned(actors.hostiles(), &record.id())?;
                resolved.push(resolution(
                    ActorKind::Hostile,
                    ActorId::Hostile(record.id()),
                    dimension,
                )?);
            }
        }
        Event::HostileDespawn(despawn) => {
            for id in despawn.ids() {
                let dimension = resolve_dimensioned(actors.hostiles(), id)?;
                resolved.push(resolution(
                    ActorKind::Hostile,
                    ActorId::Hostile(*id),
                    dimension,
                )?);
            }
            let mut staged = actors.clone();
            for id in despawn.ids() {
                staged = without(&staged, ActorRemoval::Hostile(id))?;
            }
            *actors = staged;
        }
        Event::PassiveSpawn(spawn) => {
            for record in spawn.spawns() {
                reject_live_identity(actors.passives(), &record.id())?;
                *actors = actors.clone().with_passive(record.id(), record.dimension());
            }
        }
        Event::PassiveState(states) => {
            for record in states.states() {
                let dimension = resolve_dimensioned(actors.passives(), &record.id())?;
                resolved.push(resolution(
                    ActorKind::Passive,
                    ActorId::Passive(record.id()),
                    dimension,
                )?);
            }
        }
        Event::PassiveDespawn(despawn) => {
            for record in despawn.despawns() {
                let dimension = resolve_dimensioned(actors.passives(), &record.id())?;
                resolved.push(resolution(
                    ActorKind::Passive,
                    ActorId::Passive(record.id()),
                    dimension,
                )?);
            }
            let mut staged = actors.clone();
            for record in despawn.despawns() {
                staged = without(&staged, ActorRemoval::Passive(&record.id()))?;
            }
            *actors = staged;
        }
        Event::ProjectileSpawn(spawn) => {
            for record in spawn.spawns() {
                reject_live_identity(actors.projectiles(), &record.id())?;
                *actors = actors
                    .clone()
                    .with_projectile(record.id(), record.dimension());
            }
        }
        Event::ProjectileState(states) => {
            for record in states.states() {
                let dimension = resolve_dimensioned(actors.projectiles(), &record.id())?;
                resolved.push(resolution(
                    ActorKind::Projectile,
                    ActorId::Projectile(record.id()),
                    dimension,
                )?);
            }
        }
        Event::ProjectileDespawn(despawn) => {
            for id in despawn.ids() {
                let dimension = resolve_dimensioned(actors.projectiles(), id)?;
                resolved.push(resolution(
                    ActorKind::Projectile,
                    ActorId::Projectile(*id),
                    dimension,
                )?);
            }
            let mut staged = actors.clone();
            for id in despawn.ids() {
                staged = without(&staged, ActorRemoval::Projectile(id))?;
            }
            *actors = staged;
        }
        Event::ItemDropUpserts(upserts) => {
            // An upsert adds or wholly replaces: a live identity stays exactly
            // once and its stack value belongs to the observation, not the
            // identity store.
            let mut staged = actors.clone();
            for drop in upserts.drops() {
                if !staged.drops().contains(&drop.id()) {
                    staged = staged.with_drop(drop.id());
                }
            }
            *actors = staged;
        }
        Event::ItemDropRemoves(removes) => {
            for id in removes.ids() {
                if !actors.drops().contains(id) {
                    // An unknown drop identity is an orphan removal.
                    return Err(ClientError::InvalidInput);
                }
            }
            let mut staged = actors.clone();
            for id in removes.ids() {
                staged = without(&staged, ActorRemoval::Drop(id))?;
            }
            *actors = staged;
        }
        Event::ChestState(state) => {
            stage_container_view(inventory, state.container(), revision)?;
        }
        Event::FurnaceState(state) => {
            stage_container_view(inventory, state.container(), revision)?;
        }
        Event::ContainerClosed(closed) => {
            // A close naming an unheld container changes nothing: the close
            // tolerance the accepted oracles pin, so a mismatched or stale
            // close never disturbs another kind's live view.
            inventory.retire_container(&closed.container());
        }
        Event::CraftingState(state) => {
            *inventory = inventory.clone().with_crafting_view(state.size(), revision);
        }
        Event::Chat(event) => {
            // The bounded chat window: the confirmed store keeps at most the
            // most recent `CHAT_WINDOW_CAPACITY` accepted chat facts in
            // source order — appending the 33rd evicts the oldest — so the
            // mirror-commit hot path never accumulates chat history for the
            // session lifetime. Eviction rebuilds the store through its
            // checked constructor surface because the frozen store exposes
            // no removal path; every other store semantic is unchanged.
            let mut staged = world_ui.clone().with_chat(event.clone());
            let overflow = staged.chat().len().saturating_sub(CHAT_WINDOW_CAPACITY);
            if overflow > 0 {
                let retained: Vec<ChatEvent> = staged.chat()[overflow..].to_vec();
                staged = WorldUiConfirmed::try_new()?;
                for fact in retained {
                    staged = staged.with_chat(fact);
                }
            }
            *world_ui = staged;
        }
        // The private body, command, placement, combat and personal
        // inventory observations carry no mirror-store identity: they are
        // complete accepted observations their family providers project from
        // the retained observation queue.
        Event::PlayerState(_)
        | Event::CommandRejected(_)
        | Event::PlaceBlockSucceeded(_)
        | Event::CombatHit(_)
        | Event::InventoryState(_) => {}
    }
    Ok(())
}

/// The held content revision of one chunk, if the mirror holds it.
fn held_revision(world: &WorldConfirmed, dimension: Dimension, chunk: ChunkPos) -> Option<&u64> {
    world
        .chunks()
        .get(&(dimension.get(), i64::from(chunk.x()), i64::from(chunk.z())))
}

/// Rejects a spawn naming an identity that is already live: removal precedes
/// reuse, so a live identity can only be replaced through despawn first.
fn reject_live_identity<T: PartialEq>(live: &[(T, Dimension)], id: &T) -> Result<(), ClientError> {
    if live.iter().any(|(held, _)| held == id) {
        return Err(ClientError::InvalidInput);
    }
    Ok(())
}
