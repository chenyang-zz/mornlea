use super::*;

/// The canonical uvarint length prefix one text slot carries.
///
/// The value gate has already admitted the slot, so the length is inside the
/// slot's byte bound and the conversion cannot fail.
pub(super) fn prefix_value(length: usize) -> u32 {
    u32::try_from(length).expect("validated chat event text fits its length prefix")
}

/// The exact encoded length of one canonical uvarint length prefix.
pub(super) fn prefix_len(length: usize) -> usize {
    canonical_uvarint_length(u32::try_from(length).unwrap_or(u32::MAX))
}

/// Builds the checked companion speaker every companion-bearing branch
/// carries.
///
/// The value gate has already admitted the identity and the name, so the
/// checked constructors cannot fail here; a failure is therefore a crate bug
/// rather than a record the authority could have published.
pub(super) fn companion_speaker(
    id: &[u8; 16],
    name: String,
) -> Result<CompanionSpeaker, ProtocolError> {
    let identity = CompanionId::try_from_bytes(*id).map_err(|_| ProtocolError::InvalidIdentity)?;
    let name = CompanionName::try_from_canonical(name).map_err(|_| ProtocolError::InvalidString)?;
    Ok(CompanionSpeaker::new(identity, name))
}

/// Wraps the restated command through the domain rule the gate already
/// applied.
pub(super) fn command_text(command: String) -> Result<CommandText, ProtocolError> {
    CommandText::try_from_canonical(command).map_err(|_| ProtocolError::InvalidString)
}

/// Wraps the model-generated line through the domain rule the gate already
/// applied.
pub(super) fn speech_text(speech: String) -> Result<SpeechText, ProtocolError> {
    SpeechText::try_from_canonical(speech).map_err(|_| ProtocolError::InvalidString)
}

/// Maps one task kind, with the failed kind's reason, to the closed lifecycle
/// state, or reports that the kind is not a task fact.
pub(super) fn task_state(kind: u8, reason: u8) -> Option<TaskState> {
    Some(match kind {
        CHAT_EVENT_TASK_STARTED => TaskState::Started,
        CHAT_EVENT_TASK_PROGRESS => TaskState::Progress,
        CHAT_EVENT_TASK_COMPLETED => TaskState::Completed,
        CHAT_EVENT_TASK_TIMED_OUT => TaskState::TimedOut,
        CHAT_EVENT_TASK_STOPPED => TaskState::Stopped,
        CHAT_EVENT_TASK_FAILED => TaskState::Failed(task_failure(reason)?),
        _ => return None,
    })
}

/// Maps one reason value to the closed failure reason, or reports that the
/// value is outside the published enum.
fn task_failure(reason: u8) -> Option<TaskFailure> {
    Some(match reason {
        TASK_FAIL_PLANNER_UNAVAILABLE => TaskFailure::PlannerUnavailable,
        TASK_FAIL_INVALID_PLAN => TaskFailure::InvalidPlan,
        TASK_FAIL_PATH_UNREACHABLE => TaskFailure::PathUnreachable,
        TASK_FAIL_WORLD_CHANGED => TaskFailure::WorldChanged,
        TASK_FAIL_INVENTORY_FULL => TaskFailure::InventoryFull,
        _ => return None,
    })
}

/// Maps one closed lifecycle state back to its kind and reason slot.
pub(super) fn task_kind_and_reason(state: &TaskState) -> (u8, u8) {
    match state {
        TaskState::Started => (CHAT_EVENT_TASK_STARTED, CHAT_REJECT_NONE),
        TaskState::Progress => (CHAT_EVENT_TASK_PROGRESS, CHAT_REJECT_NONE),
        TaskState::Completed => (CHAT_EVENT_TASK_COMPLETED, CHAT_REJECT_NONE),
        TaskState::TimedOut => (CHAT_EVENT_TASK_TIMED_OUT, CHAT_REJECT_NONE),
        TaskState::Stopped => (CHAT_EVENT_TASK_STOPPED, CHAT_REJECT_NONE),
        TaskState::Failed(failure) => {
            let reason = match failure {
                TaskFailure::PlannerUnavailable => TASK_FAIL_PLANNER_UNAVAILABLE,
                TaskFailure::InvalidPlan => TASK_FAIL_INVALID_PLAN,
                TaskFailure::PathUnreachable => TASK_FAIL_PATH_UNREACHABLE,
                TaskFailure::WorldChanged => TASK_FAIL_WORLD_CHANGED,
                TaskFailure::InventoryFull => TASK_FAIL_INVENTORY_FULL,
            };
            (CHAT_EVENT_TASK_FAILED, reason)
        }
    }
}
