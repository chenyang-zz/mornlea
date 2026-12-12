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

#[path = "companion_merge.rs"]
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

/// Writes a complete companion aggregate into `dst`, preserving any tail beyond
/// the returned length. Validation and capacity checks precede the first write,
/// so failure publishes no bytes.
pub fn encode_into(save: &CompanionSave, dst: &mut [u8]) -> StorageResult<usize> {
    let plan = prepare_companion_encode_plan(save)?;
    let payload_length = companion_payload_length(save, &plan)?;
    let needed = HEADER_LENGTH
        .checked_add(payload_length)
        .ok_or_else(|| corrupt("companion file length", "overflow"))?;
    if needed > MAX_FILE_LENGTH {
        return Err(corrupt(
            "companion file length",
            format!("{needed} exceeds limit {MAX_FILE_LENGTH}"),
        ));
    }
    if dst.len() < needed {
        return Err(StorageError::OutputTooSmall {
            needed,
            available: dst.len(),
        });
    }
    const CRC_OFFSET: usize = 28;
    let count = plan.record_indices.len();
    {
        let mut writer = SliceWriter::new(&mut dst[..needed]);
        writer.bytes(&MAGIC);
        writer.u32(ENVELOPE_VERSION);
        writer.u32(CURRENT_SCHEMA);
        writer.u64(save.revision);
        writer.u32(count as u32);
        writer.u32(payload_length as u32);
        writer.u32(0);
        debug_assert_eq!(writer.pos(), HEADER_LENGTH);
    }
    {
        let mut writer = SliceWriter::new(&mut dst[HEADER_LENGTH..needed]);
        writer.bytes(&save.agent_namespace_id.to_bytes());
        write_companion_payload_records(save, &plan, &mut writer);
        debug_assert_eq!(writer.pos(), payload_length);
    }
    let checksum = crc32c_join(&[&dst[8..CRC_OFFSET], &dst[HEADER_LENGTH..needed]]);
    SliceWriter::new(&mut dst[..needed]).patch_u32(CRC_OFFSET, checksum);
    Ok(needed)
}

/// Encodes a companion aggregate into its canonical v5 on-disk form.
pub fn encode(save: &CompanionSave) -> StorageResult<Vec<u8>> {
    let needed = encoded_len(save)?;
    let mut bytes = vec![0u8; needed];
    encode_into(save, &mut bytes)?;
    Ok(bytes)
}

/// Sorted emission indices produced by admission; consumed by length preflight
/// and the caller-buffer writer in canonical ID order.
struct CompanionEncodePlan {
    record_indices: Vec<usize>,
    lifecycle_indices: Vec<usize>,
    queue_indices: Vec<usize>,
}

/// Reports the exact on-disk byte length for a valid v5 companion aggregate,
/// including the envelope, without materializing encoded bytes.
pub fn encoded_len(save: &CompanionSave) -> StorageResult<usize> {
    let plan = prepare_companion_encode_plan(save)?;
    let payload_length = companion_payload_length(save, &plan)?;
    let total = HEADER_LENGTH
        .checked_add(payload_length)
        .ok_or_else(|| corrupt("companion file length", "overflow"))?;
    if total > MAX_FILE_LENGTH {
        return Err(corrupt(
            "companion file length",
            format!("{total} exceeds limit {MAX_FILE_LENGTH}"),
        ));
    }
    Ok(total)
}

