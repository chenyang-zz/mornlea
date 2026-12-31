use std::collections::{BTreeMap, BTreeSet};

use domain::{
    self, BlockChange, BlockChanges, BlockChangesParts, ChatEvent, ChatEventParts, ChunkPos,
    CompanionDespawn, CompanionId, CompanionName, CompanionSpawn, CompanionSpawnParts,
    CompanionState, CompanionStateParts, CompanionStates, CompanionStatesParts, ContainerClosed,
    ContainerRef, CraftingState, CraftingStateParts, Dimension, Event, EventRecipient,
    FallingBlockDespawn, FallingBlockDespawnParts, FallingBlockId, FallingBlockSpawn,
    FallingBlockSpawnParts, FallingBlockSpawnRecord, FallingBlockSpawnRecordParts,
    FallingBlockState, FallingBlockStateParts, FallingBlockStateRecord,
    FallingBlockStateRecordParts, ForgetChunks, ForgetChunksParts, HostileDespawn,
    HostileDespawnParts, HostileId, HostileKind, HostileSpawn, HostileSpawnParts,
    HostileSpawnRecord, HostileSpawnRecordParts, HostileState, HostileStateParts,
    HostileStateRecord, HostileStateRecordParts, ItemDrop, ItemDropRemoves, ItemDropRemovesParts,
    ItemDropUpserts, ItemDropUpsertsParts, ItemStack, PassiveDespawn, PassiveDespawnParts,
    PassiveDespawnReason, PassiveDespawnRecord, PassiveId, PassiveKind, PassiveSpawn,
    PassiveSpawnParts, PassiveSpawnRecord, PassiveSpawnRecordParts, PassiveState,
    PassiveStateParts, PassiveStateRecord, PassiveStateRecordParts, PlayerId, PrimedTntDespawn,
    PrimedTntDespawnParts, PrimedTntId, PrimedTntSpawn, PrimedTntSpawnParts, PrimedTntSpawnRecord,
    PrimedTntSpawnRecordParts, PrimedTntState, PrimedTntStateParts, PrimedTntStateRecord,
    PrimedTntStateRecordParts, ProjectileDespawn, ProjectileDespawnParts, ProjectileId,
    ProjectileSpawn, ProjectileSpawnParts, ProjectileSpawnRecord, ProjectileSpawnRecordParts,
    ProjectileState, ProjectileStateParts, ProjectileStateRecord, ProjectileStateRecordParts,
    RemotePlayerDespawn, RemotePlayerSpawn, RemotePlayerSpawnParts, RemotePlayerState,
    RemotePlayerStateParts, RemotePlayerStates, RemotePlayerStatesParts, RoutedEvent,
};

use super::publication::SourceRefusals;
use super::source_acquisition::SourceInputs;
use crate::contracts::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, ChunkKey, ContainerSlots,
    FallingBlockRecord, InventoryRecord, PrimedTntRecord, ProjectileRecord, ServerError,
    SessionKey,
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
mod drops;
use drops::emit_drops;
mod entities;
use entities::{
    emit_falling_blocks, emit_hostiles, emit_passives, emit_primed_tnts, emit_projectiles,
};
mod inventory;
use inventory::{container_event, domain_stack, domain_stacks, inventory_event};

const REMOTE_STATES_CAP: usize = 7;
const COMPANION_STATES_CAP: usize = 4;
const MOB_BATCH_CAP: usize = 64;
const PROJECTILE_BATCH_CAP: usize = 128;
const FALLING_BLOCK_BATCH_CAP: usize = domain::FALLING_BLOCK_BATCH_CAP;
const PRIMED_TNT_BATCH_CAP: usize = domain::PRIMED_TNT_BATCH_CAP;
const DROP_BATCH_CAP: usize = 32;
const BLOCK_CHANGES_CAP: usize = 4_096;
const FORGET_CHUNKS_CAP: usize = 4_096;

