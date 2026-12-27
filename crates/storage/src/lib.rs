//! Unversioned save record codecs and validation.
//!
//! Production dependencies are restricted to `domain` and `zstd`. Filesystem ownership,
//! durability barriers, revisions, and the world lease live in `server::store`.
//!
//! # Record invariants
//! - Records use little-endian fixed-width fields with CRC-32C checksums, exact magic headers,
//!   and checked reserved bytes while preserving caller recovery metadata.
//! - Encoders validate records and exact encoded length before writing into caller buffers;
//!   invalid records or short destinations leave the entire buffer intact, and success preserves
//!   trailing bytes beyond the written prefix.
//! - `chunk` owns the `CHNK` envelope, zstd frame, `MCGC` logical chunk, and reusable bounded
//!   `ChunkCodec` scratch/contexts.
//! - `region` selects the highest valid committed generation (bank A on identical ties; fails on
//!   divergent ties or no committed bank; generation zero is standby).
//! - `companion::merge` performs pure configuration merges with caller-supplied entropy and
//!   never publishes a partial aggregate on rejection.

#![deny(unsafe_code)]

mod bytes;
mod chunk;
mod companion;
mod crc32c;
mod error;
mod hostile;
mod identity;
mod items;
mod mob;
mod passive;
mod player;
mod region;
mod world_metadata;

#[doc(hidden)]
pub use chunk::chunk_logical_wire_len_for_test;
pub use chunk::{
    COMPRESSION_ZSTD as CHUNK_COMPRESSION_ZSTD, ChestSlot, Chunk, ChunkCodec, ChunkSave,
    ContainerSnapshot, DropSlot, ENVELOPE_LENGTH as CHUNK_ENVELOPE_LENGTH, FurnaceSlot,
    LogicalPayload, MAX_DECODED_CHUNK as CHUNK_MAX_DECODED_CHUNK, StorageKind, checked_section,
    chunk_logical_len, decode as decode_chunk, decode_envelope as decode_chunk_envelope,
    decode_logical as decode_chunk_logical, encode as encode_chunk,
    encode_logical as encode_chunk_logical,
};
pub use companion::{
    BorrowedCompanionQueue, BorrowedCompanionTask, CompanionBody, CompanionMergeError,
    CompanionSave, MAX_FIFO_ENTRIES as COMPANION_MAX_FIFO_ENTRIES,
    MAX_FILE_LENGTH as COMPANION_MAX_FILE_LENGTH, MAX_PLAN_STEPS as COMPANION_MAX_PLAN_STEPS,
    MAX_STORED as COMPANION_MAX_STORED, MAX_SUMMARY_BYTES as COMPANION_MAX_SUMMARY_BYTES,
    MAX_TASK_COMMAND_BYTES as COMPANION_MAX_TASK_COMMAND_BYTES, PlanStep, StoredCompanionLifecycle,
    StoredCompanionQueue, StoredCompanionTask, decode as decode_companions,
    encode as encode_companions, encode_into as encode_companions_into,
    encoded_len as companions_encoded_len, encoded_len_borrowed as companions_encoded_len_borrowed,
    merge_companions,
};
pub use companion::{
    PLAN_STEP_FOLLOW as COMPANION_PLAN_STEP_FOLLOW, PLAN_STEP_GO_TO as COMPANION_PLAN_STEP_GO_TO,
    PLAN_STEP_MINE as COMPANION_PLAN_STEP_MINE, PLAN_STEP_PLACE as COMPANION_PLAN_STEP_PLACE,
    TASK_COMPLETED as COMPANION_TASK_COMPLETED,
    TASK_FAIL_INVALID_PLAN as COMPANION_TASK_FAIL_INVALID_PLAN,
    TASK_FAIL_INVENTORY_FULL as COMPANION_TASK_FAIL_INVENTORY_FULL,
    TASK_FAIL_NONE as COMPANION_TASK_FAIL_NONE,
    TASK_FAIL_PATH_UNREACHABLE as COMPANION_TASK_FAIL_PATH_UNREACHABLE,
    TASK_FAIL_PLANNER_UNAVAILABLE as COMPANION_TASK_FAIL_PLANNER_UNAVAILABLE,
    TASK_FAIL_WORLD_CHANGED as COMPANION_TASK_FAIL_WORLD_CHANGED,
    TASK_FAILED as COMPANION_TASK_FAILED, TASK_PLANNING as COMPANION_TASK_PLANNING,
    TASK_QUEUED as COMPANION_TASK_QUEUED, TASK_RUNNING as COMPANION_TASK_RUNNING,
    TASK_STOPPED as COMPANION_TASK_STOPPED, TASK_TIMED_OUT as COMPANION_TASK_TIMED_OUT,
    TASK_VALIDATING as COMPANION_TASK_VALIDATING,
};
pub use crc32c::{crc32c, crc32c_join};
pub use error::{StorageError, StorageResult};
pub use hostile::{
    HostileMob, HostileMobs, MAX_FILE_LENGTH as HOSTILE_MAX_FILE_LENGTH, MAX_HOSTILE_MOBS,
    decode as decode_hostile_mobs, encode as encode_hostile_mobs, encode_hostile_mobs_into,
    hostile_mobs_encoded_len,
};
pub use identity::{PlayerId, checked_companion_id, checked_player_id};
pub use items::{
    BACKPACK_SLOTS, HOTBAR_SLOTS, ITEM_ID_MAX, Inventory, ItemStack, MAX_STACK_COUNT,
    checked_item_stack, item_max_durability, item_stack_limit,
};
pub use passive::{
    MAX_FILE_LENGTH as PASSIVE_MAX_FILE_LENGTH, MAX_PASSIVE_MOBS, PassiveMob, PassiveMobs,
    decode as decode_passive_mobs, encode as encode_passive_mobs, encode_passive_mobs_into,
    passive_mobs_encoded_len,
};
pub use player::{
    ENVELOPE_LENGTH as PLAYER_ENVELOPE_LENGTH, MAX_PAYLOAD as PLAYER_MAX_PAYLOAD, PlayerLocation,
    PlayerSave, decode as decode_player, encode as encode_player,
    encode_into as encode_player_into, encoded_len as player_encoded_len,
};
pub use region::{
    BANK_A_START_SECTOR, BANK_B_START_SECTOR, BANK_SIZE, Bank as RegionBank, ChunkKey,
    DATA_START_SECTOR, Entry as RegionEntry, MAX_COMPRESSED_CHUNK, REGION_SLOTS, RegionKey,
    SECTOR_SIZE, decode_region_bank, decode_superblock, encode_region_bank,
    encode_region_bank_into, encode_superblock, encode_superblock_into, region_for,
    select_region_bank,
};
pub use world_metadata::{
    ChunkPos as MetadataChunkPos, Metadata, RECORD_LENGTH as METADATA_RECORD_LENGTH,
    decode as decode_world_metadata, encode as encode_world_metadata,
    encode_into as encode_world_metadata_into, encoded_len as world_metadata_encoded_len,
    valid_difficulty, valid_weather,
};

pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

pub const DOMAIN_CRATE_NAME: &str = domain::CRATE_NAME;
