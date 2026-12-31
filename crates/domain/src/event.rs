mod chat;
mod falling_blocks;
mod inventory;
mod locomotion;
mod mobs;
mod objects;
mod outcome;
mod people;
mod player;
mod primed_tnt;
mod world;

pub use chat::{ChatBody, ChatEvent, ChatEventParts, CompanionSpeaker, TaskFailure, TaskState};
pub use falling_blocks::{
    FALLING_BLOCK_BATCH_CAP, FallingBlockDespawn, FallingBlockDespawnParts, FallingBlockSpawn,
    FallingBlockSpawnParts, FallingBlockSpawnRecord, FallingBlockSpawnRecordParts,
    FallingBlockState, FallingBlockStateParts, FallingBlockStateRecord,
    FallingBlockStateRecordParts, MAX_RESIDENT_FALLING_BLOCKS,
};
pub use inventory::{
    ChestState, ChestStateParts, ContainerClosed, CraftingSize, CraftingState, CraftingStateParts,
    FurnaceState, FurnaceStateParts, InventoryState, InventoryStateParts, ItemCooldown,
};
pub use locomotion::{
    LocomotionState, LocomotionStateParts, MAX_NO_JUMP_DELAY, MAX_SPRINT_TRIGGER, PlayerPose,
};
pub use mobs::{
    HostileDespawn, HostileDespawnParts, HostileKind, HostileSpawn, HostileSpawnParts,
    HostileSpawnRecord, HostileSpawnRecordParts, HostileState, HostileStateParts,
    HostileStateRecord, HostileStateRecordParts, PassiveDespawn, PassiveDespawnParts,
    PassiveDespawnReason, PassiveDespawnRecord, PassiveKind, PassiveSpawn, PassiveSpawnParts,
    PassiveSpawnRecord, PassiveSpawnRecordParts, PassiveState, PassiveStateParts,
    PassiveStateRecord, PassiveStateRecordParts,
};
pub use objects::{
    ItemDrop, ItemDropParts, ItemDropRemoves, ItemDropRemovesParts, ItemDropUpserts,
    ItemDropUpsertsParts, MAX_RESIDENT_PROJECTILES, ProjectileDespawn, ProjectileDespawnParts,
    ProjectileKind, ProjectileSpawn, ProjectileSpawnParts, ProjectileSpawnRecord,
    ProjectileSpawnRecordParts, ProjectileState, ProjectileStateParts, ProjectileStateRecord,
    ProjectileStateRecordParts,
};
pub use outcome::{CombatHit, CombatTarget, CommandRejection, PlacementSuccess, RejectReason};
pub use people::{
    CompanionDespawn, CompanionSpawn, CompanionSpawnParts, CompanionState, CompanionStateParts,
    CompanionStates, CompanionStatesParts, RemotePlayerDespawn, RemotePlayerSpawn,
    RemotePlayerSpawnParts, RemotePlayerState, RemotePlayerStateParts, RemotePlayerStates,
    RemotePlayerStatesParts,
};
pub use player::{
    ActiveMining, ActiveMiningParts, MiningState, MiningStateParts, MotionState, MotionStateParts,
    PlayerState, PlayerStateParts, Season, SurvivalState, SurvivalStateParts, Weather, WorldState,
    WorldStateParts, day_arc_ticks, effective_day_phase, year_phase_from_season,
};
pub use primed_tnt::{
    MAX_RESIDENT_PRIMED_TNT, PRIMED_TNT_BATCH_CAP, PrimedTntDespawn, PrimedTntDespawnParts,
    PrimedTntSpawn, PrimedTntSpawnParts, PrimedTntSpawnRecord, PrimedTntSpawnRecordParts,
    PrimedTntState, PrimedTntStateParts, PrimedTntStateRecord, PrimedTntStateRecordParts,
};
pub use world::{
    BlockChange, BlockChanges, BlockChangesParts, ChunkSnapshot, ChunkSnapshotParts, ForgetChunks,
    ForgetChunksParts,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    ChunkSnapshot(ChunkSnapshot),
    BlockChanges(BlockChanges),
    ForgetChunks(ForgetChunks),
    PlayerState(PlayerState),
    CommandRejected(CommandRejection),
    RemotePlayerSpawn(RemotePlayerSpawn),
    RemotePlayerDespawn(RemotePlayerDespawn),
    RemotePlayerStates(RemotePlayerStates),
    InventoryState(InventoryState),
    ItemDropUpserts(ItemDropUpserts),
    ItemDropRemoves(ItemDropRemoves),
    FurnaceState(FurnaceState),
    ContainerClosed(ContainerClosed),
    ChestState(ChestState),
    Chat(ChatEvent),
    CompanionSpawn(CompanionSpawn),
    CompanionStates(CompanionStates),
    CompanionDespawn(CompanionDespawn),
    PlaceBlockSucceeded(PlacementSuccess),
    CraftingState(CraftingState),
    HostileSpawn(HostileSpawn),
    HostileState(HostileState),
    HostileDespawn(HostileDespawn),
    CombatHit(CombatHit),
    PassiveSpawn(PassiveSpawn),
    PassiveState(PassiveState),
    PassiveDespawn(PassiveDespawn),
    ProjectileSpawn(ProjectileSpawn),
    ProjectileState(ProjectileState),
    ProjectileDespawn(ProjectileDespawn),
    FallingBlockSpawn(FallingBlockSpawn),
    FallingBlockState(FallingBlockState),
    FallingBlockDespawn(FallingBlockDespawn),
    PrimedTntSpawn(PrimedTntSpawn),
    PrimedTntState(PrimedTntState),
    PrimedTntDespawn(PrimedTntDespawn),
    ItemCooldown(ItemCooldown),
}

/// Publication destination; `Session(0)` is admitted without runtime liveness checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventRecipient {
    Session(u64),
    Broadcast,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoutedEvent {
    recipient: EventRecipient,
    event: Event,
}

impl RoutedEvent {
    pub fn new(recipient: EventRecipient, event: Event) -> Self {
        Self { recipient, event }
    }

    pub fn recipient(&self) -> EventRecipient {
        self.recipient
    }

    pub fn event(&self) -> &Event {
        &self.event
    }
}
