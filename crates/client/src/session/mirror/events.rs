use super::*;

pub(super) fn actor_state_len(event: &Event) -> Option<usize> {
    match event {
        Event::HostileState(states) => Some(states.states().len()),
        Event::PassiveState(states) => Some(states.states().len()),
        Event::ProjectileState(states) => Some(states.states().len()),
        Event::FallingBlockState(states) => Some(states.states().len()),
        Event::PrimedTntState(states) => Some(states.states().len()),
        _ => None,
    }
}

pub(super) fn is_world_event(event: &Event) -> bool {
    matches!(
        event,
        Event::ChunkSnapshot(_) | Event::BlockChanges(_) | Event::ForgetChunks(_)
    )
}

pub(super) fn touches_actor_freshness(event: &Event) -> bool {
    matches!(
        event,
        Event::RemotePlayerSpawn(_)
            | Event::RemotePlayerStates(_)
            | Event::RemotePlayerDespawn(_)
            | Event::CompanionSpawn(_)
            | Event::CompanionStates(_)
            | Event::CompanionDespawn(_)
            | Event::HostileSpawn(_)
            | Event::HostileState(_)
            | Event::HostileDespawn(_)
            | Event::PassiveSpawn(_)
            | Event::PassiveState(_)
            | Event::PassiveDespawn(_)
            | Event::ProjectileSpawn(_)
            | Event::ProjectileState(_)
            | Event::ProjectileDespawn(_)
            | Event::FallingBlockSpawn(_)
            | Event::FallingBlockState(_)
            | Event::FallingBlockDespawn(_)
            | Event::PrimedTntSpawn(_)
            | Event::PrimedTntState(_)
            | Event::PrimedTntDespawn(_)
    )
}

