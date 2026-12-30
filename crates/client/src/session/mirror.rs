use domain::{
    ChatEvent, ChunkPos, ContainerRef, Dimension, DropId, Event, FallingBlockId, HostileId,
    PassiveId, PlayerId, PrimedTntId, ProjectileId,
};

use crate::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, ObservationKey, SessionEpoch, SessionPhase,
};
use crate::presentation::frame::{ActorId, ActorKind};
use crate::presentation::{AcceptedObservation, PublicationConsumption, ResolvedActor};
use crate::session::{
    ActorConfirmed, ConfirmedMirror, ConfirmedMirrorParts, InventoryConfirmed, WorldConfirmed,
    WorldUiConfirmed,
};

mod freshness;
mod provider;
use freshness::SourceFreshness;
mod events;
use events::{
    actor_state_len, apply_world_event, check_actor_capacity, is_world_event, stage_actor_event,
    stage_inventory_event, stage_world_ui_event, touches_actor_freshness,
};

const CHAT_WINDOW_CAPACITY: usize = 32;

/// The confirmed mirror state machine: the mirror beside the bounded queue
/// of committed, not-yet-consumed observations.
pub struct MirrorProvider {
    mirror: ConfirmedMirror,
    observations: Vec<AcceptedObservation>,
    limits: ClientLimits,
    freshness: SourceFreshness,
}

fn resolve_dimensioned<T: PartialEq>(
    live: &[(T, Dimension)],
    id: &T,
) -> Result<Dimension, ClientError> {
    let mut matches = live.iter().filter(|(held, _)| held == id);
    let (_, dimension) = matches.next().ok_or(ClientError::InvalidInput)?;
    if matches.next().is_some() {
        return Err(ClientError::InvalidInput);
    }
    Ok(*dimension)
}

fn resolution(
    kind: ActorKind,
    id: ActorId,
    dimension: Dimension,
) -> Result<ResolvedActor, ClientError> {
    ResolvedActor::try_new(kind, id, dimension)
}