fn prepare_companion_encode_plan(save: &CompanionSave) -> StorageResult<CompanionEncodePlan> {
    if save.revision == 0 {
        return Err(corrupt("companion revision", "zero revision"));
    }
    if !save.agent_namespace_id.is_valid() {
        return Err(corrupt(
            "companion agent namespace",
            "not a canonical UUIDv4",
        ));
    }
    if save.records.len() > MAX_STORED {
        return Err(corrupt(
            "companion count",
            format!("{} exceeds limit {MAX_STORED}", save.records.len()),
        ));
    }
    if save.lifecycles.len() != save.records.len() {
        return Err(corrupt(
            "companion lifecycles",
            "set does not match records",
        ));
    }
    if save.queues.len() > MAX_ACTIVE {
        return Err(corrupt(
            "companion queues",
            format!("{} exceeds limit {MAX_ACTIVE}", save.queues.len()),
        ));
    }

    let mut record_indices: Vec<usize> = Vec::new();
    record_indices
        .try_reserve_exact(save.records.len())
        .map_err(|_| corrupt("companion count", "index reservation failed"))?;
    record_indices.extend(0..save.records.len());
    record_indices.sort_by_key(|&index| save.records[index].id.to_bytes());
    for (position, &index) in record_indices.iter().enumerate() {
        validate_body(&save.records[index])
            .map_err(|detail| corrupt("companion record", format!("{position}: {detail}")))?;
        if position > 0 {
            let previous = save.records[record_indices[position - 1]].id;
            if previous == save.records[index].id {
                return Err(corrupt("companion records", "duplicate companion ID"));
            }
        }
    }

    let mut lifecycle_indices: Vec<usize> = Vec::new();
    lifecycle_indices
        .try_reserve_exact(save.lifecycles.len())
        .map_err(|_| corrupt("companion count", "index reservation failed"))?;
    lifecycle_indices.extend(0..save.lifecycles.len());
    lifecycle_indices.sort_by_key(|&index| save.lifecycles[index].id.to_bytes());
    let mut active: Vec<PlayerId> = Vec::new();
    for (position, &index) in lifecycle_indices.iter().enumerate() {
        let lifecycle = &save.lifecycles[index];
        if position > 0 {
            let previous = save.lifecycles[lifecycle_indices[position - 1]].id;
            if previous == lifecycle.id {
                return Err(corrupt("companion lifecycles", "duplicate ID"));
            }
        }
        if lifecycle.id != save.records[record_indices[position]].id {
            return Err(corrupt(
                "companion lifecycles",
                "set does not match records",
            ));
        }
        validate_v5_lifecycle(lifecycle)
            .map_err(|detail| corrupt("companion lifecycle", format!("{position}: {detail}")))?;
        if lifecycle.active {
            active.push(lifecycle.id);
        }
    }
    if active.len() > MAX_ACTIVE {
        return Err(corrupt(
            "companion active count",
            format!("{} exceeds limit {MAX_ACTIVE}", active.len()),
        ));
    }

    validate_queues(&save.queues, &save.records)
        .map_err(|detail| corrupt("companion queues", detail))?;

    let mut queue_indices: Vec<usize> = Vec::new();
    queue_indices
        .try_reserve_exact(save.queues.len())
        .map_err(|_| corrupt("companion queues", "index reservation failed"))?;
    queue_indices.extend(0..save.queues.len());
    queue_indices.sort_by_key(|&index| save.queues[index].id.to_bytes());
    for &index in &queue_indices {
        let queue = &save.queues[index];
        if !active.contains(&queue.id) {
            return Err(corrupt(
                "companion queues",
                "inactive companion carries task or FIFO",
            ));
        }
    }

    Ok(CompanionEncodePlan {
        record_indices,
        lifecycle_indices,
        queue_indices,
    })
}

fn companion_payload_length(
    save: &CompanionSave,
    plan: &CompanionEncodePlan,
) -> StorageResult<usize> {
    let namespace_bytes = save.agent_namespace_id.to_bytes().len();
    let mut payload_length = namespace_bytes;
    for (position, &record_index) in plan.record_indices.iter().enumerate() {
        let body = &save.records[record_index];
        let lifecycle = &save.lifecycles[plan.lifecycle_indices[position]];
        let mut record_length = RECORD_LENGTH
            .checked_add(1)
            .and_then(|value| value.checked_add(8))
            .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
        if !lifecycle.active {
            record_length = record_length
                .checked_add(Identity::default().to_bytes().len())
                .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
        } else {
            record_length = record_length
                .checked_add(8)
                .and_then(|value| value.checked_add(Identity::default().to_bytes().len()))
                .and_then(|value| value.checked_add(SUMMARY_PREFIX_LENGTH))
                .and_then(|value| value.checked_add(lifecycle.summary.len()))
                .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
            let queue = plan
                .queue_indices
                .iter()
                .map(|&index| &save.queues[index])
                .find(|candidate| candidate.id == body.id);
            if let Some(queue) = queue {
                if queue.has_current {
                    record_length = record_length
                        .checked_add(task_encoded_length(&queue.current))
                        .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
                }
                if !queue.pending.is_empty() {
                    record_length = record_length
                        .checked_add(fifo_encoded_length(&queue.pending))
                        .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
                }
            }
        }
        payload_length = payload_length
            .checked_add(record_length)
            .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
    }
    Ok(payload_length)
}

/// Decodes a current v5 companion aggregate.
///
/// The file-length gate runs before any parsing or allocation.
pub fn decode(data: &[u8]) -> StorageResult<StoredCompanions> {
    if data.len() > MAX_FILE_LENGTH {
        return Err(corrupt(
            "companion file length",
            format!("{} exceeds limit {MAX_FILE_LENGTH}", data.len()),
        ));
    }
    let mut reader = ByteReader::new(data);
    let magic = reader
        .array::<4>()
        .map_err(|detail| corrupt("companion envelope magic", detail))?;
    if magic != MAGIC {
        return Err(corrupt("companion envelope magic", "unexpected magic"));
    }
    let version = reader
        .u32()
        .map_err(|detail| corrupt("companion envelope version", detail))?;
    if version != ENVELOPE_VERSION {
        if version > ENVELOPE_VERSION {
            return Err(future_version("companion envelope version", version));
        }
        return Err(corrupt(
            "companion envelope version",
            format!("unsupported version {version}"),
        ));
    }
    let schema = reader
        .u32()
        .map_err(|detail| corrupt("companion schema", detail))?;
    if schema > CURRENT_SCHEMA {
        return Err(future_version("companion schema", schema));
    }
    if schema < CURRENT_SCHEMA {
        return Err(corrupt(
            "companion schema",
            format!("unsupported older schema {schema}"),
        ));
    }
    let revision = reader
        .u64()
        .map_err(|detail| corrupt("companion revision", detail))?;
    if revision == 0 {
        return Err(corrupt("companion revision", "zero revision"));
    }
    let count = reader
        .u32()
        .map_err(|detail| corrupt("companion count", detail))?;
    if count as usize > MAX_STORED {
        return Err(corrupt(
            "companion count",
            format!("{count} exceeds limit {MAX_STORED}"),
        ));
    }
    let payload_length = reader
        .u32()
        .map_err(|detail| corrupt("companion payload length", detail))?;
    let want_crc = reader
        .u32()
        .map_err(|detail| corrupt("companion CRC32C", detail))?;
    if reader.remaining() != payload_length as usize {
        return Err(corrupt("companion payload length", "does not match file"));
    }
    if crc32c_join(&[&data[8..28], &data[HEADER_LENGTH..]]) != want_crc {
        return Err(corrupt("companion CRC32C", "checksum mismatch"));
    }
    decode_v5_payload(&mut reader, count as usize, revision)
}

