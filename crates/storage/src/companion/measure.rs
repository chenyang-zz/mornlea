use super::encode::{FIFO_COUNT_PREFIX_LENGTH, TASK_FIXED_OVERHEAD, task_encoded_length};
use super::*;

/// Borrowed task view for zero-clone wire validation and length checks.
#[derive(Clone, Copy, Debug)]
pub enum BorrowedCompanionTask<'a> {
    Queued(&'a str),
    Running(&'a StoredCompanionTask),
}

/// Borrowed per-companion queue view for zero-clone wire validation and length checks.
#[derive(Clone, Copy, Debug)]
pub struct BorrowedCompanionQueue<'a> {
    pub id: PlayerId,
    pub current: Option<BorrowedCompanionTask<'a>>,
    pub pending: &'a [&'a str],
}

/// Reports the exact on-disk byte length for `save`'s records and lifecycles paired with
/// borrowed `queues`, validating every record, lifecycle, task, and FIFO entry without
/// cloning `CompanionSave` or heap-allocating on the valid path.
pub fn encoded_len_borrowed(
    save: &CompanionSave,
    queues: &[BorrowedCompanionQueue<'_>],
) -> StorageResult<usize> {
    if save.revision == 0 {
        return Err(corrupt("companion revision", "zero revision"));
    }
    if !save.agent_namespace_id.is_valid() {
        return Err(corrupt(
            "companion agent namespace",
            "not a canonical UUIDv4",
        ));
    }
    let count = save.records.len();
    if count > MAX_STORED {
        return Err(corrupt(
            "companion count",
            format!("{count} exceeds limit {MAX_STORED}"),
        ));
    }
    if save.lifecycles.len() != count {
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

    let mut record_indices = [0usize; MAX_STORED];
    let mut lifecycle_indices = [0usize; MAX_STORED];
    for i in 0..count {
        record_indices[i] = i;
        lifecycle_indices[i] = i;
    }
    let record_slice = &mut record_indices[..count];
    if !record_slice
        .windows(2)
        .all(|w| save.records[w[0]].id.to_bytes() < save.records[w[1]].id.to_bytes())
    {
        record_slice.sort_unstable_by_key(|&index| save.records[index].id.to_bytes());
    }
    let lifecycle_slice = &mut lifecycle_indices[..count];
    if !lifecycle_slice
        .windows(2)
        .all(|w| save.lifecycles[w[0]].id.to_bytes() < save.lifecycles[w[1]].id.to_bytes())
    {
        lifecycle_slice.sort_unstable_by_key(|&index| save.lifecycles[index].id.to_bytes());
    }

    validate_borrowed_queues(queues)?;

    let mut active = [PlayerId::default(); MAX_ACTIVE];
    let mut active_len = 0usize;
    let mut payload_length = save.agent_namespace_id.to_bytes().len();
    for pos in 0..count {
        let body = &save.records[record_slice[pos]];
        validate_body(body)
            .map_err(|detail| corrupt("companion record", format!("{pos}: {detail}")))?;
        if pos > 0 && save.records[record_slice[pos - 1]].id == body.id {
            return Err(corrupt("companion records", "duplicate companion ID"));
        }
        let lifecycle = &save.lifecycles[lifecycle_slice[pos]];
        if pos > 0 && save.lifecycles[lifecycle_slice[pos - 1]].id == lifecycle.id {
            return Err(corrupt("companion lifecycles", "duplicate ID"));
        }
        if lifecycle.id != body.id {
            return Err(corrupt(
                "companion lifecycles",
                "set does not match records",
            ));
        }
        validate_lifecycle(lifecycle)
            .map_err(|detail| corrupt("companion lifecycle", format!("{pos}: {detail}")))?;

        let mut record_length = RECORD_LENGTH
            .checked_add(1)
            .and_then(|value| value.checked_add(8))
            .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
        if !lifecycle.active {
            record_length = record_length
                .checked_add(Identity::default().to_bytes().len())
                .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
        } else {
            if active_len >= MAX_ACTIVE {
                return Err(corrupt(
                    "companion active count",
                    format!("{} exceeds limit {MAX_ACTIVE}", active_len + 1),
                ));
            }
            active[active_len] = lifecycle.id;
            active_len += 1;
            record_length = record_length
                .checked_add(8)
                .and_then(|value| value.checked_add(Identity::default().to_bytes().len()))
                .and_then(|value| value.checked_add(SUMMARY_PREFIX_LENGTH))
                .and_then(|value| value.checked_add(lifecycle.summary.len()))
                .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
            if let Some(queue) = queues.iter().find(|candidate| candidate.id == body.id) {
                record_length = add_borrowed_queue_length(record_length, queue)?;
            }
        }
        payload_length = payload_length
            .checked_add(record_length)
            .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
    }

    for queue in queues {
        if !active[..active_len].contains(&queue.id) {
            return Err(corrupt(
                "companion queues",
                "inactive companion carries task or FIFO",
            ));
        }
    }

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

fn validate_borrowed_queues(queues: &[BorrowedCompanionQueue<'_>]) -> StorageResult<()> {
    let mut seen = [PlayerId::default(); MAX_ACTIVE];
    for (index, queue) in queues.iter().enumerate() {
        if queue.current.is_none() && queue.pending.is_empty() {
            return Err(corrupt(
                "companion queues",
                format!("companion queue {index}: empty companion queue"),
            ));
        }
        if !queue.id.is_valid() {
            return Err(corrupt(
                "companion queues",
                format!("companion queue {index}: invalid companion queue ID"),
            ));
        }
        if seen[..index].contains(&queue.id) {
            return Err(corrupt("companion queues", "duplicate companion queue ID"));
        }
        seen[index] = queue.id;
        if let Some(current) = queue.current {
            match current {
                BorrowedCompanionTask::Queued(command) => {
                    validate_plan_text(command, MAX_TASK_COMMAND_BYTES, true).map_err(
                        |detail| {
                            corrupt(
                                "companion queues",
                                format!(
                                    "companion queue {index}: companion task command: {detail}"
                                ),
                            )
                        },
                    )?;
                }
                BorrowedCompanionTask::Running(task) => {
                    if task.state != TASK_RUNNING {
                        return Err(corrupt(
                            "companion queues",
                            format!("companion queue {index}: expected running companion task"),
                        ));
                    }
                    validate_task(task).map_err(|detail| {
                        corrupt(
                            "companion queues",
                            format!("companion queue {index}: {detail}"),
                        )
                    })?;
                }
            }
        }
        if queue.pending.len() > MAX_FIFO_ENTRIES {
            return Err(corrupt(
                "companion queues",
                format!(
                    "companion queue {index}: companion FIFO count {} exceeds limit {MAX_FIFO_ENTRIES}",
                    queue.pending.len()
                ),
            ));
        }
        for (pending_idx, command) in queue.pending.iter().enumerate() {
            validate_plan_text(command, MAX_TASK_COMMAND_BYTES, true).map_err(|detail| {
                corrupt(
                    "companion queues",
                    format!(
                        "companion queue {index}: companion FIFO entry {pending_idx}: {detail}"
                    ),
                )
            })?;
        }
    }
    Ok(())
}

fn add_borrowed_queue_length(
    mut record_length: usize,
    queue: &BorrowedCompanionQueue<'_>,
) -> StorageResult<usize> {
    if let Some(current) = queue.current {
        let task_len = match current {
            BorrowedCompanionTask::Queued(command) => TASK_COMMAND_PREFIX_LENGTH
                .checked_add(command.len())
                .and_then(|value| value.checked_add(TASK_FIXED_OVERHEAD))
                .ok_or_else(|| corrupt("companion payload length", "overflow"))?,
            BorrowedCompanionTask::Running(task) => task_encoded_length(task),
        };
        record_length = record_length
            .checked_add(task_len)
            .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
    }
    if !queue.pending.is_empty() {
        let mut fifo_len = FIFO_COUNT_PREFIX_LENGTH;
        for command in queue.pending {
            fifo_len = fifo_len
                .checked_add(TASK_COMMAND_PREFIX_LENGTH)
                .and_then(|value| value.checked_add(command.len()))
                .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
        }
        record_length = record_length
            .checked_add(fifo_len)
            .ok_or_else(|| corrupt("companion payload length", "overflow"))?;
    }
    Ok(record_length)
}
