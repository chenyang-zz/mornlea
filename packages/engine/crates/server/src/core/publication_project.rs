//! The per-tick publication projection.
//!
//! This module owns the tick-end pass that constructs the visibility and
//! record event families the private player observation does not cover: chunk
//! interest (forget, snapshot, deltas), remote players, companions, mobs,
//! projectiles, item drops, chat addressing, and the owner-only record
//! states. It runs after the viewer and resident commits and before the
//! existing [`Event::PlayerState`] projection, so a session's tick output
//! reads world families first and its private observation last.

use std::collections::{BTreeMap, BTreeSet};

use domain::{
    self, BlockChange, BlockChanges, BlockChangesParts, ChatEvent, ChatEventParts, ChunkPos,
    CompanionDespawn, CompanionId, CompanionName, CompanionSpawn, CompanionSpawnParts,
    CompanionState, CompanionStateParts, CompanionStates, CompanionStatesParts, ContainerClosed,
    ContainerRef, CraftingState, CraftingStateParts, Dimension, Event, EventRecipient,
    ForgetChunks, ForgetChunksParts, HostileDespawn, HostileDespawnParts, HostileId, HostileKind,
    HostileSpawn, HostileSpawnParts, HostileSpawnRecord, HostileSpawnRecordParts, HostileState,
    HostileStateParts, HostileStateRecord, HostileStateRecordParts, ItemDrop, ItemDropRemoves,
    ItemDropRemovesParts, ItemDropUpserts, ItemDropUpsertsParts, ItemStack, PassiveDespawn,
    PassiveDespawnParts, PassiveDespawnReason, PassiveDespawnRecord, PassiveId, PassiveSpawn,
    PassiveSpawnParts, PassiveSpawnRecord, PassiveSpawnRecordParts, PassiveState,
    PassiveStateParts, PassiveStateRecord, PassiveStateRecordParts, PlayerId, ProjectileDespawn,
    ProjectileDespawnParts, ProjectileId, ProjectileSpawn, ProjectileSpawnParts,
    ProjectileSpawnRecord, ProjectileSpawnRecordParts, ProjectileState, ProjectileStateParts,
    ProjectileStateRecord, ProjectileStateRecordParts, RemotePlayerDespawn, RemotePlayerSpawn,
    RemotePlayerSpawnParts, RemotePlayerState, RemotePlayerStateParts, RemotePlayerStates,
    RemotePlayerStatesParts, RoutedEvent,
};

use super::publication::SourceRefusals;
use super::source_acquisition::SourceInputs;
use crate::contracts::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, ChunkKey, ContainerSlots,
    InventoryRecord, ProjectileRecord, ServerError, SessionKey,
};
use crate::core::session_view::SessionView;
use crate::state::{AuthorityState, Speaker};

mod commit;
mod prepare;
mod visibility;
use visibility::{
    apply_resync_requests, classify_entities, observer_of, source_drop_values, visibility_of,
};
pub(crate) use visibility::{position_chunk, wanted_square};
mod terrain;
use terrain::{
    classify_block_batches, emit_block_batches, emit_despawns, emit_forgets, emit_snapshots,
};
mod players;
use players::{emit_companions, emit_remotes};
mod entities;
use entities::{emit_drops, emit_hostiles, emit_passives, emit_projectiles};
mod inventory;
use inventory::{container_event, domain_stack, domain_stacks, inventory_event};

/// Wire record caps the outbound protocol conversion enforces per packet.
/// Visibility families split at these bounds; chunk deltas validate as one
/// whole revision transition before any snapshot can be admitted.
const REMOTE_STATES_CAP: usize = 7;
const COMPANION_STATES_CAP: usize = 4;
const MOB_BATCH_CAP: usize = 64;
const PROJECTILE_BATCH_CAP: usize = 128;
const DROP_BATCH_CAP: usize = 32;
const BLOCK_CHANGES_CAP: usize = 4_096;
const FORGET_CHUNKS_CAP: usize = 4_096;