fn decode_v5_payload(
    reader: &mut ByteReader<'_>,
    count: usize,
    revision: u64,
) -> StorageResult<StoredCompanions> {
    let namespace_bytes = reader
        .array::<16>()
        .map_err(|detail| corrupt("companion agent namespace", detail))?;
    let namespace = Identity::from_bytes(namespace_bytes);
    if !namespace.is_valid() {
        return Err(corrupt(
            "companion agent namespace",
            "not a canonical UUIDv4",
        ));
    }

    let mut records: Vec<CompanionBody> = Vec::with_capacity(count);
    let mut lifecycles: Vec<StoredCompanionLifecycle> = Vec::with_capacity(count);
    let mut queues: Vec<StoredCompanionQueue> = Vec::new();
    let mut active_count = 0usize;
    for index in 0..count {
        let body = decode_body(reader)
            .map_err(|detail| corrupt("companion record", format!("{index}: {detail}")))?;
        if index > 0 && records[index - 1].id.to_bytes() >= body.id.to_bytes() {
            return Err(corrupt("companion records", "IDs are not strictly sorted"));
        }
        let flags = reader
            .u8()
            .map_err(|detail| corrupt("companion record flags", format!("{index}: {detail}")))?;
        if flags & !(FLAG_ACTIVE | FLAG_HAS_TASK | FLAG_HAS_FIFO) != 0 {
            return Err(corrupt(
                "companion record flags",
                format!("{flags:#x} reserved"),
            ));
        }
        let epoch = reader
            .u64()
            .map_err(|detail| corrupt("companion memory epoch", format!("{index}: {detail}")))?;
        let mut lifecycle = StoredCompanionLifecycle {
            id: body.id,
            active: flags & FLAG_ACTIVE != 0,
            memory_epoch: epoch,
            memory_revision: 0,
            memory_operation_id: Identity::default(),
            summary: String::new(),
            tombstone_operation_id: Identity::default(),
        };
        if lifecycle.active {
            active_count += 1;
            if active_count > MAX_ACTIVE {
                return Err(corrupt(
                    "companion active count",
                    format!("{active_count} exceeds limit {MAX_ACTIVE}"),
                ));
            }
        }
        if !lifecycle.active {
            if flags != 0 {
                return Err(corrupt(
                    "companion record flags",
                    format!("inactive record carries {flags:#x}"),
                ));
            }
            let identity = decode_identity(reader, "tombstone operation")
                .map_err(|detail| corrupt("companion record", format!("{index}: {detail}")))?;
            lifecycle.tombstone_operation_id = identity;
        } else {
            lifecycle.memory_revision = reader.u64().map_err(|detail| {
                corrupt("companion memory revision", format!("{index}: {detail}"))
            })?;
            let operation_bytes = reader.array::<16>().map_err(|detail| {
                corrupt("companion memory operation", format!("{index}: {detail}"))
            })?;
            lifecycle.memory_operation_id = Identity::from_bytes(operation_bytes);
            let summary_length = reader.u16().map_err(|detail| {
                corrupt(
                    "companion memory summary length",
                    format!("{index}: {detail}"),
                )
            })? as usize;
            if summary_length > MAX_SUMMARY_BYTES {
                return Err(corrupt(
                    "companion memory summary length",
                    format!("{summary_length} exceeds limit {MAX_SUMMARY_BYTES}"),
                ));
            }
            let summary_bytes = reader.take_bytes(summary_length).map_err(|detail| {
                corrupt("companion memory summary", format!("{index}: {detail}"))
            })?;
            lifecycle.summary = String::from_utf8(summary_bytes.to_vec())
                .map_err(|_| corrupt("companion memory summary", "not valid UTF-8"))?;
            let mut queue = StoredCompanionQueue::default();
            if flags & FLAG_HAS_TASK != 0 {
                queue.current = decode_task(reader)
                    .map_err(|detail| corrupt("companion record", format!("{index}: {detail}")))?;
                queue.has_current = true;
            }
            if flags & FLAG_HAS_FIFO != 0 {
                queue.pending = decode_fifo(reader)
                    .map_err(|detail| corrupt("companion record", format!("{index}: {detail}")))?;
            }
            if queue.has_current || !queue.pending.is_empty() {
                queue.id = body.id;
                queues.push(queue);
            }
        }
        validate_v5_lifecycle(&lifecycle)
            .map_err(|detail| corrupt("companion record", format!("{index}: {detail}")))?;
        records.push(body);
        lifecycles.push(lifecycle);
    }
    if reader.remaining() != 0 {
        return Err(corrupt(
            "companion payload",
            format!("{} trailing bytes", reader.remaining()),
        ));
    }
    // The decoded aggregate must round-trip through the canonical encoder, so
    // a file that decodes can always be rewritten without silent repair.
    canonical_v5_parts(&CompanionSave {
        revision,
        agent_namespace_id: namespace,
        records: records.clone(),
        lifecycles: lifecycles.clone(),
        queues: queues.clone(),
    })?;
    Ok(StoredCompanions {
        source_schema: CURRENT_SCHEMA,
        revision,
        agent_namespace_id: namespace,
        records,
        lifecycles,
        queues,
    })
}

