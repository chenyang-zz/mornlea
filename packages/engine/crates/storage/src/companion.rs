//! `save.companion`: the companion aggregate save (`companions.ai`).
//!
//! Schema v5 carries a 16-byte agent namespace plus per-record lifecycle
//! metadata. Records are written in strictly ascending ID order and the
//! CRC-32C covers the identity fields plus the payload, never the magic or the
//! checksum bytes.

use crate::bytes::{ByteReader, SliceWriter};
use crate::crc32c::crc32c_join;
use crate::error::{StorageError, StorageResult, corrupt, future_version};
use crate::identity::PlayerId;
use crate::items::{Inventory, ItemStack};
use domain::BlockPos;

mod encode;
pub use encode::{encode, encode_into, encoded_len};
mod decode;
pub use decode::decode;
mod validation;
use validation::{
    canonical_v5_parts, validate_body, validate_plan_text, validate_queues, validate_task,
    validate_v5_lifecycle,
};

use validation::canonical_v5_parts_borrowed;
#[path = "companion/merge.rs"]
mod configuration_merge;
pub use configuration_merge::{CompanionMergeError, merge_companions_v5};

/// Companion lifecycle operation identity. It shares the canonical UUIDv4 rule
/// with [`PlayerId`]; the alias keeps the save contract's own vocabulary.
pub type Identity = PlayerId;

/// Envelope version written by the current encoder.
pub const ENVELOPE_VERSION: u32 = 1;

/// Schema written by the current encoder.
pub const CURRENT_SCHEMA: u32 = 5;

const HEADER_LENGTH: usize = 32;
const RECORD_LENGTH: usize = 221;
/// Physical byte ceiling of any reachable v5 file.
pub const MAX_FILE_LENGTH: usize = 393_904;

/// Records one aggregate save may hold, counted active plus inactive.
pub const MAX_STORED: usize = 64;
/// Records that may be active at the same time.
pub const MAX_ACTIVE: usize = 4;

/// UTF-8 byte ceiling of one task or FIFO command.
pub const MAX_TASK_COMMAND_BYTES: usize = 1024;
/// Defensive ceiling on persisted plan steps per task.
pub const MAX_PLAN_STEPS: usize = 5_000;
/// FIFO depth ceiling, matching the runtime task queue capacity.
pub const MAX_FIFO_ENTRIES: usize = 16;
/// UTF-8 byte ceiling of one persisted dialogue summary.
pub const MAX_SUMMARY_BYTES: usize = 2_048;

const TASK_COMMAND_PREFIX_LENGTH: usize = 2;
const SUMMARY_PREFIX_LENGTH: usize = 2;
/// Byte length of a `go_to`/`mine` step (kind + three int32 coordinates).
const PLAN_STEP_LENGTH: usize = 13;

// v5 flags pin active, task, and FIFO to bits 0, 1, and 2.
const FLAG_ACTIVE: u8 = 1 << 0;
const FLAG_HAS_TASK: u8 = 1 << 1;
const FLAG_HAS_FIFO: u8 = 1 << 2;

const MAGIC: [u8; 4] = *b"MCAI";
const OVERWORLD: i32 = 0;
const MIN_Y: i32 = -64;
const MAX_Y: i32 = 320;

/// Persisted task lifecycle states.
pub const TASK_QUEUED: u8 = 1;
pub const TASK_PLANNING: u8 = 2;
pub const TASK_VALIDATING: u8 = 3;
pub const TASK_RUNNING: u8 = 4;
pub const TASK_COMPLETED: u8 = 5;
pub const TASK_FAILED: u8 = 6;
pub const TASK_TIMED_OUT: u8 = 7;
pub const TASK_STOPPED: u8 = 8;

/// Stable failure reasons. Zero means "not failed".
pub const TASK_FAIL_NONE: u8 = 0;
pub const TASK_FAIL_PLANNER_UNAVAILABLE: u8 = 1;
pub const TASK_FAIL_INVALID_PLAN: u8 = 2;
pub const TASK_FAIL_PATH_UNREACHABLE: u8 = 3;
pub const TASK_FAIL_WORLD_CHANGED: u8 = 4;
pub const TASK_FAIL_INVENTORY_FULL: u8 = 5;

/// Delivered plan-step kinds.
pub const PLAN_STEP_GO_TO: u8 = 1;
pub const PLAN_STEP_FOLLOW: u8 = 2;
pub const PLAN_STEP_MINE: u8 = 3;
pub const PLAN_STEP_PLACE: u8 = 4;

/// One persisted companion body. Runtime-derived facts are absent: the body is
/// the authoritative simulation snapshot the domain owns.
#[derive(Clone, Debug, PartialEq)]
pub struct CompanionBody {
    pub id: PlayerId,
    pub dimension: i32,
    pub position: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub inventory: Inventory,
}

/// v5 lifecycle and memory metadata associated with one body record.
///
/// An active record keeps a full recovery mirror; an inactive one keeps only a
/// tombstone operation. The codec validates the two shapes as disjoint sets.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredCompanionLifecycle {
    pub id: PlayerId,
    pub active: bool,
    pub memory_epoch: u64,
    pub memory_revision: u64,
    pub memory_operation_id: Identity,
    pub summary: String,
    pub tombstone_operation_id: Identity,
}

/// One persisted task payload.
///
/// The plan's model summary and generation are deliberately not persisted: a
/// plan summary is free model text rather than a task fact, and generation
/// only discards stale in-flight worker results.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoredCompanionTask {
    pub command: String,
    pub plan_steps: Vec<PlanStep>,
    pub step_index: i32,
    pub state: u8,
    pub start_tick: u64,
    pub deadline_ticks: u64,
    pub fail_reason: u8,
}

/// One persisted task-domain payload: the current task and FIFO commands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoredCompanionQueue {
    pub id: PlayerId,
    pub has_current: bool,
    pub current: StoredCompanionTask,
    pub pending: Vec<String>,
}

/// One atomic plan step with only the payload its wire variant carries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanStep {
    GoTo(BlockPos),
    Mine(BlockPos),
    Place { target: BlockPos, block: u16 },
    Follow(PlayerId),
}

/// A decoded companion aggregate.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoredCompanions {
    /// Schema the bytes came from; zero means no aggregate file exists yet.
    pub source_schema: u32,
    pub revision: u64,
    pub agent_namespace_id: Identity,
    pub records: Vec<CompanionBody>,
    pub lifecycles: Vec<StoredCompanionLifecycle>,
    pub queues: Vec<StoredCompanionQueue>,
}

/// A v5 companion aggregate save request.
///
/// `lifecycles` must be the same ID set as `records`, and queues may only
/// reference active records. Input slices are read but never mutated.
#[derive(Clone, Debug, PartialEq)]
pub struct CompanionSave {
    pub revision: u64,
    pub agent_namespace_id: Identity,
    pub records: Vec<CompanionBody>,
    pub lifecycles: Vec<StoredCompanionLifecycle>,
    pub queues: Vec<StoredCompanionQueue>,
}
