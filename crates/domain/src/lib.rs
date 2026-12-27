//! Shared identifiers, value rules, and semantic input/event records.

#![deny(unsafe_code)]

pub mod blocks;
mod event;
mod identity;
mod input;
pub mod items;
mod locations;
pub mod mining;
mod sections;
pub mod survival;
mod text;
mod values;

pub use event::{
    ActiveMining, ActiveMiningParts, BlockChange, BlockChanges, BlockChangesParts, ChatBody,
    ChatEvent, ChatEventParts, ChestState, ChestStateParts, ChunkSnapshot, ChunkSnapshotParts,
    CombatHit, CombatTarget, CommandRejection, CompanionDespawn, CompanionSpawn,
    CompanionSpawnParts, CompanionSpeaker, CompanionState, CompanionStateParts, CompanionStates,
    CompanionStatesParts, ContainerClosed, CraftingSize, CraftingState, CraftingStateParts, Event,
    EventRecipient, ForgetChunks, ForgetChunksParts, FurnaceState, FurnaceStateParts,
    HostileDespawn, HostileDespawnParts, HostileKind, HostileSpawn, HostileSpawnParts,
    HostileSpawnRecord, HostileSpawnRecordParts, HostileState, HostileStateParts,
    HostileStateRecord, HostileStateRecordParts, InventoryState, InventoryStateParts, ItemDrop,
    ItemDropParts, ItemDropRemoves, ItemDropRemovesParts, ItemDropUpserts, ItemDropUpsertsParts,
    LocomotionState, LocomotionStateParts, MAX_NO_JUMP_DELAY, MAX_SPRINT_TRIGGER, MiningState,
    MiningStateParts, MotionState, MotionStateParts, PassiveDespawn, PassiveDespawnParts,
    PassiveDespawnReason, PassiveDespawnRecord, PassiveSpawn, PassiveSpawnParts,
    PassiveSpawnRecord, PassiveSpawnRecordParts, PassiveState, PassiveStateParts,
    PassiveStateRecord, PassiveStateRecordParts, PlacementSuccess, PlayerPose, PlayerState,
    PlayerStateParts, ProjectileDespawn, ProjectileDespawnParts, ProjectileKind, ProjectileSpawn,
    ProjectileSpawnParts, ProjectileSpawnRecord, ProjectileSpawnRecordParts, ProjectileState,
    ProjectileStateParts, ProjectileStateRecord, ProjectileStateRecordParts, RejectReason,
    RemotePlayerDespawn, RemotePlayerSpawn, RemotePlayerSpawnParts, RemotePlayerState,
    RemotePlayerStateParts, RemotePlayerStates, RemotePlayerStatesParts, RoutedEvent, Season,
    SurvivalState, SurvivalStateParts, TaskFailure, TaskState, Weather, WorldState,
    WorldStateParts,
};
pub use identity::{
    CompanionId, DomainError, HostileId, Identities, PassiveId, PlayerId, ProjectileId,
    ReplayIdentity,
};
pub use input::{
    CHEST_MENU_SLOTS, ChatIntent, Command, CommandEnvelope, CommandEnvelopeParts,
    CommandOrderScratch, DragMode, FURNACE_MENU_SLOTS, HeldActions, INVENTORY_MENU_SLOTS,
    MenuAction, MenuClick, MenuTarget, Movement, PlacementIntent, PlayerControl,
    PlayerControlParts, ResyncIntent, WORKBENCH_MENU_SLOTS, order_commands,
};
pub use items::{
    ARMOR_SLOTS, FURNACE_SMELT_TICKS, ItemStack, MAX_ARMOR_POINTS, MAX_FURNACE_BURN_TICKS,
    armor_slot_for_item, durability_max, fuel_burn_ticks, is_furnace_fuel, is_repairable,
    is_smelting_product, item_stack_limit, smelting_output,
};
pub use locations::{BlockPos, ChunkPos, ContainerKind, ContainerRef, DropId};
pub use sections::{
    BLOCKS_PER_SECTION, MAX_Y, MIN_Y, PalettedSection, SECTION_SIZE, SECTIONS_PER_CHUNK,
    SectionParts, SectionView, chunk_block_index, registered_block, section_words,
};
pub use text::{CommandText, CompanionName, DisplayName, SpeechText, trim_pinned_whitespace};
pub use values::{Dimension, FiniteVec3, HotbarSlot, LookAngles};

/// Maximum records admitted in one semantic batch; checked before per-record work.
pub const MAX_SEMANTIC_BATCH_RECORDS: usize = 4096;

pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");