fn decode_identity(reader: &mut ByteReader<'_>, field: &str) -> Result<Identity, String> {
    let bytes = reader
        .array::<16>()
        .map_err(|detail| format!("companion {field}: {detail}"))?;
    let identity = Identity::from_bytes(bytes);
    if !identity.is_valid() {
        return Err(format!("invalid companion {field}"));
    }
    Ok(identity)
}

fn task_encoded_length(task: &StoredCompanionTask) -> usize {
    let mut length = TASK_COMMAND_PREFIX_LENGTH + task.command.len() + 2 + 4 + 1 + 1 + 8 + 8;
    for step in &task.plan_steps {
        length += plan_step_wire_length(step);
    }
    length
}

fn plan_step_wire_length(step: &PlanStep) -> usize {
    match step {
        PlanStep::GoTo(_) | PlanStep::Mine(_) => PLAN_STEP_LENGTH,
        PlanStep::Place { .. } => PLAN_STEP_LENGTH + 2,
        PlanStep::Follow(_) => 1 + 16,
    }
}

fn fifo_encoded_length(pending: &[String]) -> usize {
    let mut length = 2;
    for command in pending {
        length += TASK_COMMAND_PREFIX_LENGTH + command.len();
    }
    length
}

fn write_companion_payload_records(
    save: &CompanionSave,
    plan: &CompanionEncodePlan,
    writer: &mut SliceWriter<'_>,
) {
    for (position, &record_index) in plan.record_indices.iter().enumerate() {
        let body = &save.records[record_index];
        let lifecycle = &save.lifecycles[plan.lifecycle_indices[position]];
        append_body_slice(writer, body);
        let queue = plan
            .queue_indices
            .iter()
            .map(|&index| &save.queues[index])
            .find(|candidate| candidate.id == body.id);
        let mut flags = 0u8;
        if lifecycle.active {
            flags |= FLAG_ACTIVE;
        }
        if lifecycle.active && queue.is_some_and(|queue| queue.has_current) {
            flags |= FLAG_HAS_TASK;
        }
        if lifecycle.active && queue.is_some_and(|queue| !queue.pending.is_empty()) {
            flags |= FLAG_HAS_FIFO;
        }
        writer.u8(flags);
        writer.u64(lifecycle.memory_epoch);
        if !lifecycle.active {
            writer.bytes(&lifecycle.tombstone_operation_id.to_bytes());
            continue;
        }
        writer.u64(lifecycle.memory_revision);
        writer.bytes(&lifecycle.memory_operation_id.to_bytes());
        writer.u16(lifecycle.summary.len() as u16);
        writer.bytes(lifecycle.summary.as_bytes());
        if flags & FLAG_HAS_TASK != 0 {
            append_task_slice(writer, &queue.expect("task flag implies a queue").current);
        }
        if flags & FLAG_HAS_FIFO != 0 {
            append_fifo_slice(writer, &queue.expect("FIFO flag implies a queue").pending);
        }
    }
}

fn append_task_slice(writer: &mut SliceWriter<'_>, task: &StoredCompanionTask) {
    writer.u16(task.command.len() as u16);
    writer.bytes(task.command.as_bytes());
    writer.u16(task.plan_steps.len() as u16);
    for step in &task.plan_steps {
        append_plan_step_slice(writer, step);
    }
    writer.u32(task.step_index as u32);
    writer.u8(task.state);
    writer.u8(task.fail_reason);
    writer.u64(task.start_tick);
    writer.u64(task.deadline_ticks);
}

fn append_plan_step_slice(writer: &mut SliceWriter<'_>, step: &PlanStep) {
    match step {
        PlanStep::GoTo(target) => {
            writer.u8(PLAN_STEP_GO_TO);
            append_step_target(writer, *target);
        }
        PlanStep::Mine(target) => {
            writer.u8(PLAN_STEP_MINE);
            append_step_target(writer, *target);
        }
        PlanStep::Place { target, block } => {
            writer.u8(PLAN_STEP_PLACE);
            append_step_target(writer, *target);
            writer.u16(*block);
        }
        PlanStep::Follow(player_id) => {
            writer.u8(PLAN_STEP_FOLLOW);
            writer.bytes(&player_id.to_bytes());
        }
    }
}