/// The per-tick captured facts the projection consumes beside the committed
/// residents: block batches grouped per chunk and the provider resync lane.
///
/// Block batches carry `(chunk, base_revision, new_revision, changes)` with
/// the changes ordered by strictly increasing chunk block index; only chunks
/// whose revision advances this tick enter the list.
#[derive(Default)]
pub(crate) struct TickOutcome {
    /// Mid-tick registered source subscriptions; raw phase fixtures have no capture.
    pub(crate) source_inputs: Option<SourceInputs>,
    pub(crate) block_batches: Vec<(ChunkKey, u64, u64, Vec<BlockChange>)>,
    pub(crate) resyncs: Vec<(SessionKey, Dimension, ChunkPos)>,
    /// Tick-local quiet passive removals drained from the tick context:
    /// identities the movement rule terminated below the world floor this
    /// tick. Death settlement never appears here.
    pub(crate) quiet_passive_removals: BTreeSet<PassiveId>,
    /// Tick-local inventory publication intent drained from the tick context:
    /// sessions whose accepted inventory, crafting or container commands
    /// marked their owner state dirty this tick, beside the plain record
    /// diff.
    pub(crate) inventory_dirty: BTreeSet<SessionKey>,
    /// Tick-local crafting identity publication intent drained from the tick
    /// context: sessions whose accepted crafting commands marked their private
    /// grid dirty this tick, beside the plain record diff.
    pub(crate) crafting_dirty: BTreeSet<SessionKey>,
}

/// Recipient-local refusal is ordered before snapshots without changing wire DTOs.
pub(crate) struct SourceProjection {
    pub(crate) events: Vec<RoutedEvent>,
    pub(crate) refused_sessions: Vec<SessionKey>,
    pub(crate) before_snapshots: usize,
    /// Recipient-local network failures retain their preceding snapshot events.
    pub(crate) ordered_refusals: SourceRefusals,
}

/// The shared read-only world facts the per-family emitters consume.
struct WorldInputs<'a> {
    actors: &'a [ActorRecord],
    /// Reset is captured before source clearers run, independently of delivery.
    /// Actor-only fixtures have no runtime and retain the neutral false flag.
    runtimes: &'a BTreeMap<ActorKey, ActorRuntime>,
    entities: &'a Entities,
    speakers: &'a [Speaker],
    tick: u64,
    /// Resident death-settlement passive identities for this tick, derived
    /// once per tick with quiet fall-out removals excluded. Death identity
    /// is observer-independent: a death wins over a simultaneous view exit.
    passive_deaths: &'a BTreeSet<PassiveId>,
}

/// Captured facts shared by early admitted-foot and late selected-foot cuts.
struct VisibilityInputs<'a> {
    actors: &'a [ActorRecord],
    entities: &'a Entities,
    speakers: &'a [Speaker],
    projectiles: &'a [ProjectileRecord],
    drops: &'a [ItemDrop],
}

/// One observer's derived projection inputs for this tick.
struct Observer {
    session: SessionKey,
    /// Captured registered subscription, or the legacy raw Active actor square.
    wanted: BTreeSet<ChunkKey>,
    /// The same captured center orders snapshots even after a late death reset.
    center: Option<ChunkKey>,
    /// Whether the session has an Active player actor this tick.
    has_actor: bool,
    /// Trusted observer: a center subscription without a player actor. Its
    /// families are decided only by `TRUSTED_OBSERVER_CATEGORIES`.
    trusted: bool,
}

/// One publication family, as routed per recipient.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PublicationCategory {
    Snapshot,
    Chunks,
    Companion,
    Hostile,
    Projectile,
    Passive,
    Remote,
    Drop,
    PlayerRecord,
    Chat,
}

