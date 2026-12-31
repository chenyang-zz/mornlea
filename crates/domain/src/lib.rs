//! Shared identifiers, value rules, compact sections, and semantic input/event records.
//!
//! This crate has no production dependencies. Session lifecycle, gameplay policy,
//! wire layouts, and persistence live with callers.
//!
//! # Invariants
//! - `identity` keeps `Identities::current` aligned with `testdata/runtime-migration/contracts.json`.
//!   Player and companion IDs are distinct UUIDv4 values; wire sentinels stay in codecs.
//! - `text` enforces pinned whitespace and control rules. Admission trims with
//!   `trim_pinned_whitespace` before canonical construction; persisted instructions use
//!   `CommandText::try_from_persisted`, while human chat requires canonical input.
//! - `event` carries checked publications with explicit `RoutedEvent` routing, keeping
//!   handshake, wire IDs, and worker lifecycle out of `Event`.
//! - Batch builders enforce `MAX_SEMANTIC_BATCH_RECORDS` before scanning, copying, or sorting
//!   and preserve event-specific ordering and error precedence.

#![deny(unsafe_code)]

pub mod biomes;
pub mod blocks;
pub mod combat;
mod dimension;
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
pub mod world_settings;

pub use biomes::{
    ALL_BIOMES, BIOME_ID_MAX, BIOME_QUART_SIZE, BIOMES_PER_AXIS, BIOMES_PER_CHUNK,
    BIOMES_PER_SECTION, BiomeId, BiomeSection, BiomeSectionParts, chunk_biome_cell,
    quart_cell_index, registered_biome, uniform_biome_column,
};
pub use blocks::{
    Axis, BedPart, BlockId, BlockState, ChestType, Connect4, DoorHalf, DoorHinge,
    DripstoneThickness, DyeColor, Facing6, HorizontalFacing, PlantHalf, PropertyKey, PropertyValue,
    SlabType, StairShape, TorchMount, VerticalDirection, VerticalHalf, WallSide, WoodSpecies,
};
pub use dimension::{
    BedRule, BedRuleTest, Dimension, DimensionFacts, DimensionHeight, FogType, SkyLight, Skybox,
};
pub use event::{
    ActiveMining, ActiveMiningParts, BlockChange, BlockChanges, BlockChangesParts, ChatBody,
    ChatEvent, ChatEventParts, ChestState, ChestStateParts, ChunkSnapshot, ChunkSnapshotParts,
    CombatHit, CombatTarget, CommandRejection, CompanionDespawn, CompanionSpawn,
    CompanionSpawnParts, CompanionSpeaker, CompanionState, CompanionStateParts, CompanionStates,
    CompanionStatesParts, ContainerClosed, CraftingSize, CraftingState, CraftingStateParts, Event,
    EventRecipient, FALLING_BLOCK_BATCH_CAP, FallingBlockDespawn, FallingBlockDespawnParts,
    FallingBlockSpawn, FallingBlockSpawnParts, FallingBlockSpawnRecord,
    FallingBlockSpawnRecordParts, FallingBlockState, FallingBlockStateParts,
    FallingBlockStateRecord, FallingBlockStateRecordParts, ForgetChunks, ForgetChunksParts,
    FurnaceState, FurnaceStateParts, HostileDespawn, HostileDespawnParts, HostileKind,
    HostileSpawn, HostileSpawnParts, HostileSpawnRecord, HostileSpawnRecordParts, HostileState,
    HostileStateParts, HostileStateRecord, HostileStateRecordParts, InventoryState,
    InventoryStateParts, ItemCooldown, ItemDrop, ItemDropParts, ItemDropRemoves,
    ItemDropRemovesParts, ItemDropUpserts, ItemDropUpsertsParts, LocomotionState,
    LocomotionStateParts, MAX_NO_JUMP_DELAY, MAX_RESIDENT_FALLING_BLOCKS, MAX_RESIDENT_PRIMED_TNT,
    MAX_RESIDENT_PROJECTILES, MAX_SPRINT_TRIGGER, MiningState, MiningStateParts, MotionState,
    MotionStateParts, PRIMED_TNT_BATCH_CAP, PassiveDespawn, PassiveDespawnParts,
    PassiveDespawnReason, PassiveDespawnRecord, PassiveKind, PassiveSpawn, PassiveSpawnParts,
    PassiveSpawnRecord, PassiveSpawnRecordParts, PassiveState, PassiveStateParts,
    PassiveStateRecord, PassiveStateRecordParts, PlacementSuccess, PlayerPose, PlayerState,
    PlayerStateParts, PrimedTntDespawn, PrimedTntDespawnParts, PrimedTntSpawn, PrimedTntSpawnParts,
    PrimedTntSpawnRecord, PrimedTntSpawnRecordParts, PrimedTntState, PrimedTntStateParts,
    PrimedTntStateRecord, PrimedTntStateRecordParts, ProjectileDespawn, ProjectileDespawnParts,
    ProjectileKind, ProjectileSpawn, ProjectileSpawnParts, ProjectileSpawnRecord,
    ProjectileSpawnRecordParts, ProjectileState, ProjectileStateParts, ProjectileStateRecord,
    ProjectileStateRecordParts, RejectReason, RemotePlayerDespawn, RemotePlayerSpawn,
    RemotePlayerSpawnParts, RemotePlayerState, RemotePlayerStateParts, RemotePlayerStates,
    RemotePlayerStatesParts, RoutedEvent, Season, SurvivalState, SurvivalStateParts, TaskFailure,
    TaskState, Weather, WorldState, WorldStateParts, day_arc_ticks, effective_day_phase,
    year_phase_from_season,
};
pub use identity::{
    CompanionId, DomainError, FallingBlockId, HostileId, Identities, PassiveId, PlayerId,
    PrimedTntId, ProjectileId, ReplayIdentity,
};
pub use input::{
    CHEST_MENU_SLOTS, ChatIntent, Command, CommandEnvelope, CommandEnvelopeParts,
    CommandOrderScratch, DragMode, FURNACE_MENU_SLOTS, HeldActions, INVENTORY_MENU_SLOTS,
    MenuAction, MenuClick, MenuTarget, Movement, PlacementIntent, PlayerControl,
    PlayerControlParts, ResyncIntent, WORKBENCH_MENU_SLOTS, order_commands,
};
pub use items::{
    ARMOR_SLOTS, ArmorSpec, ArmorTrim, COMPONENT_TAG_CONTAINER, COMPONENT_TAG_CUSTOM,
    COMPONENT_TAG_CUSTOM_NAME, COMPONENT_TAG_DYED_COLOR, COMPONENT_TAG_ENCHANTMENTS,
    COMPONENT_TAG_POTION_CONTENTS, COMPONENT_TAG_REPAIR_COST, COMPONENT_TAG_STORED_ENCHANTMENTS,
    COMPONENT_TAG_TRIM, COMPONENT_TAG_USE_COOLDOWN, ComponentValue, CooldownGroup, CooldownWindow,
    FURNACE_SMELT_TICKS, ITEM_HAS_COMPONENTS_BIT, ItemComponents, ItemCooldowns, ItemCustomName,
    ItemStack, MAX_ACTIVE_COOLDOWNS, MAX_ARMOR_POINTS, MAX_CONTAINER_DEPTH, MAX_CONTAINER_ENTRIES,
    MAX_COOLDOWN_TICKS, MAX_CUSTOM_COMPONENTS, MAX_CUSTOM_NAME_BYTES, MAX_CUSTOM_NAME_SCALARS,
    MAX_CUSTOM_VALUE_BYTES, MAX_ENCHANTMENT_LEVEL, MAX_ENCHANTMENTS, MAX_FURNACE_BURN_TICKS,
    MAX_POTION_EFFECTS, MAX_REPAIR_COST, MAX_RESOURCE_ID_BYTES, PotionContents, ResourceId,
    RgbColor, SHIELD_DISABLE_TICKS, SHIELD_RAISE_DELAY_TICKS, SHIELD_WEAR_THRESHOLD,
    StatusEffectInstance, UseCooldown, armor_slot_for_item, armor_spec, armor_toughness_for_item,
    broken_item_form, default_use_cooldown, durability_max, effective_use_cooldown,
    effective_use_cooldown_parts, fuel_burn_ticks, is_bed, is_furnace_fuel, is_intact_axe,
    is_intact_hoe, is_intact_shovel, is_log, is_planks, is_repairable, is_smelting_product,
    is_wool, item_stack_limit, shield_disable_ticks, shield_wear_amount, smelting_output,
};
pub use locations::{BlockPos, ChunkPos, ContainerKind, ContainerRef, DropId};
pub use sections::{
    BLOCKS_PER_SECTION, MAX_Y, MIN_Y, PalettedSection, SECTION_SIZE, SECTIONS_PER_CHUNK,
    SectionParts, SectionView, chunk_block_index, registered_block, section_words,
};
pub use text::{CommandText, CompanionName, DisplayName, SpeechText, trim_pinned_whitespace};
pub use values::{FiniteVec3, HotbarSlot, LookAngles};
pub use world_settings::{WorldGenSettings, WorldPreset, parse_seed};

/// Maximum records admitted in one semantic batch; checked before per-record work.
pub const MAX_SEMANTIC_BATCH_RECORDS: usize = 4096;

pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");