fn append_step_target(writer: &mut SliceWriter<'_>, target: BlockPos) {
    writer.u32(target.x() as u32);
    writer.u32(target.y() as u32);
    writer.u32(target.z() as u32);
}

fn append_fifo_slice(writer: &mut SliceWriter<'_>, pending: &[String]) {
    writer.u16(pending.len() as u16);
    for command in pending {
        writer.u16(command.len() as u16);
        writer.bytes(command.as_bytes());
    }
}

fn append_body_slice(writer: &mut SliceWriter<'_>, body: &CompanionBody) {
    writer.bytes(&body.id.to_bytes());
    writer.u32(body.dimension as u32);
    for value in body.position {
        writer.f32(value);
    }
    writer.f32(body.yaw);
    writer.f32(body.pitch);
    writer.u8(body.inventory.hotbar.selected);
    for stack in &body.inventory.hotbar.slots {
        append_stack_slice(writer, stack);
    }
    for stack in &body.inventory.backpack {
        append_stack_slice(writer, stack);
    }
}

fn append_stack_slice(writer: &mut SliceWriter<'_>, stack: &ItemStack) {
    writer.u16(stack.item);
    writer.u8(stack.count);
    writer.u16(stack.durability);
}

fn decode_task(reader: &mut ByteReader<'_>) -> Result<StoredCompanionTask, String> {
    let command_length = reader
        .u16()
        .map_err(|detail| format!("companion task command length: {detail}"))?
        as usize;
    let command_bytes = reader
        .take_bytes(command_length)
        .map_err(|detail| format!("companion task command: {detail}"))?;
    let command = String::from_utf8(command_bytes.to_vec())
        .map_err(|_| "companion task command: not valid UTF-8".to_owned())?;
    let step_count = reader
        .u16()
        .map_err(|detail| format!("companion task plan length: {detail}"))?
        as usize;
    if step_count > MAX_PLAN_STEPS {
        return Err(format!(
            "companion task plan steps {step_count} exceeds limit {MAX_PLAN_STEPS}"
        ));
    }
    let mut plan_steps = Vec::with_capacity(step_count);
    for index in 0..step_count {
        let step = decode_plan_step(reader)
            .map_err(|detail| format!("companion task plan step {index}: {detail}"))?;
        plan_steps.push(step);
    }
    let step_index = reader
        .u32()
        .map_err(|detail| format!("companion task step index: {detail}"))?
        as i32;
    let state = reader
        .u8()
        .map_err(|detail| format!("companion task state: {detail}"))?;
    let fail_reason = reader
        .u8()
        .map_err(|detail| format!("companion task fail reason: {detail}"))?;
    let start_tick = reader
        .u64()
        .map_err(|detail| format!("companion task start tick: {detail}"))?;
    let deadline_ticks = reader
        .u64()
        .map_err(|detail| format!("companion task deadline: {detail}"))?;
    let task = StoredCompanionTask {
        command,
        plan_steps,
        step_index,
        state,
        start_tick,
        deadline_ticks,
        fail_reason,
    };
    validate_task(&task)?;
    Ok(task)
}

fn decode_plan_step(reader: &mut ByteReader<'_>) -> Result<PlanStep, String> {
    let kind = reader
        .u8()
        .map_err(|detail| format!("companion plan step kind: {detail}"))?;
    match kind {
        PLAN_STEP_GO_TO => Ok(PlanStep::GoTo(decode_step_target(reader)?)),
        PLAN_STEP_MINE => Ok(PlanStep::Mine(decode_step_target(reader)?)),
        PLAN_STEP_PLACE => Ok(PlanStep::Place {
            target: decode_step_target(reader)?,
            block: reader
                .u16()
                .map_err(|detail| format!("companion plan step block: {detail}"))?,
        }),
        PLAN_STEP_FOLLOW => {
            let player_id = reader
                .array::<16>()
                .map_err(|detail| format!("companion plan step player ID: {detail}"))?;
            Ok(PlanStep::Follow(PlayerId::from_bytes(player_id)))
        }
        _ => Err(format!("companion plan step kind {kind} is not delivered")),
    }
}

fn decode_step_target(reader: &mut ByteReader<'_>) -> Result<BlockPos, String> {
    let x = decode_step_coord(reader, "X")?;
    let y = decode_step_coord(reader, "Y")?;
    let z = decode_step_coord(reader, "Z")?;
    Ok(BlockPos::new(x, y, z))
}

fn decode_step_coord(reader: &mut ByteReader<'_>, field: &str) -> Result<i32, String> {
    reader
        .u32()
        .map(|value| value as i32)
        .map_err(|detail| format!("companion plan step {field}: {detail}"))
}

