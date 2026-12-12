use super::*;

pub(super) fn validate_body(body: &CompanionBody) -> Result<(), String> {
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
pub(super) fn validate_task(task: &StoredCompanionTask) -> Result<(), String> {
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
pub(super) fn validate_queues(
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
pub(super) fn validate_v5_lifecycle(lifecycle: &StoredCompanionLifecycle) -> Result<(), String> {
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
pub(super) fn canonical_v5_parts(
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
pub(super) fn canonical_v5_parts_borrowed(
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
pub(super) fn validate_plan_text(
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