pub(super) fn check_actor_capacity(
    actors: &ActorConfirmed,
    limits: &ClientLimits,
) -> Result<(), ClientError> {
    let counts = [
        (actors.remote_players().len(), limits.family_records()),
        (actors.hostiles().len(), 64),
        (actors.passives().len(), 32),
        (actors.projectiles().len(), 128),
        (
            actors.falling_blocks().len(),
            domain::MAX_RESIDENT_FALLING_BLOCKS,
        ),
        (actors.primed_tnts().len(), domain::MAX_RESIDENT_PRIMED_TNT),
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

pub(super) fn apply_world_event(
    event: &Event,
    world: &mut WorldConfirmed,
    limits: &ClientLimits,
) -> Result<(), ClientError> {
    match event {
        Event::ChunkSnapshot(snapshot) => {
            let dimension = snapshot.dimension();
            let chunk = snapshot.chunk();
            if let Some(stored) = held_revision(world, dimension, chunk)
                && snapshot.revision() <= *stored
            {
                return Err(ClientError::InvalidInput);
            }
            world.apply_snapshot(snapshot, limits)?;
        }
        Event::BlockChanges(batch) => {
            let dimension = batch.dimension();
            let chunk = batch.chunk();
            let stored = held_revision(world, dimension, chunk).ok_or(ClientError::InvalidInput)?;
            if batch.base_revision() != *stored {
                return Err(ClientError::InvalidInput);
            }
            world.apply_changes(batch, limits)?;
        }
        Event::ForgetChunks(forget) => {
            for chunk in forget.chunks() {
                world.remove_chunk(forget.dimension(), *chunk);
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn stage_actor_event(
    event: &Event,
    actors: &ActorConfirmed,
    limits: &ClientLimits,
    resolved: &mut Vec<ResolvedActor>,
) -> Result<Option<ActorConfirmed>, ClientError> {
    let next = match event {
        Event::RemotePlayerSpawn(spawn) => {
            reject_live_identity(actors.remote_players(), &spawn.player_id())?;
            Some(
                actors
                    .clone()
                    .with_remote_player(spawn.player_id(), spawn.dimension()),
            )
        }
        Event::RemotePlayerDespawn(despawn) => {
            let dimension = resolve_dimensioned(actors.remote_players(), &despawn.player_id())?;
            resolved.push(resolution(
                ActorKind::RemotePlayer,
                ActorId::RemotePlayer(despawn.player_id()),
                dimension,
            )?);
            Some(without(
                actors,
                ActorRemoval::RemotePlayer(&despawn.player_id()),
            )?)
        }
        Event::RemotePlayerStates(states) => {
            for state in states.states() {
                let dimension = resolve_dimensioned(actors.remote_players(), &state.player_id())?;
                if state.dimension() != dimension {
                    return Err(ClientError::InvalidInput);
                }
            }
            None
        }
        Event::CompanionSpawn(spawn) => {
            reject_live_identity(actors.companions(), &spawn.id())?;
            Some(actors.clone().with_companion(spawn.id(), spawn.dimension()))
        }
        Event::CompanionStates(states) => {
            for state in states.states() {
                let dimension = resolve_dimensioned(actors.companions(), &state.id())?;
                if state.dimension() != dimension {
                    return Err(ClientError::InvalidInput);
                }
            }
            None
        }
        Event::CompanionDespawn(despawn) => {
            let dimension = resolve_dimensioned(actors.companions(), &despawn.id())?;
            resolved.push(resolution(
                ActorKind::Companion,
                ActorId::Companion(despawn.id()),
                dimension,
            )?);
            Some(without(actors, ActorRemoval::Companion(&despawn.id()))?)
        }
        Event::HostileSpawn(spawn) => {
            let mut staged = actors.clone();
            for record in spawn.spawns() {
                reject_live_identity(staged.hostiles(), &record.id())?;
                staged = staged.with_hostile(record.id(), record.dimension());
            }
            Some(staged)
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
            None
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
            Some(staged)
        }
        Event::PassiveSpawn(spawn) => {
            let mut staged = actors.clone();
            for record in spawn.spawns() {
                reject_live_identity(staged.passives(), &record.id())?;
                staged = staged.with_passive(record.id(), record.dimension());
            }
            Some(staged)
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
            None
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
            Some(staged)
        }
        Event::ProjectileSpawn(spawn) => {
            let mut staged = actors.clone();
            for record in spawn.spawns() {
                reject_live_identity(staged.projectiles(), &record.id())?;
                staged = staged.with_projectile(record.id(), record.dimension());
            }
            Some(staged)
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
            None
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
            Some(staged)
        }
        Event::FallingBlockSpawn(spawn) => {
            let mut staged = actors.clone();
            for record in spawn.spawns() {
                reject_live_identity(staged.falling_blocks(), &record.id())?;
                staged = staged.with_falling_block(record.id(), record.dimension());
            }
            Some(staged)
        }
        Event::FallingBlockState(states) => {
            for record in states.states() {
                let dimension = resolve_dimensioned(actors.falling_blocks(), &record.id())?;
                resolved.push(resolution(
                    ActorKind::FallingBlock,
                    ActorId::FallingBlock(record.id()),
                    dimension,
                )?);
            }
            None
        }
        Event::FallingBlockDespawn(despawn) => {
            for id in despawn.ids() {
                let dimension = resolve_dimensioned(actors.falling_blocks(), id)?;
                resolved.push(resolution(
                    ActorKind::FallingBlock,
                    ActorId::FallingBlock(*id),
                    dimension,
                )?);
            }
            let mut staged = actors.clone();
            for id in despawn.ids() {
                staged = without(&staged, ActorRemoval::FallingBlock(id))?;
            }
            Some(staged)
        }
        Event::PrimedTntSpawn(spawn) => {
            let mut staged = actors.clone();
            for record in spawn.spawns() {
                reject_live_identity(staged.primed_tnts(), &record.id())?;
                staged = staged.with_primed_tnt(record.id(), record.dimension());
            }
            Some(staged)
        }
        Event::PrimedTntState(states) => {
            for record in states.states() {
                let dimension = resolve_dimensioned(actors.primed_tnts(), &record.id())?;
                resolved.push(resolution(
                    ActorKind::PrimedTnt,
                    ActorId::PrimedTnt(record.id()),
                    dimension,
                )?);
            }
            None
        }
        Event::PrimedTntDespawn(despawn) => {
            for id in despawn.ids() {
                let dimension = resolve_dimensioned(actors.primed_tnts(), id)?;
                resolved.push(resolution(
                    ActorKind::PrimedTnt,
                    ActorId::PrimedTnt(*id),
                    dimension,
                )?);
            }
            let mut staged = actors.clone();
            for id in despawn.ids() {
                staged = without(&staged, ActorRemoval::PrimedTnt(id))?;
            }
            Some(staged)
        }
        Event::ItemDropUpserts(upserts) => {
            let mut staged = actors.clone();
            for drop in upserts.drops() {
                if !staged.drops().contains(&drop.id()) {
                    staged = staged.with_drop(drop.id());
                }
            }
            Some(staged)
        }
        Event::ItemDropRemoves(removes) => {
            for id in removes.ids() {
                if !actors.drops().contains(id) {
                    return Err(ClientError::InvalidInput);
                }
            }
            let mut staged = actors.clone();
            for id in removes.ids() {
                staged = without(&staged, ActorRemoval::Drop(id))?;
            }
            Some(staged)
        }
        _ => None,
    };
    if let Some(ref staged) = next {
        check_actor_capacity(staged, limits)?;
    }
    Ok(next)
}

pub(super) fn stage_inventory_event(
    event: &Event,
    inventory: &InventoryConfirmed,
    revision: ConfirmedRevision,
) -> Result<Option<InventoryConfirmed>, ClientError> {
    match event {
        Event::ChestState(state) => {
            let mut staged = inventory.clone();
            stage_container_view(&mut staged, state.container(), revision)?;
            Ok(Some(staged))
        }
        Event::FurnaceState(state) => {
            let mut staged = inventory.clone();
            stage_container_view(&mut staged, state.container(), revision)?;
            Ok(Some(staged))
        }
        Event::ContainerClosed(closed) => {
            let mut staged = inventory.clone();
            staged.retire_container(&closed.container());
            Ok(Some(staged))
        }
        Event::CraftingState(state) => Ok(Some(
            inventory.clone().with_crafting_view(state.size(), revision),
        )),
        Event::ItemCooldown(cooldown) => {
            let mut staged = inventory.clone();
            staged.apply_cooldown(cooldown)?;
            Ok(Some(staged))
        }
        _ => Ok(None),
    }
}

pub(super) fn stage_world_ui_event(
    event: &Event,
    world_ui: &WorldUiConfirmed,
) -> Result<Option<WorldUiConfirmed>, ClientError> {
    let Event::Chat(event) = event else {
        return Ok(None);
    };
    let mut staged = world_ui.clone().with_chat(event.clone());
    let overflow = staged.chat().len().saturating_sub(CHAT_WINDOW_CAPACITY);
    if overflow > 0 {
        let retained: Vec<ChatEvent> = staged.chat()[overflow..].to_vec();
        staged = WorldUiConfirmed::try_new()?;
        for fact in retained {
            staged = staged.with_chat(fact);
        }
    }
    Ok(Some(staged))
}

fn held_revision(world: &WorldConfirmed, dimension: Dimension, chunk: ChunkPos) -> Option<&u64> {
    world
        .chunks()
        .get(&(dimension.get(), i64::from(chunk.x()), i64::from(chunk.z())))
}

fn reject_live_identity<T: PartialEq>(live: &[(T, Dimension)], id: &T) -> Result<(), ClientError> {
    if live.iter().any(|(held, _)| held == id) {
        return Err(ClientError::InvalidInput);
    }
    Ok(())
}