fn decode_fifo(reader: &mut ByteReader<'_>) -> Result<Vec<String>, String> {
    let count = reader
        .u16()
        .map_err(|detail| format!("companion FIFO count: {detail}"))? as usize;
    if count > MAX_FIFO_ENTRIES {
        return Err(format!(
            "companion FIFO depth {count} exceeds limit {MAX_FIFO_ENTRIES}"
        ));
    }
    if count == 0 {
        return Err("companion FIFO section without entries".to_owned());
    }
    let mut pending = Vec::with_capacity(count);
    for index in 0..count {
        let length = reader
            .u16()
            .map_err(|detail| format!("companion FIFO entry length: {detail}"))?
            as usize;
        let entry = reader
            .take_bytes(length)
            .map_err(|detail| format!("companion FIFO entry: {detail}"))?;
        let command = String::from_utf8(entry.to_vec())
            .map_err(|_| format!("companion FIFO entry {index}: not valid UTF-8"))?;
        validate_plan_text(&command, MAX_TASK_COMMAND_BYTES, true)
            .map_err(|detail| format!("companion FIFO entry {index}: {detail}"))?;
        pending.push(command);
    }
    Ok(pending)
}

fn decode_body(reader: &mut ByteReader<'_>) -> Result<CompanionBody, String> {
    let id_bytes = reader
        .array::<16>()
        .map_err(|detail| format!("companion ID: {detail}"))?;
    let id = PlayerId::from_bytes(id_bytes);
    let dimension = reader
        .u32()
        .map_err(|detail| format!("companion dimension: {detail}"))? as i32;
    let mut position = [0f32; 3];
    for value in &mut position {
        *value = reader
            .f32()
            .map_err(|detail| format!("companion position: {detail}"))?;
    }
    let yaw = reader
        .f32()
        .map_err(|detail| format!("companion yaw: {detail}"))?;
    let pitch = reader
        .f32()
        .map_err(|detail| format!("companion pitch: {detail}"))?;
    let mut inventory = Inventory::default();
    inventory.hotbar.selected = reader
        .u8()
        .map_err(|detail| format!("companion selected slot: {detail}"))?;
    for slot in &mut inventory.hotbar.slots {
        *slot =
            decode_stack(reader).map_err(|detail| format!("companion hotbar slot: {detail}"))?;
    }
    for slot in &mut inventory.backpack {
        *slot =
            decode_stack(reader).map_err(|detail| format!("companion backpack slot: {detail}"))?;
    }
    let body = CompanionBody {
        id,
        dimension,
        position,
        yaw,
        pitch,
        inventory,
    };
    validate_body(&body)?;
    Ok(body)
}

fn decode_stack(reader: &mut ByteReader<'_>) -> Result<ItemStack, String> {
    let item = reader
        .u16()
        .map_err(|detail| format!("companion item: {detail}"))?;
    let count = reader
        .u8()
        .map_err(|detail| format!("companion count: {detail}"))?;
    let durability = reader
        .u16()
        .map_err(|detail| format!("companion durability: {detail}"))?;
    Ok(ItemStack {
        item,
        count,
        durability,
    })
}

fn validate_body(body: &CompanionBody) -> Result<(), String> {
    if !body.id.is_valid() {
        return Err("invalid companion ID".to_owned());
    }
    if body.dimension != OVERWORLD {
        return Err(format!(
            "unsupported companion dimension {}",
            body.dimension
        ));
    }
    for value in body.position {
        if !value.is_finite() {
            return Err("non-finite companion position".to_owned());
        }
    }
    if !body.yaw.is_finite() {
        return Err("non-finite companion yaw".to_owned());
    }
    if !body.pitch.is_finite() || body.pitch < -core_half_pi() || body.pitch > core_half_pi() {
        return Err("invalid companion pitch".to_owned());
    }
    if !body.inventory.is_valid() {
        return Err("invalid companion inventory".to_owned());
    }
    Ok(())
}

fn core_half_pi() -> f32 {
    std::f32::consts::FRAC_PI_2
}

/// Validates one task payload: enum and pairing rules, command bounds, plan
/// structure, and the "plan only persists while running" field coupling.
///
/// Encoding and decoding share this gate for all current task invariants.
fn validate_task(task: &StoredCompanionTask) -> Result<(), String> {
    if !(TASK_QUEUED..=TASK_STOPPED).contains(&task.state) {
        return Err(format!("companion task state {} outside enum", task.state));
    }
    if task.state == TASK_FAILED {
        if !(TASK_FAIL_PLANNER_UNAVAILABLE..=TASK_FAIL_INVENTORY_FULL).contains(&task.fail_reason) {
            return Err(format!(
                "companion task fail reason {} invalid",
                task.fail_reason
            ));
        }
    } else if task.fail_reason != TASK_FAIL_NONE {
        return Err(format!(
            "companion task fail reason {} without failed state",
            task.fail_reason
        ));
    }
    validate_plan_text(&task.command, MAX_TASK_COMMAND_BYTES, true)
        .map_err(|detail| format!("companion task command: {detail}"))?;
    if task.state == TASK_RUNNING {
        if task.plan_steps.is_empty() {
            return Err("running companion task has no plan steps".to_owned());
        }
        if task.step_index < 0 || task.step_index as usize >= task.plan_steps.len() {
            return Err(format!(
                "companion task step index {} outside plan",
                task.step_index
            ));
        }
    } else if !task.plan_steps.is_empty()
        || task.step_index != 0
        || task.start_tick != 0
        || task.deadline_ticks != 0
    {
        return Err("companion task keeps plan progress outside running state".to_owned());
    }
    if task.plan_steps.len() > MAX_PLAN_STEPS {
        return Err(format!(
            "companion task plan steps {} exceeds limit {MAX_PLAN_STEPS}",
            task.plan_steps.len()
        ));
    }
    for (index, step) in task.plan_steps.iter().enumerate() {
        validate_plan_step(step, index, task.plan_steps.len())?;
    }
    if task
        .plan_steps
        .iter()
        .any(|step| matches!(step, PlanStep::Follow(_)))
        && task.deadline_ticks != 0
    {
        return Err(format!(
            "companion follow task keeps deadline {}",
            task.deadline_ticks
        ));
    }
    Ok(())
}