#[derive(Default)]
pub(crate) struct TickOutcome {
    pub(crate) source_inputs: Option<SourceInputs>,
    pub(crate) block_batches: Vec<(ChunkKey, u64, u64, Vec<BlockChange>)>,
    pub(crate) resyncs: Vec<(SessionKey, Dimension, ChunkPos)>,
    pub(crate) quiet_passive_removals: BTreeSet<PassiveId>,
    pub(crate) inventory_dirty: BTreeSet<SessionKey>,
    pub(crate) crafting_dirty: BTreeSet<SessionKey>,
}

pub(crate) struct SourceProjection {
    pub(crate) events: Vec<RoutedEvent>,
    pub(crate) refused_sessions: Vec<SessionKey>,
    pub(crate) before_snapshots: usize,
    pub(crate) ordered_refusals: SourceRefusals,
}

struct WorldInputs<'a> {
    actors: &'a [ActorRecord],
    runtimes: &'a BTreeMap<ActorKey, ActorRuntime>,
    entities: &'a Entities,
    speakers: &'a [Speaker],
    tick: u64,
    passive_deaths: &'a BTreeSet<PassiveId>,
}

struct VisibilityInputs<'a> {
    actors: &'a [ActorRecord],
    entities: &'a Entities,
    speakers: &'a [Speaker],
    projectiles: &'a [ProjectileRecord],
    falling_blocks: &'a [FallingBlockRecord],
    primed_tnts: &'a [PrimedTntRecord],
    drops: &'a [ItemDrop],
}

struct Observer {
    session: SessionKey,
    wanted: BTreeSet<ChunkKey>,
    center: Option<ChunkKey>,
    has_actor: bool,
    trusted: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PublicationCategory {
    Snapshot,
    Chunks,
    Companion,
    Hostile,
    Projectile,
    FallingBlock,
    PrimedTnt,
    Passive,
    Remote,
    Drop,
    PlayerRecord,
    Chat,
}

pub(crate) const TRUSTED_OBSERVER_CATEGORIES: [(PublicationCategory, bool); 12] = [
    (PublicationCategory::Snapshot, true),
    (PublicationCategory::Chunks, true),
    (PublicationCategory::Companion, true),
    (PublicationCategory::Hostile, true),
    (PublicationCategory::Projectile, true),
    (PublicationCategory::FallingBlock, true),
    (PublicationCategory::PrimedTnt, true),
    (PublicationCategory::Passive, true),
    (PublicationCategory::Remote, false),
    (PublicationCategory::Drop, false),
    (PublicationCategory::PlayerRecord, false),
    (PublicationCategory::Chat, false),
];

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

fn receives(observer: &Observer, category: PublicationCategory) -> bool {
    !observer.trusted || trusted_observer_receives(category)
}

struct Entities {
    players: Vec<usize>,
    companions: Vec<(CompanionId, usize)>,
    hostiles: Vec<(HostileId, HostileKind, usize)>,
    passives: Vec<(PassiveId, PassiveKind, usize)>,
}

struct Visibility {
    remotes: BTreeMap<PlayerId, SessionKey>,
    companions: BTreeSet<CompanionId>,
    hostiles: BTreeSet<HostileId>,
    passives: BTreeSet<PassiveId>,
    projectiles: BTreeSet<ProjectileId>,
    falling_blocks: BTreeSet<FallingBlockId>,
    primed_tnts: BTreeSet<PrimedTntId>,
    drops: BTreeSet<domain::DropId>,
}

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

struct SourceProjectionWork {
    tick: u64,
    actors: Vec<ActorRecord>,
    entities: Entities,
    inventories: BTreeMap<ActorKey, InventoryRecord>,
    projectiles: Vec<ProjectileRecord>,
    falling_blocks: Vec<FallingBlockRecord>,
    primed_tnts: Vec<PrimedTntRecord>,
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
mod drop_batch_tests;
#[cfg(test)]
mod tests;