/// The single trusted-observer routing table, mirroring Go `publishSession`
/// (`packages/server/server/publication.go:53`). `true` rows are sent to the
/// observer, `false` rows never are. Every publication section consults it.
pub(crate) const TRUSTED_OBSERVER_CATEGORIES: [(PublicationCategory, bool); 10] = [
    // Go: packages/server/server/publication.go:81 (publishSnapshots, no observer branch)
    (PublicationCategory::Snapshot, true),
    // Go: packages/server/server/publication.go:77,81 (publishForget, publishDeltas)
    (PublicationCategory::Chunks, true),
    // Go: packages/server/server/companion_publication.go:173 (SessionWantsChunk only)
    (PublicationCategory::Companion, true),
    // Go: packages/server/server/hostile_publication.go:126 (SessionWantsChunk only)
    (PublicationCategory::Hostile, true),
    // Go: packages/server/server/projectile_publication.go:129 (SessionWantsChunk only)
    (PublicationCategory::Projectile, true),
    // Go: packages/server/server/passive_publication.go:152 (SessionWantsChunk only)
    (PublicationCategory::Passive, true),
    // Go: packages/server/server/player_publication.go:123-124 (receiver must be a Ready player)
    (PublicationCategory::Remote, false),
    // Go: packages/server/server/drop_publication.go:15 (observer skipped)
    (PublicationCategory::Drop, false),
    // Go: packages/server/server/publication.go:181,192,206,223,237 (owner session filters)
    (PublicationCategory::PlayerRecord, false),
    // Go: packages/server/server/publication.go:112-113 (whole chat block skipped)
    (PublicationCategory::Chat, false),
];

/// Looks up one row of `TRUSTED_OBSERVER_CATEGORIES`.
pub(crate) const fn trusted_observer_receives(category: PublicationCategory) -> bool {
    let mut index = 0;
    while index < TRUSTED_OBSERVER_CATEGORIES.len() {
        let (row, sent) = TRUSTED_OBSERVER_CATEGORIES[index];
        if row as u8 == category as u8 {
            return sent;
        }
        index += 1;
    }
    false
}

/// Players keep their own family rules; a trusted observer follows the table.
fn receives(observer: &Observer, category: PublicationCategory) -> bool {
    !observer.trusted || trusted_observer_receives(category)
}

/// The classified resident entity sets the visibility families diff against.
struct Entities {
    /// Active player actor indices.
    players: Vec<usize>,
    /// Active overworld companions by ascending identity.
    companions: Vec<(CompanionId, usize)>,
    /// Active overworld hostiles by ascending identity.
    hostiles: Vec<(HostileId, HostileKind, usize)>,
    /// Active overworld passives by ascending identity.
    passives: Vec<(PassiveId, usize)>,
}

/// One observer's new visible identity sets for this tick.
struct Visibility {
    remotes: BTreeMap<PlayerId, SessionKey>,
    companions: BTreeSet<CompanionId>,
    hostiles: BTreeSet<HostileId>,
    passives: BTreeSet<PassiveId>,
    projectiles: BTreeSet<ProjectileId>,
    drops: BTreeSet<domain::DropId>,
}

/// Derives the deterministic published name of one companion identity.
///
/// The authority owns no persisted companion name, so every publication
/// address derives one: `companion-` plus the lowercase hex of the identity's
/// first eight bytes. The form is fixed-length, canonical (no whitespace, no
/// control character, well inside the thirty-two scalar cap) and stable for
/// one identity across ticks. Configured companions publish their configured
/// chat name instead; this derived form stays the fallback for unconfigured
/// entity fixtures only.
pub(crate) fn companion_display_name(id: CompanionId) -> Option<CompanionName> {
    const PREFIX: &str = "companion-";
    let mut text = String::with_capacity(PREFIX.len() + 16);
    text.push_str(PREFIX);
    for byte in &id.bytes()[..8] {
        text.push_str(&format!("{byte:02x}"));
    }
    CompanionName::try_from_canonical(text).ok()
}

mod encoded;
pub(crate) use encoded::{EncodedSourceProjection, EncodedSourceProjectionWork};

/// Captured recipient books stay with the original committed projection until completion.
struct SourceProjectionWork {
    tick: u64,
    actors: Vec<ActorRecord>,
    entities: Entities,
    inventories: BTreeMap<ActorKey, InventoryRecord>,
    projectiles: Vec<ProjectileRecord>,
    drops: Vec<ItemDrop>,
    speakers: Vec<Speaker>,
    observers: Vec<Observer>,
    invalidated_containers: BTreeMap<SessionKey, ContainerRef>,
    views: BTreeMap<SessionKey, SessionView>,
    view_list: Vec<SessionView>,
    early_visibilities: Vec<Visibility>,
    passive_deaths: BTreeSet<PassiveId>,
    deltas: Vec<Vec<BlockChanges>>,
    refused_sessions: Vec<SessionKey>,
    early: Vec<RoutedEvent>,
}

#[cfg(test)]
mod tests;