fn validate_plan_step(step: &PlanStep, index: usize, total: usize) -> Result<(), String> {
    match step {
        PlanStep::GoTo(target) | PlanStep::Mine(target) | PlanStep::Place { target, .. } => {
            if !(MIN_Y..MAX_Y).contains(&target.y()) {
                return Err(format!(
                    "companion task plan step {index} Y={} outside world",
                    target.y()
                ));
            }
        }
        PlanStep::Follow(player_id) => {
            if !player_id.is_valid() {
                return Err(format!(
                    "companion task plan step {index} follow target invalid"
                ));
            }
            if index != total - 1 {
                return Err(format!(
                    "companion task plan step {index} follow is not last"
                ));
            }
        }
    }
    Ok(())
}

/// Validates a set of queue payloads: non-empty, unique IDs, each referencing
/// an existing record, and every task and FIFO entry bounded.
fn validate_queues(
    queues: &[StoredCompanionQueue],
    records: &[CompanionBody],
) -> Result<(), String> {
    let mut seen: Vec<PlayerId> = Vec::with_capacity(queues.len());
    for (index, queue) in queues.iter().enumerate() {
        validate_queue(queue).map_err(|detail| format!("companion queue {index}: {detail}"))?;
        if seen.contains(&queue.id) {
            return Err("duplicate companion queue ID".to_owned());
        }
        if !records.iter().any(|body| body.id == queue.id) {
            return Err("companion queue without body record".to_owned());
        }
        seen.push(queue.id);
    }
    Ok(())
}

/// Validates one queue payload.
///
/// When `has_current` is false the current task does not reach the disk, so it
/// must be entirely zero: a nonzero value cannot be expressed on disk and
/// accepting it would silently drop data.
fn validate_queue(queue: &StoredCompanionQueue) -> Result<(), String> {
    if !queue.has_current && queue.pending.is_empty() {
        return Err("empty companion queue".to_owned());
    }
    if !queue.id.is_valid() {
        return Err("invalid companion queue ID".to_owned());
    }
    if queue.has_current {
        validate_task(&queue.current)?;
    } else if !task_is_zero(&queue.current) {
        return Err("companion queue keeps current task without HasCurrent".to_owned());
    }
    if queue.pending.len() > MAX_FIFO_ENTRIES {
        return Err(format!(
            "companion FIFO depth {} exceeds limit {MAX_FIFO_ENTRIES}",
            queue.pending.len()
        ));
    }
    for (index, command) in queue.pending.iter().enumerate() {
        validate_plan_text(command, MAX_TASK_COMMAND_BYTES, true)
            .map_err(|detail| format!("companion FIFO entry {index}: {detail}"))?;
    }
    Ok(())
}

/// Validates the persisted summary boundary: at most
/// [`MAX_SUMMARY_BYTES`] bytes, valid UTF-8, and no NUL. An empty string is
/// legal and means "no summary"; the save boundary imposes no non-empty rule.
fn validate_summary(summary: &str) -> Result<(), String> {
    if summary.len() > MAX_SUMMARY_BYTES {
        return Err(format!(
            "companion summary {} bytes exceeds limit {MAX_SUMMARY_BYTES}",
            summary.len()
        ));
    }
    if summary.contains('\0') {
        return Err("companion summary contains NUL".to_owned());
    }
    Ok(())
}

/// Reports whether a task payload is entirely zero.
fn task_is_zero(task: &StoredCompanionTask) -> bool {
    task.command.is_empty()
        && task.plan_steps.is_empty()
        && task.step_index == 0
        && task.state == 0
        && task.start_tick == 0
        && task.deadline_ticks == 0
        && task.fail_reason == TASK_FAIL_NONE
}

/// Validates one v5 lifecycle record.
fn validate_v5_lifecycle(lifecycle: &StoredCompanionLifecycle) -> Result<(), String> {
    if !lifecycle.id.is_valid() {
        return Err("invalid companion lifecycle ID".to_owned());
    }
    if lifecycle.memory_epoch == 0 {
        return Err("zero companion memory epoch".to_owned());
    }
    if lifecycle.active {
        if !lifecycle.tombstone_operation_id.is_zero() {
            return Err("active companion carries tombstone".to_owned());
        }
        if lifecycle.memory_revision == 0 {
            if !lifecycle.memory_operation_id.is_zero() || !lifecycle.summary.is_empty() {
                return Err("invalid canonical-zero companion memory".to_owned());
            }
            return Ok(());
        }
        if !lifecycle.memory_operation_id.is_valid() {
            return Err("invalid companion memory operation".to_owned());
        }
        validate_summary(&lifecycle.summary)?;
        return Ok(());
    }
    if lifecycle.memory_revision != 0
        || !lifecycle.memory_operation_id.is_zero()
        || !lifecycle.summary.is_empty()
    {
        return Err("inactive companion carries memory mirror".to_owned());
    }
    if !lifecycle.tombstone_operation_id.is_valid() {
        return Err("invalid companion tombstone operation".to_owned());
    }
    Ok(())
}

