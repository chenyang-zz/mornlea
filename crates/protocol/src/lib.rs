//! Production dependencies are restricted to `domain` and `zstd`. Sessions, transport I/O,
//! routing, and server authority live outside this crate.
//!
//! # Wire boundary
//! - `frame` owns the canonical uvarint length and packet ID (body capped at 2 MiB, excluding
//!   the length prefix). `read_frame_ref` rejects empty, oversized, truncated, and noncanonical
//!   frames before exposing payload bytes.
//! - `registry` dispatches on direction, state, and ID with exhaustive enums and a 64 KiB cap
//!   for small payloads; compressed snapshots enforce their own limits.
//! - Encoders validate fields, size, and destination capacity before writing; failures leave
//!   caller buffers intact and successes write only the exact prefix.
//! - `semantic` maps `PlayIntent` and observations to checked `domain` values while preserving
//!   raw wire sentinels at the codec boundary (for example `ContainerRef` zero-record absence).
//! - Server Play ID 0 wraps zstd chunk snapshots in an eight-byte decoded/compressed length
//!   header; `chunk_snapshot` validates lengths, zstd window, and section bounds before allocating.

#![deny(unsafe_code)]

mod batch;
mod block;
mod bone_meal;
mod bytes;
mod chat;
mod chunk_snapshot;
mod codec;
mod collect_water;
mod combat_hit;
mod command_rejected;
mod companion;
mod container;
mod control_message;
mod crafting_state;
mod disconnect;
mod drop_selected_item;
mod entity_id;
mod equip_armor;
mod error;
mod falling_block;
mod forget_chunks;
mod frame;
mod hostile;
mod inventory_state;
mod item_cooldown;
mod item_drop;
mod item_stack;
mod keep_alive;
mod login;
mod menu_click;
mod passive;
mod place;
mod player;
mod primed_tnt;
mod projectile;
mod registry;
mod remote_player;
mod request_chunk_resync;
mod select_hotbar;
mod semantic;
mod sleep_bed;
mod till_soil;
mod toggle_door;
mod varint;

