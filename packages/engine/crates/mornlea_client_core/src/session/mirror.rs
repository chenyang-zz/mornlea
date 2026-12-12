//! The confirmed mirror provider: the sole owner of confirmed-revision
//! increments and actor identity resolution.
//!
//! One complete accepted authoritative observation is committed whole or not
//! at all. `commit` first validates the observation's identity — the staging
//! epoch must be the mirror's own epoch and the staged key must name exactly
//! the next confirmed revision — then validates every packet identity and
//! every required prior dimension against the current stores on staged
//! copies, and only the final infallible swap replaces the mirror, increments
//! the revision exactly once and appends the enriched observation. A
//! duplicate, backward, future, malformed, control-family, old-epoch or
//! old-generation observation therefore preserves the prior accepted state
//! in full: no partial mirror and no partial revision are ever published.
//!
//! Identity resolution: a dimensionless state or despawn record (hostile,
//! passive and projectile bodies, remote-player and companion despawns) is
//! matched against exactly one live typed identity; an orphan (no live
//! identity), an ambiguous match (more than one) and an old generation (a
//! chunk history that does not continue, a snapshot at or below the stored
//! content revision, or a container generation a newer generation already
//! replaced) all reject. Removal precedes reuse: a spawn naming an
//! already-live identity is a duplicate, while the same identity may spawn
//! again after its despawn or removal. The legacy Go mirrors silently ignore
//! several of these classes; this checked core rejects them instead, because
//! a silently dropped record inside an accepted observation would publish a
//! frame whose revision attests content the mirror never confirmed.
//!
//! Compatibility boundaries: the optional source tick is preserved exactly
//! from the packet — every semantic event that carries a server tick keeps
//! it and `ForgetChunks`, which carries none, never invents one — and the
//! staged key is adopted verbatim, so the login provider's FIFO staging
//! order is the retained source order. A close naming an unheld container
//! and a forget naming an already-retired chunk commit without changing any
//! store, matching the accepted close/forget tolerance the Go oracles pin.
//! The committed observation queue is bounded by the frozen inbound
//! observation limit and shrinks only through the publication consumption
//! cursor, so no unbounded packet history is retained. The confirmed chat
//! store is bounded the same way: it retains at most the measured chat ring
//! capacity of the most recent accepted chat facts, so no unbounded chat
//! history survives the session lifetime either.

use domain::{
    ChatEvent, ChunkPos, ContainerRef, Dimension, DropId, Event, HostileId, PassiveId, PlayerId,
    ProjectileId,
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
use events::{actor_state_len, check_actor_capacity, stage_event};

/// The confirmed chat window capacity: the measured client capability
/// inventory's `chat_event_ring_capacity` row — value 32, class
/// `existing_fixed_ceiling`, from `packages/client/client/chat.go` line 15
/// (`ChatEventCapacity = 32`) — the same ring bound the chat world-UI
/// provider projects its own window from. Retaining beyond it evicts the
/// oldest accepted fact, so the confirmed store never grows with the session
/// lifetime.
const CHAT_WINDOW_CAPACITY: usize = 32;

/// The confirmed mirror state machine: the mirror beside the bounded queue
/// of committed, not-yet-consumed observations that together form the
/// immutable projection context.
///
/// The provider is built pending for one epoch, admitted once the login
/// exchange completes, and replaced wholesale by the controller on reset.
/// It is the only place the confirmed revision advances: every other owner
/// reads `mirror()` and `observations()` through immutable borrows.
pub struct MirrorProvider {
    mirror: ConfirmedMirror,
    observations: Vec<AcceptedObservation>,
    limits: ClientLimits,
    freshness: SourceFreshness,
}

/// Resolves one dimensionless record against exactly one live typed
/// identity: zero matches is an orphan and more than one is ambiguous.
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

/// Builds one prevalidated resolution entry; the kind and identity tags agree
/// by construction.
fn resolution(
    kind: ActorKind,
    id: ActorId,
    dimension: Dimension,
) -> Result<ResolvedActor, ClientError> {
    ResolvedActor::try_new(kind, id, dimension)
}

/// One identity a staged actor store rebuild removes.
enum ActorRemoval<'a> {
    RemotePlayer(&'a PlayerId),
    Companion(&'a domain::CompanionId),
    Hostile(&'a HostileId),
    Passive(&'a PassiveId),
    Projectile(&'a ProjectileId),
    Drop(&'a DropId),
}

/// Rebuilds the actor store without one identity, preserving every live
/// identity of every other kind.
///
/// The frozen store exposes per-kind builders rather than removals, so a
/// removal rebuilds each kind's list; rebuilding from the whole store — not
/// from the one kind — is what keeps the other kinds' identities live.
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
    for id in actors.drops() {
        if !matches!(removal, ActorRemoval::Drop(removed) if removed == id) {
            staged = staged.with_drop(*id);
        }
    }
    Ok(staged)
}

/// Stages one container view at the confirmed revision it arrives with.
///
/// A newer generation at the same per-chunk position replaces every view the
/// position held — a re-placed container never inherits the old view — and a
/// generation a newer one already replaced is an old-generation observation
/// that rejects.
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

/// The optional server tick one semantic event carries, preserved exactly:
/// the tickless families — the world observations, the container and
/// crafting views, chat and the despawn records that never carried one —
/// stay `None` and no tick is ever invented for them.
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
        | Event::CraftingState(_) => None,
    }
}

/// Charges actual retained allocations; compressed snapshot bytes do not
/// describe the decoded section, palette and packed-word ownership.
pub(crate) fn observation_queue_bytes(
    observations: &Vec<AcceptedObservation>,
) -> Result<usize, ClientError> {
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
    let mut total = storage(observations)?;
    for observation in observations {
        // Committed resolved vectors are normalized through a boxed slice;
        // structural login observations have the checked empty vector.
        add(
            &mut total,
            observation
                .resolved()
                .len()
                .checked_mul(size_of::<ResolvedActor>())
                .ok_or(ClientError::Capacity)?,
        )?;
        add(&mut total, observation.actor_suppression_bytes()?)?;
        use protocol::ServerPacket::*;
        match observation.packet() {
            ChunkSnapshot(snapshot) => {
                add(&mut total, storage(&snapshot.sections)?)?;
                for section in &snapshot.sections {
                    add(&mut total, storage(&section.palette)?)?;
                    add(&mut total, storage(&section.packed)?)?;
                }
            }
            BlockChanges(packet) => add(&mut total, storage(&packet.changes)?)?,
            ForgetChunks(packet) => add(&mut total, storage(&packet.chunks)?)?,
            RemotePlayerStates(packet) => add(&mut total, storage(&packet.players)?)?,
            ItemDropUpserts(packet) => add(&mut total, storage(&packet.drops)?)?,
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
            HandshakeReject(packet) => add(&mut total, packet.message.capacity())?,
            LoginReject(packet) => add(&mut total, packet.message.capacity())?,
            Disconnect(packet) => add(&mut total, packet.message.capacity())?,
            ServerHello(_)
            | LoginSuccess(_)
            | PlayerState(_)
            | CommandRejected(_)
            | KeepAlive(_)
            | RemotePlayerDespawn(_)
            | InventoryState(_)
            | FurnaceState(_)
            | ContainerClosed(_)
            | ChestState(_)
            | CompanionDespawn(_)
            | PlaceBlockSucceeded(_)
            | CraftingState(_)
            | CombatHit(_) => {}
        }
    }
    Ok(total)
}