/// Canonicalizes a save request into sorted, validated parts.
fn canonical_v5_parts(
    save: &CompanionSave,
) -> StorageResult<(
    Vec<CompanionBody>,
    Vec<StoredCompanionLifecycle>,
    Vec<StoredCompanionQueue>,
)> {
    canonical_v5_parts_borrowed(
        save.revision,
        save.agent_namespace_id,
        &save.records,
        &save.lifecycles,
        &save.queues,
    )
}

// Bootstrap borrows the decoded fields so malformed task payloads never need an unchecked clone.
fn canonical_v5_parts_borrowed(
    revision: u64,
    namespace: Identity,
    body_records: &[CompanionBody],
    lifecycles: &[StoredCompanionLifecycle],
    queues: &[StoredCompanionQueue],
) -> StorageResult<(
    Vec<CompanionBody>,
    Vec<StoredCompanionLifecycle>,
    Vec<StoredCompanionQueue>,
)> {
    if revision == 0 {
        return Err(corrupt("companion revision", "zero revision"));
    }
    if !namespace.is_valid() {
        return Err(corrupt(
            "companion agent namespace",
            "not a canonical UUIDv4",
        ));
    }
    // Count gates run before any clone or per-record scan. A 65-body request
    // must report the count even when the first body is also invalid, and an
    // oversized queue list must not be copied in order to discover that.
    if body_records.len() > MAX_STORED {
        return Err(corrupt(
            "companion count",
            format!("{} exceeds limit {MAX_STORED}", body_records.len()),
        ));
    }
    if lifecycles.len() != body_records.len() {
        return Err(corrupt(
            "companion lifecycles",
            "set does not match records",
        ));
    }
    if queues.len() > MAX_ACTIVE {
        return Err(corrupt(
            "companion queues",
            format!("{} exceeds limit {MAX_ACTIVE}", queues.len()),
        ));
    }
    // Sort bounded references so malformed variable-length payloads are never
    // copied before the complete aggregate has passed admission.
    let mut records: Vec<_> = body_records.iter().collect();
    records.sort_by_key(|left| left.id.to_bytes());
    for (index, body) in records.iter().enumerate() {
        validate_body(body)
            .map_err(|detail| corrupt("companion record", format!("{index}: {detail}")))?;
        if index > 0 && records[index - 1].id == body.id {
            return Err(corrupt("companion records", "duplicate companion ID"));
        }
    }
    let mut lifecycles: Vec<_> = lifecycles.iter().collect();
    lifecycles.sort_by_key(|left| left.id.to_bytes());
    let mut active: Vec<PlayerId> = Vec::new();
    for (index, lifecycle) in lifecycles.iter().enumerate() {
        if index > 0 && lifecycles[index - 1].id == lifecycle.id {
            return Err(corrupt("companion lifecycles", "duplicate ID"));
        }
        if lifecycle.id != records[index].id {
            return Err(corrupt(
                "companion lifecycles",
                "set does not match records",
            ));
        }
        validate_v5_lifecycle(lifecycle)
            .map_err(|detail| corrupt("companion lifecycle", format!("{index}: {detail}")))?;
        if lifecycle.active {
            active.push(lifecycle.id);
        }
    }
    if active.len() > MAX_ACTIVE {
        return Err(corrupt(
            "companion active count",
            format!("{} exceeds limit {MAX_ACTIVE}", active.len()),
        ));
    }
    validate_queues(queues, body_records).map_err(|detail| corrupt("companion queues", detail))?;
    let mut queues: Vec<_> = queues.iter().collect();
    queues.sort_by_key(|left| left.id.to_bytes());
    for queue in &queues {
        if !active.contains(&queue.id) {
            return Err(corrupt(
                "companion queues",
                "inactive companion carries task or FIFO",
            ));
        }
    }
    Ok((
        records.into_iter().cloned().collect(),
        lifecycles.into_iter().cloned().collect(),
        queues.into_iter().cloned().collect(),
    ))
}

/// Validates bounded plan text: valid UTF-8, no control characters, within the
/// byte ceiling, and non-blank when required.
fn validate_plan_text(
    value: &str,
    max_bytes: usize,
    require_non_empty: bool,
) -> Result<(), String> {
    if value.len() > max_bytes {
        return Err(format!("{} bytes exceeds limit {max_bytes}", value.len()));
    }
    if value.chars().any(char::is_control) {
        return Err("contains a control character".to_owned());
    }
    if require_non_empty && value.trim().is_empty() {
        return Err("is empty".to_owned());
    }
    Ok(())
}