pub use block::{
    BLOCKS_PER_SECTION, BlockChange, BlockChanges, MAX_BLOCK_CHANGES, MAX_CHUNK_BLOCK_INDEX, MAX_Y,
    MIN_Y, SECTION_SIZE, SECTIONS_PER_CHUNK,
};
pub use bone_meal::BoneMeal;
pub use chat::{
    CHAT_COMMAND_MAX_WIRE_BYTES, CHAT_COMMAND_TEXT_MAX_BYTES, CHAT_EVENT_ACCEPTED,
    CHAT_EVENT_COMPANION_SPEECH, CHAT_EVENT_MAX_WIRE_BYTES, CHAT_EVENT_REJECTED,
    CHAT_EVENT_TASK_COMPLETED, CHAT_EVENT_TASK_FAILED, CHAT_EVENT_TASK_PROGRESS,
    CHAT_EVENT_TASK_STARTED, CHAT_EVENT_TASK_STOPPED, CHAT_EVENT_TASK_TIMED_OUT,
    CHAT_REJECT_INVALID_FORMAT, CHAT_REJECT_NONE, CHAT_REJECT_NOT_FOLLOWING,
    CHAT_REJECT_QUEUE_FULL, CHAT_REJECT_UNKNOWN_COMPANION, CHAT_SPEECH_TEXT_MAX_BYTES, ChatCommand,
    ChatEvent, TASK_FAIL_INVALID_PLAN, TASK_FAIL_INVENTORY_FULL, TASK_FAIL_PATH_UNREACHABLE,
    TASK_FAIL_PLANNER_UNAVAILABLE, TASK_FAIL_WORLD_CHANGED,
};
pub use chunk_snapshot::{
    BiomeSectionData, ChunkSnapshot, MAX_COMPRESSED_SNAPSHOT, MAX_DECODED_SNAPSHOT,
    SNAPSHOT_ENVELOPE_LENGTH, SectionData, SectionStorage, SnapshotEnvelope, compress_logical,
    uniform_biome_sections,
};
pub use codec::ProtocolCodec;
pub use collect_water::CollectWater;
pub use combat_hit::{
    COMBAT_TARGET_HOSTILE, COMBAT_TARGET_PASSIVE, COMBAT_TARGET_PLAYER, CombatHit, MAX_HEALTH,
};
pub use command_rejected::{
    CommandRejected, REJECT_BUCKET_MISMATCH, REJECT_CHUNK_NOT_READY, REJECT_CONTAINER_CAPACITY,
    REJECT_DROP_CAPACITY, REJECT_HOTBAR_FULL, REJECT_INVALID_BLOCK, REJECT_INVALID_INPUT,
    REJECT_INVALID_RAY, REJECT_INVALID_SLOT, REJECT_NO_TARGET, REJECT_NOT_ARMOR,
    REJECT_NOT_FLUID_SOURCE, REJECT_OCCUPIED, REJECT_PLAYER_NOT_READY, REJECT_PROTECTED_BLOCK,
    reject_reason_from_wire, reject_reason_to_wire,
};
pub use companion::{
    COMPANION_SPAWN_MAX_WIRE_BYTES, COMPANION_STATE_WIRE_BYTES, COMPANION_STATES_MAX_WIRE_BYTES,
    CompanionDespawn, CompanionSpawn, CompanionState, CompanionStates, MAX_COMPANION_STATES,
};
pub use container::{
    CHEST_SLOTS, CHESTS_PER_CHUNK, CONTAINER_KIND_CHEST, CONTAINER_KIND_FURNACE, ChestState,
    CloseContainer, ContainerClosed, ContainerRef, FURNACE_BURN_TICKS, FURNACE_SMELT_TICKS,
    FURNACES_PER_CHUNK, FurnaceState, OpenContainer, is_smelting_product,
};
pub use crafting_state::{
    CRAFTING_GRID_SIZE_PERSONAL, CRAFTING_GRID_SIZE_WORKBENCH, CraftingState,
};
pub use disconnect::{
    DISCONNECT_INTERNAL_ERROR, DISCONNECT_PROTOCOL_VIOLATION, DISCONNECT_SERVER_SHUTDOWN,
    DISCONNECT_SLOW_CLIENT, DISCONNECT_TIMEOUT, Disconnect,
};
pub use domain::{
    ChatBody, ChatEvent as DomainChatEvent, ChatEventParts, CompanionSpeaker, TaskFailure,
    TaskState,
};
pub use drop_selected_item::DropSelectedItem;
pub use entity_id::{CompanionId, valid_companion_name, valid_display_name};
pub use equip_armor::EquipArmor;
pub use error::ProtocolError;
pub use falling_block::{
    FALLING_BLOCK_DESPAWN_MAX_WIRE_BYTES, FALLING_BLOCK_DESPAWN_WIRE_BYTES,
    FALLING_BLOCK_ID_WIRE_BYTES, FALLING_BLOCK_SPAWN_MAX_WIRE_BYTES,
    FALLING_BLOCK_SPAWN_WIRE_BYTES, FALLING_BLOCK_STATE_MAX_WIRE_BYTES,
    FALLING_BLOCK_STATE_WIRE_BYTES, FallingBlockDespawn, FallingBlockId, FallingBlockSpawn,
    FallingBlockSpawnRecord, FallingBlockState, FallingBlockStateRecord, MAX_FALLING_BLOCK_RECORDS,
};
pub use forget_chunks::{ForgetChunks, MAX_FORGET_CHUNKS};
pub use frame::{
    FrameRef, MAX_FRAME_BYTES, read_frame, read_frame_ref, write_frame, write_frame_into,
};
pub use hostile::{
    HOSTILE_DESPAWN_WIRE_BYTES, HOSTILE_ID_WIRE_BYTES, HOSTILE_KIND_BONE_THROWER,
    HOSTILE_KIND_CREEPER, HOSTILE_KIND_NIGHTWALKER, HOSTILE_SPAWN_MAX_RECORDS,
    HOSTILE_SPAWN_WIRE_BYTES, HOSTILE_STATE_MAX_RECORDS, HOSTILE_STATE_WIRE_BYTES, HostileDespawn,
    HostileId, HostileSpawn, HostileSpawnRecord, HostileState, HostileStateRecord,
    MAX_HOSTILE_RECORDS,
};
pub use inventory_state::{
    ARMOR_SLOTS, BACKPACK_SLOTS, HOTBAR_SLOTS, INVENTORY_STATE_WIRE_BYTES, InventoryState,
};
pub use item_cooldown::{COOLDOWN_GROUP_ITEM, COOLDOWN_GROUP_NAMED, ItemCooldown};
pub use item_drop::{
    DROP_ID_WIRE_BYTES, DropId, ITEM_DROP_WIRE_BYTES, ItemDrop, ItemDropRemoves, ItemDropUpserts,
    MAX_ITEM_DROP_BATCH,
};
pub use item_stack::{
    ITEM_COAL, ITEM_HAS_COMPONENTS_BIT, ITEM_ID_MAX, ITEM_NONE, ITEM_STONE, ITEM_STONE_PICKAXE,
    ItemStack, MAX_ITEM_COMPONENTS_WIRE_BYTES, STACK_FIXED_WIRE_BYTES, smelting_output,
    valid_furnace_output,
};
pub use keep_alive::{KeepAlive, KeepAliveReply};
pub use login::{
    AdmittedLogin, InboundLoginStart, LOGIN_ALREADY_ONLINE, LOGIN_INTERNAL_ERROR,
    LOGIN_INVALID_IDENTITY, LOGIN_PLAYER_DATA_CORRUPT, LOGIN_PROTOCOL_VIOLATION, LOGIN_SERVER_FULL,
    LOGIN_STORE_UNAVAILABLE, LOGIN_VIEW_DISTANCE_MAX, LOGIN_VIEW_DISTANCE_MIN, LoginAdmissionError,
    LoginReject, LoginStart, LoginSuccess, MAX_SMALL_PAYLOAD_BYTES, admit_login,
};
pub use menu_click::{
    DRAG_MODE_EVEN_SPLIT, DRAG_MODE_SINGLE_EACH, MENU_ACTION_PICKUP, MENU_ACTION_PICKUP_ALL,
    MENU_ACTION_QUICK_CRAFT_ADD, MENU_ACTION_QUICK_CRAFT_END, MENU_ACTION_QUICK_CRAFT_START,
    MENU_ACTION_QUICK_MOVE, MENU_ACTION_SWAP, MENU_ACTION_THROW_CARRIED, MENU_ACTION_THROW_SLOT,
    MENU_CLICK_WIRE_BYTES, MENU_TARGET_CONTAINER, MENU_TARGET_INVENTORY, MENU_TARGET_WORKBENCH,
    MenuClick,
};
pub use passive::{
    MAX_PASSIVE_RECORDS, MAX_PASSIVE_SPAWN_RECORDS, MAX_PASSIVE_STATE_RECORDS,
    PASSIVE_DESPAWN_DIED, PASSIVE_DESPAWN_MAX_WIRE_BYTES, PASSIVE_DESPAWN_VANISHED,
    PASSIVE_DESPAWN_WIRE_BYTES, PASSIVE_ID_WIRE_BYTES, PASSIVE_KIND_CHICKEN, PASSIVE_KIND_COW,
    PASSIVE_SPAWN_MAX_WIRE_BYTES, PASSIVE_SPAWN_WIRE_BYTES, PASSIVE_STATE_MAX_WIRE_BYTES,
    PASSIVE_STATE_WIRE_BYTES, PassiveDespawn, PassiveDespawnRecord, PassiveId, PassiveSpawn,
    PassiveSpawnRecord, PassiveState, PassiveStateRecord,
};
pub use place::{PlaceBlock, PlaceBlockSucceeded, PlaceWater};
pub use player::{
    BlockPos, DAY_PHASE_TICKS_MAX, MAX_ARMOR_POINTS, MAX_HUNGER, MAX_OXYGEN_TICKS,
    PLAYER_STATE_WIRE_BYTES, PlayerId, PlayerInput, PlayerState, SEASON_AUTUMN, SEASON_SPRING,
    SEASON_SUMMER, SEASON_WINTER, WEATHER_CLEAR, WEATHER_RAIN, WEATHER_THUNDER,
};
pub use primed_tnt::{
    MAX_PRIMED_TNT_RECORDS, PRIMED_TNT_DESPAWN_MAX_WIRE_BYTES, PRIMED_TNT_DESPAWN_WIRE_BYTES,
    PRIMED_TNT_ID_WIRE_BYTES, PRIMED_TNT_SPAWN_MAX_WIRE_BYTES, PRIMED_TNT_SPAWN_WIRE_BYTES,
    PRIMED_TNT_STATE_MAX_WIRE_BYTES, PRIMED_TNT_STATE_WIRE_BYTES, PrimedTntDespawn, PrimedTntId,
    PrimedTntSpawn, PrimedTntSpawnRecord, PrimedTntState, PrimedTntStateRecord,
};
pub use projectile::{
    MAX_PROJECTILE_RECORDS, PROJECTILE_DESPAWN_MAX_WIRE_BYTES, PROJECTILE_DESPAWN_WIRE_BYTES,
    PROJECTILE_ID_WIRE_BYTES, PROJECTILE_KIND_ARROW, PROJECTILE_KIND_SHARD,
    PROJECTILE_SPAWN_MAX_WIRE_BYTES, PROJECTILE_SPAWN_WIRE_BYTES, PROJECTILE_STATE_MAX_WIRE_BYTES,
    PROJECTILE_STATE_WIRE_BYTES, ProjectileDespawn, ProjectileId, ProjectileSpawn,
    ProjectileSpawnRecord, ProjectileState, ProjectileStateRecord,
};
pub use registry::{
    ClientPacket, Direction, PacketKey, ServerPacket, State, decode_client, encode_client_into,
};
pub use remote_player::{
    MAX_REMOTE_PLAYER_STATES, REMOTE_PLAYER_STATE_WIRE_BYTES, REMOTE_PLAYER_STATES_MAX_WIRE_BYTES,
    RemotePlayerDespawn, RemotePlayerSpawn, RemotePlayerState, RemotePlayerStates,
};
pub use request_chunk_resync::RequestChunkResync;
pub use select_hotbar::SelectHotbar;
pub use semantic::PlayIntent;
pub use sleep_bed::SleepBed;
pub use till_soil::TillSoil;
pub use toggle_door::ToggleDoor;
pub use varint::{decode_uvarint, encode_uvarint};

pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

pub const DOMAIN_CRATE_NAME: &str = domain::CRATE_NAME;