enum ActorRemoval<'a> {
    RemotePlayer(&'a PlayerId),
    Companion(&'a domain::CompanionId),
    Hostile(&'a HostileId),
    Passive(&'a PassiveId),
    Projectile(&'a ProjectileId),
    FallingBlock(&'a FallingBlockId),
    PrimedTnt(&'a PrimedTntId),
    Drop(&'a DropId),
}

fn without(
    actors: &ActorConfirmed,
    removal: ActorRemoval<'_>,
) -> Result<ActorConfirmed, ClientError> {
    let mut staged = ActorConfirmed::try_new()?;
    for (id, dimension) in actors.remote_players() {
        if !matches!(removal, ActorRemoval::RemotePlayer(removed) if removed == id) {
            staged = staged.with_remote_player(*id, *dimension);
        }
    }
    for (id, dimension) in actors.companions() {
        if !matches!(removal, ActorRemoval::Companion(removed) if removed == id) {
            staged = staged.with_companion(*id, *dimension);
        }
    }
    for (id, dimension) in actors.hostiles() {
        if !matches!(removal, ActorRemoval::Hostile(removed) if removed == id) {
            staged = staged.with_hostile(*id, *dimension);
        }
    }
    for (id, dimension) in actors.passives() {
        if !matches!(removal, ActorRemoval::Passive(removed) if removed == id) {
            staged = staged.with_passive(*id, *dimension);
        }
    }
    for (id, dimension) in actors.projectiles() {
        if !matches!(removal, ActorRemoval::Projectile(removed) if removed == id) {
            staged = staged.with_projectile(*id, *dimension);
        }
    }
    for (id, dimension) in actors.falling_blocks() {
        if !matches!(removal, ActorRemoval::FallingBlock(removed) if removed == id) {
            staged = staged.with_falling_block(*id, *dimension);
        }
    }
    for (id, dimension) in actors.primed_tnts() {
        if !matches!(removal, ActorRemoval::PrimedTnt(removed) if removed == id) {
            staged = staged.with_primed_tnt(*id, *dimension);
        }
    }
    for id in actors.drops() {
        if !matches!(removal, ActorRemoval::Drop(removed) if removed == id) {
            staged = staged.with_drop(*id);
        }
    }
    Ok(staged)
}

fn stage_container_view(
    inventory: &mut InventoryConfirmed,
    reference: ContainerRef,
    revision: ConfirmedRevision,
) -> Result<(), ClientError> {
    for (held, _) in inventory.containers() {
        if held.kind() == reference.kind()
            && held.chunk() == reference.chunk()
            && held.slot() == reference.slot()
            && held.generation() > reference.generation()
        {
            return Err(ClientError::InvalidInput);
        }
    }
    let mut staged = inventory.clone();
    for (held, _) in inventory.containers() {
        if held.kind() == reference.kind()
            && held.chunk() == reference.chunk()
            && held.slot() == reference.slot()
        {
            staged.retire_container(held);
        }
    }
    *inventory = staged.with_container_view(reference, revision);
    Ok(())
}

fn source_tick(event: &Event) -> Option<u64> {
    match event {
        Event::RemotePlayerSpawn(event) => Some(event.server_tick()),
        Event::RemotePlayerStates(event) => Some(event.server_tick()),
        Event::CompanionSpawn(event) => Some(event.server_tick()),
        Event::CompanionStates(event) => Some(event.server_tick()),
        Event::HostileSpawn(event) => Some(event.server_tick()),
        Event::HostileState(event) => Some(event.server_tick()),
        Event::HostileDespawn(event) => Some(event.server_tick()),
        Event::PassiveSpawn(event) => Some(event.server_tick()),
        Event::PassiveState(event) => Some(event.server_tick()),
        Event::PassiveDespawn(event) => Some(event.server_tick()),
        Event::ProjectileSpawn(event) => Some(event.server_tick()),
        Event::ProjectileState(event) => Some(event.server_tick()),
        Event::ProjectileDespawn(event) => Some(event.server_tick()),
        Event::FallingBlockSpawn(event) => Some(event.server_tick()),
        Event::FallingBlockState(event) => Some(event.server_tick()),
        Event::FallingBlockDespawn(event) => Some(event.server_tick()),
        Event::PrimedTntSpawn(event) => Some(event.server_tick()),
        Event::PrimedTntState(event) => Some(event.server_tick()),
        Event::PrimedTntDespawn(event) => Some(event.server_tick()),
        Event::ItemDropUpserts(event) => Some(event.server_tick()),
        Event::ItemDropRemoves(event) => Some(event.server_tick()),
        Event::PlayerState(event) => Some(event.server_tick()),
        Event::CombatHit(event) => Some(event.server_tick()),
        Event::ChunkSnapshot(_)
        | Event::BlockChanges(_)
        | Event::ForgetChunks(_)
        | Event::CommandRejected(_)
        | Event::RemotePlayerDespawn(_)
        | Event::InventoryState(_)
        | Event::FurnaceState(_)
        | Event::ContainerClosed(_)
        | Event::ChestState(_)
        | Event::Chat(_)
        | Event::CompanionDespawn(_)
        | Event::PlaceBlockSucceeded(_)
        | Event::CraftingState(_)
        | Event::ItemCooldown(_) => None,
    }
}

pub(super) enum ObservationPushPlan {
    ReuseBacking,
    SwapEmpty(Vec<AcceptedObservation>),
    GrowTo(usize),
}

pub(super) fn plan_observation_push(
    observations: &Vec<AcceptedObservation>,
    added: &AcceptedObservation,
    limit: usize,
) -> Result<ObservationPushPlan, ClientError> {
    let elem_size = std::mem::size_of::<AcceptedObservation>();
    let mut dynamic = observation_dynamic_bytes(added)?;
    for existing in observations {
        dynamic = dynamic
            .checked_add(observation_dynamic_bytes(existing)?)
            .ok_or(ClientError::Capacity)?;
    }
    if observations.len() < observations.capacity() {
        let backing = observations
            .capacity()
            .checked_mul(elem_size)
            .ok_or(ClientError::Capacity)?;
        if backing.checked_add(dynamic).ok_or(ClientError::Capacity)? > limit {
            return Err(ClientError::Capacity);
        }
        return Ok(ObservationPushPlan::ReuseBacking);
    }
    if observations.is_empty() {
        let mut grown = Vec::<AcceptedObservation>::new();
        grown.try_reserve(1).map_err(|_| ClientError::Capacity)?;
        let backing = grown
            .capacity()
            .checked_mul(elem_size)
            .ok_or(ClientError::Capacity)?;
        if backing.checked_add(dynamic).ok_or(ClientError::Capacity)? > limit {
            return Err(ClientError::Capacity);
        }
        return Ok(ObservationPushPlan::SwapEmpty(grown));
    }
    let next_cap = observations
        .capacity()
        .checked_mul(2)
        .ok_or(ClientError::Capacity)?;
    let backing = next_cap
        .checked_mul(elem_size)
        .ok_or(ClientError::Capacity)?;
    if backing.checked_add(dynamic).ok_or(ClientError::Capacity)? > limit {
        return Err(ClientError::Capacity);
    }
    Ok(ObservationPushPlan::GrowTo(next_cap))
}

pub(super) fn apply_observation_push(
    observations: &mut Vec<AcceptedObservation>,
    plan: ObservationPushPlan,
    committed: AcceptedObservation,
) -> Result<(), ClientError> {
    match plan {
        ObservationPushPlan::ReuseBacking => {
            observations.push(committed);
        }
        ObservationPushPlan::SwapEmpty(mut grown) => {
            grown.push(committed);
            *observations = grown;
        }
        ObservationPushPlan::GrowTo(next_cap) => {
            observations
                .try_reserve_exact(next_cap - observations.len())
                .map_err(|_| ClientError::Capacity)?;
            observations.push(committed);
        }
    }
    Ok(())
}

pub(crate) fn observation_queue_bytes(
    observations: &Vec<AcceptedObservation>,
) -> Result<usize, ClientError> {
    let mut total = observations
        .capacity()
        .checked_mul(std::mem::size_of::<AcceptedObservation>())
        .ok_or(ClientError::Capacity)?;
    for observation in observations {
        total = total
            .checked_add(observation_dynamic_bytes(observation)?)
            .ok_or(ClientError::Capacity)?;
    }
    Ok(total)
}

fn observation_dynamic_bytes(observation: &AcceptedObservation) -> Result<usize, ClientError> {
    use std::mem::size_of;
    fn storage<T>(values: &Vec<T>) -> Result<usize, ClientError> {
        values
            .capacity()
            .checked_mul(size_of::<T>())
            .ok_or(ClientError::Capacity)
    }
    fn add(total: &mut usize, bytes: usize) -> Result<(), ClientError> {
        *total = total.checked_add(bytes).ok_or(ClientError::Capacity)?;
        Ok(())
    }
    let mut total = observation
        .resolved()
        .len()
        .checked_mul(size_of::<ResolvedActor>())
        .ok_or(ClientError::Capacity)?;
    add(&mut total, observation.actor_suppression_bytes()?)?;
    use protocol::ServerPacket::*;
    match observation.packet() {
        ChunkSnapshot(snapshot) => {
            add(&mut total, storage(&snapshot.sections)?)?;
            for section in &snapshot.sections {
                add(&mut total, storage(&section.palette)?)?;
                add(&mut total, storage(&section.packed)?)?;
            }
            add(&mut total, storage(&snapshot.biomes)?)?;
            for biome in &snapshot.biomes {
                if let protocol::BiomeSectionData::Dense(cells) = biome {
                    add(&mut total, storage(cells)?)?;
                }
            }
        }
        BlockChanges(packet) => add(&mut total, storage(&packet.changes)?)?,
        ForgetChunks(packet) => add(&mut total, storage(&packet.chunks)?)?,
        RemotePlayerStates(packet) => add(&mut total, storage(&packet.players)?)?,
        ItemDropUpserts(packet) => {
            add(&mut total, storage(&packet.drops)?)?;
            for drop in &packet.drops {
                add(&mut total, arc_components_bytes(drop.components.as_deref()))?;
            }
        }
        ItemDropRemoves(packet) => add(&mut total, storage(&packet.ids)?)?,
        CompanionStates(packet) => add(&mut total, storage(&packet.states)?)?,
        HostileSpawn(packet) => add(&mut total, storage(&packet.spawns)?)?,
        HostileState(packet) => add(&mut total, storage(&packet.states)?)?,
        HostileDespawn(packet) => add(&mut total, storage(&packet.ids)?)?,
        PassiveSpawn(packet) => add(&mut total, storage(&packet.spawns)?)?,
        PassiveState(packet) => add(&mut total, storage(&packet.states)?)?,
        PassiveDespawn(packet) => add(&mut total, storage(&packet.despawns)?)?,
        ProjectileSpawn(packet) => add(&mut total, storage(&packet.spawns)?)?,
        ProjectileState(packet) => add(&mut total, storage(&packet.states)?)?,
        ProjectileDespawn(packet) => add(&mut total, storage(&packet.ids)?)?,
        FallingBlockSpawn(packet) => add(&mut total, storage(&packet.spawns)?)?,
        FallingBlockState(packet) => add(&mut total, storage(&packet.states)?)?,
        FallingBlockDespawn(packet) => add(&mut total, storage(&packet.ids)?)?,
        PrimedTntSpawn(packet) => add(&mut total, storage(&packet.spawns)?)?,
        PrimedTntState(packet) => add(&mut total, storage(&packet.states)?)?,
        PrimedTntDespawn(packet) => add(&mut total, storage(&packet.ids)?)?,
        RemotePlayerSpawn(packet) => add(&mut total, packet.display_name.capacity())?,
        CompanionSpawn(packet) => add(&mut total, packet.name.capacity())?,
        ChatEvent(packet) => {
            for text in [
                &packet.player_name,
                &packet.companion_name,
                &packet.command,
                &packet.speech,
            ] {
                add(&mut total, text.capacity())?;
            }
        }
        LoginReject(packet) => add(&mut total, packet.message.capacity())?,
        Disconnect(packet) => add(&mut total, packet.message.capacity())?,
        InventoryState(packet) => {
            for stack in packet
                .hotbar
                .iter()
                .chain(&packet.backpack)
                .chain(&packet.armor)
                .chain(std::iter::once(&packet.carried))
            {
                add(&mut total, arc_components_bytes(stack.components()))?;
            }
        }
        FurnaceState(packet) => {
            for stack in [&packet.input, &packet.fuel, &packet.output] {
                add(&mut total, arc_components_bytes(stack.components()))?;
            }
        }
        ChestState(packet) => {
            for stack in &packet.items {
                add(&mut total, arc_components_bytes(stack.components()))?;
            }
        }
        CraftingState(packet) => {
            for stack in packet.slots.iter().chain(std::iter::once(&packet.output)) {
                add(&mut total, arc_components_bytes(stack.components()))?;
            }
        }
        ItemCooldown(packet) => {
            add(&mut total, packet.group.heap_bytes_estimate())?;
        }
        LoginSuccess(_)
        | PlayerState(_)
        | CommandRejected(_)
        | KeepAlive(_)
        | RemotePlayerDespawn(_)
        | ContainerClosed(_)
        | CompanionDespawn(_)
        | PlaceBlockSucceeded(_)
        | CombatHit(_) => {}
    }
    Ok(total)
}

fn arc_components_bytes(components: Option<&domain::ItemComponents>) -> usize {
    components.map_or(0, |data| {
        2 * std::mem::size_of::<usize>() + data.heap_bytes_estimate()
    })
}
