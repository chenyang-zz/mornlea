use super::*;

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
