use super::support::{
    DispatchError, JsonMap, assert_domain_normalized, execute_topic, input_object, invalid_case,
    normalize_u64, normalize_uuid, normalized_error, normalized_ok, parse_uuid_hex,
    required_string, required_u64,
};
use crate::runtime_corpus::{CorpusConsumer, FrozenCase};
use domain::{
    ChatBody, ChatEvent, ChatEventParts, CommandText, CompanionId, CompanionName, CompanionSpeaker,
    DisplayName, DomainError, PlayerId, SpeechText, TaskFailure, TaskState,
};
use serde_json::Value;

pub const EXPECTED_COUNT: usize = 44;

const RULE: &str = "chat";

const KIND_ACCEPTED: u64 = 1;
const KIND_REJECTED: u64 = 2;
const KIND_TASK_STARTED: u64 = 3;
const KIND_TASK_PROGRESS: u64 = 4;
const KIND_TASK_COMPLETED: u64 = 5;
const KIND_TASK_FAILED: u64 = 6;
const KIND_TASK_TIMED_OUT: u64 = 7;
const KIND_TASK_STOPPED: u64 = 8;
const KIND_SPEECH: u64 = 9;

const REASON_NONE: u64 = 0;
const REASON_INVALID_FORMAT: u64 = 1;
const REASON_UNKNOWN_COMPANION: u64 = 2;
const REASON_QUEUE_FULL: u64 = 4;
const REASON_NOT_FOLLOWING: u64 = 5;

const TASK_FAIL_MIN: u64 = 16;
const TASK_FAIL_MAX: u64 = 20;

const MAX_WIRE_BYTE: u64 = 255;

pub fn owns(case: &FrozenCase) -> bool {
    if case.consumer != CorpusConsumer::Domain
        || case.family != "domain.event"
        || case.version != "1"
        || case.operation != "admit"
    {
        return false;
    }
    match case
        .input_json
        .as_ref()
        .and_then(|v| v.get("rule"))
        .and_then(|v| v.as_str())
    {
        Some(rule) => rule == RULE,
        None => false,
    }
}

pub fn execute(case: &FrozenCase) -> Result<serde_json::Value, DispatchError> {
    let input = input_object(case)?;
    let rule = required_string(case, input, "rule")?;
    if rule != RULE {
        return Err(invalid_case(
            case,
            format!("unknown chat event rule '{rule}'"),
        ));
    }
    let raw = parse_raw(case, input)?;
    match classify(&raw) {
        Some(rejection) => {
            verify_rejection(case, &raw, &rejection)?;
            chat_error(case, &raw, &rejection)
        }
        None => execute_accepted(case, &raw),
    }
}

struct Rejection {
    category: &'static str,
    rule: &'static str,
    proof: Option<Proof>,
}

enum Proof {
    ZeroEventId,
    PlayerIdentity,
    CompanionIdentity,
    PlayerName,
    CompanionName,
    CommandText,
    SpeechText,
}

impl Proof {
    fn expected_error(&self) -> DomainError {
        match self {
            Proof::ZeroEventId | Proof::PlayerIdentity | Proof::CompanionIdentity => {
                DomainError::InvalidIdentity
            }
            Proof::PlayerName | Proof::CompanionName | Proof::CommandText | Proof::SpeechText => {
                DomainError::InvalidText
            }
        }
    }
}

struct RawChat {
    event_id: u64,
    event_id_text: String,
    player_id: [u8; 16],
    player_id_text: String,
    companion_id: [u8; 16],
    companion_id_text: String,
    player_name: String,
    companion_name: String,
    kind: u64,
    reason: u64,
    command: String,
    speech: String,
}

fn parse_raw(case: &FrozenCase, input: &JsonMap) -> Result<RawChat, DispatchError> {
    let event_id_text = required_string(case, input, "event_id")?.to_string();
    let event_id = event_id_text
        .parse::<u64>()
        .map_err(|_| invalid_case(case, "event_id is not a decimal u64 token"))?;
    let player_id_text = required_string(case, input, "player_id")?.to_string();
    let player_id = parse_uuid_hex(case, "player_id", &player_id_text)?;
    let companion_id_text = required_string(case, input, "companion_id")?.to_string();
    let companion_id = parse_uuid_hex(case, "companion_id", &companion_id_text)?;
    let kind = required_u64(case, input, "kind")?;
    if kind > MAX_WIRE_BYTE {
        return Err(invalid_case(
            case,
            format!("kind {kind} is outside the wire byte range"),
        ));
    }
    let reason = required_u64(case, input, "reason")?;
    if reason > MAX_WIRE_BYTE {
        return Err(invalid_case(
            case,
            format!("reason {reason} is outside the wire byte range"),
        ));
    }
    Ok(RawChat {
        event_id,
        event_id_text,
        player_id,
        player_id_text,
        companion_id,
        companion_id_text,
        player_name: required_string(case, input, "player_name")?.to_string(),
        companion_name: required_string(case, input, "companion_name")?.to_string(),
        kind,
        reason,
        command: required_string(case, input, "command")?.to_string(),
        speech: required_string(case, input, "speech")?.to_string(),
    })
}

fn classify(raw: &RawChat) -> Option<Rejection> {
    if raw.event_id == 0 {
        return Some(Rejection {
            category: "invalid-identity",
            rule: "chat_event.event_id",
            proof: Some(Proof::ZeroEventId),
        });
    }
    if PlayerId::try_from_bytes(raw.player_id).is_err() {
        return Some(Rejection {
            category: "invalid-identity",
            rule: "chat_event.player_id",
            proof: Some(Proof::PlayerIdentity),
        });
    }
    if DisplayName::try_from_canonical(raw.player_name.clone()).is_err() {
        return Some(Rejection {
            category: "invalid-value",
            rule: "chat_event.player_name",
            proof: Some(Proof::PlayerName),
        });
    }
    if raw.kind != KIND_SPEECH && !raw.speech.is_empty() {
        return Some(Rejection {
            category: "invalid-value",
            rule: "chat_event.speech",
            proof: None,
        });
    }
    match raw.kind {
        KIND_ACCEPTED => {
            if raw.reason != REASON_NONE {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.reason",
                    proof: None,
                });
            }
            classify_companion_name_command(raw)
        }
        KIND_REJECTED => classify_rejected_branch(raw),
        KIND_TASK_STARTED | KIND_TASK_PROGRESS | KIND_TASK_COMPLETED | KIND_TASK_TIMED_OUT
        | KIND_TASK_STOPPED => {
            if raw.reason != REASON_NONE {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.reason",
                    proof: None,
                });
            }
            classify_companion_name_command(raw)
        }
        KIND_TASK_FAILED => {
            if !(TASK_FAIL_MIN..=TASK_FAIL_MAX).contains(&raw.reason) {
                return Some(Rejection {
                    category: "invalid-enum",
                    rule: "chat_event.task_failed.reason",
                    proof: None,
                });
            }
            classify_companion_name_command(raw)
        }
        KIND_SPEECH => {
            if raw.reason != REASON_NONE {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.reason",
                    proof: None,
                });
            }
            if !raw.command.is_empty() {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.command",
                    proof: None,
                });
            }
            if CompanionId::try_from_bytes(raw.companion_id).is_err() {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.companion_id",
                    proof: Some(Proof::CompanionIdentity),
                });
            }
            if CompanionName::try_from_canonical(raw.companion_name.clone()).is_err() {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.companion_name",
                    proof: Some(Proof::CompanionName),
                });
            }
            if SpeechText::try_from_canonical(raw.speech.clone()).is_err() {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.speech",
                    proof: Some(Proof::SpeechText),
                });
            }
            None
        }
        _ => Some(Rejection {
            category: "invalid-enum",
            rule: "chat_event.kind",
            proof: None,
        }),
    }
}

fn classify_companion_name_command(raw: &RawChat) -> Option<Rejection> {
    if CompanionId::try_from_bytes(raw.companion_id).is_err() {
        return Some(Rejection {
            category: "invalid-value",
            rule: "chat_event.companion_id",
            proof: Some(Proof::CompanionIdentity),
        });
    }
    if CompanionName::try_from_canonical(raw.companion_name.clone()).is_err() {
        return Some(Rejection {
            category: "invalid-value",
            rule: "chat_event.companion_name",
            proof: Some(Proof::CompanionName),
        });
    }
    if CommandText::try_from_canonical(raw.command.clone()).is_err() {
        return Some(Rejection {
            category: "invalid-value",
            rule: "chat_event.command",
            proof: Some(Proof::CommandText),
        });
    }
    None
}

fn classify_rejected_branch(raw: &RawChat) -> Option<Rejection> {
    match raw.reason {
        REASON_INVALID_FORMAT => {
            if raw.companion_id != [0u8; 16] {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.companion_id",
                    proof: None,
                });
            }
            if !raw.command.is_empty() {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.command",
                    proof: None,
                });
            }
            if !raw.companion_name.is_empty() {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.companion_name",
                    proof: None,
                });
            }
            None
        }
        REASON_UNKNOWN_COMPANION => {
            if raw.companion_id != [0u8; 16] {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.companion_id",
                    proof: None,
                });
            }
            if !raw.command.is_empty() {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.command",
                    proof: None,
                });
            }
            if CompanionName::try_from_canonical(raw.companion_name.clone()).is_err() {
                return Some(Rejection {
                    category: "invalid-value",
                    rule: "chat_event.companion_name",
                    proof: Some(Proof::CompanionName),
                });
            }
            None
        }
        REASON_QUEUE_FULL | REASON_NOT_FOLLOWING => classify_companion_name_command(raw),
        _ => Some(Rejection {
            category: "invalid-enum",
            rule: "chat_event.rejected.reason",
            proof: None,
        }),
    }
}

fn classification_conflict(case: &FrozenCase, rule: &str) -> DispatchError {
    invalid_case(
        case,
        format!("classification '{rule}' disagrees with the Rust constructor"),
    )
}

fn verify_rejection(
    case: &FrozenCase,
    raw: &RawChat,
    rejection: &Rejection,
) -> Result<(), DispatchError> {
    let Some(proof) = &rejection.proof else {
        return Ok(());
    };
    let verdict: Result<(), DomainError> = match proof {
        Proof::ZeroEventId => ChatEvent::try_new(ChatEventParts {
            event_id: 0,
            player_id: PlayerId::try_from_bytes(SYNTHETIC_PLAYER_ID)
                .expect("synthetic player identity is a valid UUIDv4"),
            player_name: DisplayName::try_from_canonical("Probe".to_string())
                .expect("synthetic player name is canonical"),
            body: ChatBody::InvalidFormat,
        })
        .map(|_| ()),
        Proof::PlayerIdentity => PlayerId::try_from_bytes(raw.player_id).map(|_| ()),
        Proof::CompanionIdentity => CompanionId::try_from_bytes(raw.companion_id).map(|_| ()),
        Proof::PlayerName => DisplayName::try_from_canonical(raw.player_name.clone()).map(|_| ()),
        Proof::CompanionName => {
            CompanionName::try_from_canonical(raw.companion_name.clone()).map(|_| ())
        }
        Proof::CommandText => CommandText::try_from_canonical(raw.command.clone()).map(|_| ()),
        Proof::SpeechText => SpeechText::try_from_canonical(raw.speech.clone()).map(|_| ()),
    };
    match verdict {
        Err(error) if error == proof.expected_error() => Ok(()),
        _ => Err(classification_conflict(case, rejection.rule)),
    }
}

const SYNTHETIC_PLAYER_ID: [u8; 16] = [
    0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
];

fn construct_body(case: &FrozenCase, raw: &RawChat) -> Result<ChatBody, DispatchError> {
    let conflict = |error: DomainError| construction_conflict(case, error);
    let companion = || -> Result<CompanionSpeaker, DomainError> {
        Ok(CompanionSpeaker::new(
            CompanionId::try_from_bytes(raw.companion_id)?,
            CompanionName::try_from_canonical(raw.companion_name.clone())?,
        ))
    };
    let command = || CommandText::try_from_canonical(raw.command.clone());
    Ok(match (raw.kind, raw.reason) {
        (KIND_ACCEPTED, REASON_NONE) => ChatBody::Accepted {
            companion: companion().map_err(conflict)?,
            command: command().map_err(conflict)?,
        },
        (KIND_REJECTED, REASON_INVALID_FORMAT) => ChatBody::InvalidFormat,
        (KIND_REJECTED, REASON_UNKNOWN_COMPANION) => ChatBody::UnknownCompanion {
            name: CompanionName::try_from_canonical(raw.companion_name.clone())
                .map_err(conflict)?,
        },
        (KIND_REJECTED, REASON_QUEUE_FULL) => ChatBody::QueueFull {
            companion: companion().map_err(conflict)?,
            command: command().map_err(conflict)?,
        },
        (KIND_REJECTED, REASON_NOT_FOLLOWING) => ChatBody::NotFollowing {
            companion: companion().map_err(conflict)?,
            command: command().map_err(conflict)?,
        },
        (KIND_TASK_STARTED, REASON_NONE) => ChatBody::Task {
            companion: companion().map_err(conflict)?,
            command: command().map_err(conflict)?,
            state: TaskState::Started,
        },
        (KIND_TASK_PROGRESS, REASON_NONE) => ChatBody::Task {
            companion: companion().map_err(conflict)?,
            command: command().map_err(conflict)?,
            state: TaskState::Progress,
        },
        (KIND_TASK_COMPLETED, REASON_NONE) => ChatBody::Task {
            companion: companion().map_err(conflict)?,
            command: command().map_err(conflict)?,
            state: TaskState::Completed,
        },
        (KIND_TASK_TIMED_OUT, REASON_NONE) => ChatBody::Task {
            companion: companion().map_err(conflict)?,
            command: command().map_err(conflict)?,
            state: TaskState::TimedOut,
        },
        (KIND_TASK_STOPPED, REASON_NONE) => ChatBody::Task {
            companion: companion().map_err(conflict)?,
            command: command().map_err(conflict)?,
            state: TaskState::Stopped,
        },
        (KIND_TASK_FAILED, reason) => {
            let failure = match reason {
                16 => TaskFailure::PlannerUnavailable,
                17 => TaskFailure::InvalidPlan,
                18 => TaskFailure::PathUnreachable,
                19 => TaskFailure::WorldChanged,
                20 => TaskFailure::InventoryFull,
                other => {
                    return Err(classification_conflict(
                        case,
                        &format!("failure reason {other} passed classification"),
                    ));
                }
            };
            ChatBody::Task {
                companion: companion().map_err(conflict)?,
                command: command().map_err(conflict)?,
                state: TaskState::Failed(failure),
            }
        }
        (KIND_SPEECH, REASON_NONE) => ChatBody::Speech {
            companion: companion().map_err(conflict)?,
            text: SpeechText::try_from_canonical(raw.speech.clone()).map_err(conflict)?,
        },
        (kind, reason) => {
            return Err(classification_conflict(
                case,
                &format!("kind {kind} reason {reason} passed classification"),
            ));
        }
    })
}

fn construction_conflict(case: &FrozenCase, error: DomainError) -> DispatchError {
    classification_conflict(case, &format!("{error:?}"))
}

fn body_category(body: &ChatBody) -> &'static str {
    match body {
        ChatBody::Accepted { .. } => "accepted",
        ChatBody::InvalidFormat => "invalid-format",
        ChatBody::UnknownCompanion { .. } => "unknown-companion",
        ChatBody::QueueFull { .. } => "queue-full",
        ChatBody::NotFollowing { .. } => "not-following",
        ChatBody::Task { state, .. } => match state {
            TaskState::Started => "task-started",
            TaskState::Progress => "task-progress",
            TaskState::Completed => "task-completed",
            TaskState::TimedOut => "task-timed-out",
            TaskState::Stopped => "task-stopped",
            TaskState::Failed(failure) => match failure {
                TaskFailure::PlannerUnavailable => "task-failed-planner-unavailable",
                TaskFailure::InvalidPlan => "task-failed-invalid-plan",
                TaskFailure::PathUnreachable => "task-failed-path-unreachable",
                TaskFailure::WorldChanged => "task-failed-world-changed",
                TaskFailure::InventoryFull => "task-failed-inventory-full",
            },
        },
        ChatBody::Speech { .. } => "speech",
    }
}

fn execute_accepted(case: &FrozenCase, raw: &RawChat) -> Result<serde_json::Value, DispatchError> {
    let player_id = PlayerId::try_from_bytes(raw.player_id)
        .map_err(|error| construction_conflict(case, error))?;
    let player_name = DisplayName::try_from_canonical(raw.player_name.clone())
        .map_err(|error| construction_conflict(case, error))?;
    let body = construct_body(case, raw)?;
    let event = ChatEvent::try_new(ChatEventParts {
        event_id: raw.event_id,
        player_id,
        player_name,
        body,
    })
    .map_err(|error| construction_conflict(case, error))?;

    let mut fields = JsonMap::new();
    fields.insert("event_id".to_string(), normalize_u64(event.event_id()));
    fields.insert(
        "player_id".to_string(),
        normalize_uuid(event.player_id().bytes()),
    );
    fields.insert(
        "player_name".to_string(),
        Value::String(event.player_name().as_str().to_string()),
    );
    match event.body() {
        ChatBody::Accepted { companion, command }
        | ChatBody::QueueFull { companion, command }
        | ChatBody::NotFollowing { companion, command }
        | ChatBody::Task {
            companion, command, ..
        } => {
            fields.insert(
                "companion_id".to_string(),
                normalize_uuid(companion.id().bytes()),
            );
            fields.insert(
                "companion_name".to_string(),
                Value::String(companion.name().as_str().to_string()),
            );
            fields.insert(
                "command".to_string(),
                Value::String(command.as_str().to_string()),
            );
        }
        ChatBody::InvalidFormat => {}
        ChatBody::UnknownCompanion { name } => {
            fields.insert(
                "companion_name".to_string(),
                Value::String(name.as_str().to_string()),
            );
        }
        ChatBody::Speech { companion, text } => {
            fields.insert(
                "companion_id".to_string(),
                normalize_uuid(companion.id().bytes()),
            );
            fields.insert(
                "companion_name".to_string(),
                Value::String(companion.name().as_str().to_string()),
            );
            fields.insert(
                "speech".to_string(),
                Value::String(text.as_str().to_string()),
            );
        }
    }
    Ok(normalized_ok(body_category(event.body()), fields))
}

fn chat_error(
    case: &FrozenCase,
    raw: &RawChat,
    rejection: &Rejection,
) -> Result<serde_json::Value, DispatchError> {
    let mut fields = JsonMap::new();
    fields.insert(
        "event_id".to_string(),
        Value::String(raw.event_id_text.clone()),
    );
    fields.insert(
        "player_id".to_string(),
        Value::String(raw.player_id_text.clone()),
    );
    fields.insert(
        "companion_id".to_string(),
        Value::String(raw.companion_id_text.clone()),
    );
    fields.insert(
        "player_name".to_string(),
        Value::String(raw.player_name.clone()),
    );
    fields.insert(
        "companion_name".to_string(),
        Value::String(raw.companion_name.clone()),
    );
    fields.insert("kind".to_string(), Value::from(raw.kind));
    fields.insert("reason".to_string(), Value::from(raw.reason));
    fields.insert("command".to_string(), Value::String(raw.command.clone()));
    fields.insert("speech".to_string(), Value::String(raw.speech.clone()));
    normalized_error(case, rejection.category, rejection.rule, fields)
}

#[test]
fn event_chat_execute_44_cases() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    for case in &executed {
        assert_domain_normalized(case);
    }
}

const BOUNDARY_REJECTIONS: &[(&str, &str, &str)] = &[
    (
        "chat-event-id-zero",
        "invalid-identity",
        "chat_event.event_id",
    ),
    (
        "chat-player-id-zero",
        "invalid-identity",
        "chat_event.player_id",
    ),
    (
        "chat-player-name-untrimmed",
        "invalid-value",
        "chat_event.player_name",
    ),
    (
        "chat-accepted-reason-not-none",
        "invalid-value",
        "chat_event.reason",
    ),
    (
        "chat-accepted-zero-companion",
        "invalid-value",
        "chat_event.companion_id",
    ),
    (
        "chat-accepted-spaced-companion-name",
        "invalid-value",
        "chat_event.companion_name",
    ),
    (
        "chat-accepted-empty-command",
        "invalid-value",
        "chat_event.command",
    ),
    (
        "chat-accepted-speech-leak",
        "invalid-value",
        "chat_event.speech",
    ),
    (
        "chat-invalid-format-leaks-companion-id",
        "invalid-value",
        "chat_event.companion_id",
    ),
    (
        "chat-invalid-format-leaks-companion-name",
        "invalid-value",
        "chat_event.companion_name",
    ),
    (
        "chat-invalid-format-leaks-command",
        "invalid-value",
        "chat_event.command",
    ),
    (
        "chat-unknown-companion-invalid-name",
        "invalid-value",
        "chat_event.companion_name",
    ),
    (
        "chat-unknown-companion-leaks-id",
        "invalid-value",
        "chat_event.companion_id",
    ),
    (
        "chat-queue-full-missing-companion",
        "invalid-value",
        "chat_event.companion_id",
    ),
    (
        "chat-not-following-empty-command",
        "invalid-value",
        "chat_event.command",
    ),
    (
        "chat-rejected-reserved-reason-three",
        "invalid-enum",
        "chat_event.rejected.reason",
    ),
    (
        "chat-task-started-reason-not-none",
        "invalid-value",
        "chat_event.reason",
    ),
    (
        "chat-task-failed-reason-fifteen",
        "invalid-enum",
        "chat_event.task_failed.reason",
    ),
    (
        "chat-task-failed-reason-twenty-one",
        "invalid-enum",
        "chat_event.task_failed.reason",
    ),
    (
        "chat-task-event-speech-leak",
        "invalid-value",
        "chat_event.speech",
    ),
    (
        "chat-speech-has-command",
        "invalid-value",
        "chat_event.command",
    ),
    ("chat-speech-empty", "invalid-value", "chat_event.speech"),
    (
        "chat-speech-reason-not-none",
        "invalid-value",
        "chat_event.reason",
    ),
    ("chat-kind-unknown", "invalid-enum", "chat_event.kind"),
    (
        "chat-accepted-command-1025-bytes",
        "invalid-value",
        "chat_event.command",
    ),
    (
        "chat-speech-257-bytes",
        "invalid-value",
        "chat_event.speech",
    ),
];

#[test]
fn event_chat_pins_branches_and_boundaries() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    let by_label = |label: &str| {
        executed
            .iter()
            .find(|case| case.case.id == format!("domain.event/1/{label}"))
            .unwrap_or_else(|| panic!("missing case chat-{label}"))
    };

    let mut branches = std::collections::BTreeMap::new();
    for case in &executed {
        if case.actual["kind"] == "ok" {
            *branches
                .entry(case.actual["category"].as_str().unwrap().to_string())
                .or_insert(0) += 1;
        }
    }
    let mut expected_branches = std::collections::BTreeMap::new();
    for branch in [
        "accepted",
        "invalid-format",
        "unknown-companion",
        "queue-full",
        "not-following",
        "task-started",
        "task-progress",
        "task-completed",
        "task-timed-out",
        "task-stopped",
        "task-failed-planner-unavailable",
        "task-failed-invalid-plan",
        "task-failed-path-unreachable",
        "task-failed-world-changed",
        "task-failed-inventory-full",
        "speech",
    ] {
        expected_branches.insert(branch.to_string(), 1);
    }
    *expected_branches.get_mut("accepted").unwrap() = 2;
    *expected_branches.get_mut("speech").unwrap() = 2;
    assert_eq!(branches, expected_branches);

    let bound_command = by_label("chat-accepted-command-1024-bytes");
    assert_eq!(bound_command.actual["kind"], "ok");
    assert_eq!(
        bound_command.actual["fields"]["command"]
            .as_str()
            .unwrap()
            .len(),
        1024
    );
    let bound_speech = by_label("chat-speech-256-bytes");
    assert_eq!(bound_speech.actual["kind"], "ok");
    assert_eq!(
        bound_speech.actual["fields"]["speech"]
            .as_str()
            .unwrap()
            .len(),
        256
    );

    let mut rejected_labels = std::collections::BTreeSet::new();
    for case in &executed {
        if case.actual["kind"] == "error" {
            rejected_labels.insert(case.case.id.clone());
        }
    }
    assert_eq!(rejected_labels.len(), BOUNDARY_REJECTIONS.len());
    for (label, category, rule) in BOUNDARY_REJECTIONS {
        let rejected = by_label(label);
        assert_eq!(rejected.actual["kind"], "error", "{label}");
        assert_eq!(rejected.actual["category"], *category, "{label}");
        assert_eq!(rejected.actual["fields"]["rule"], *rule, "{label}");
        assert!(
            rejected_labels.contains(&format!("domain.event/1/{label}")),
            "{label} must be one of the executed rejections"
        );
    }

    assert_eq!(
        by_label("chat-rejected-reserved-reason-three").actual["fields"]["reason"],
        3
    );
    assert_eq!(
        by_label("chat-task-failed-reason-fifteen").actual["fields"]["reason"],
        15
    );
    assert_eq!(
        by_label("chat-task-failed-reason-twenty-one").actual["fields"]["reason"],
        21
    );

    let zero_companion = by_label("chat-accepted-zero-companion");
    assert_eq!(
        zero_companion.actual["fields"]["companion_id"],
        "00000000000000000000000000000000"
    );
    let invalid_format = by_label("chat-rejected-invalid-format");
    assert_eq!(invalid_format.actual["kind"], "ok");
    assert!(
        invalid_format.actual["fields"]
            .get("companion_id")
            .is_none()
    );
    assert!(
        invalid_format.actual["fields"]
            .get("companion_name")
            .is_none()
    );
    assert!(invalid_format.actual["fields"].get("command").is_none());
    let unknown = by_label("chat-rejected-unknown-companion");
    assert_eq!(unknown.actual["kind"], "ok");
    assert!(unknown.actual["fields"].get("companion_id").is_none());
    assert_eq!(unknown.actual["fields"]["companion_name"], "Buddy");

    assert_eq!(
        by_label("chat-accepted-speech-leak").actual["fields"]["rule"],
        "chat_event.speech"
    );
    assert_eq!(
        by_label("chat-speech-has-command").actual["fields"]["rule"],
        "chat_event.command"
    );

    let zero_id = by_label("chat-event-id-zero");
    assert_eq!(zero_id.actual["category"], "invalid-identity");
    assert_eq!(zero_id.actual["fields"]["event_id"], "0");

    assert_eq!(by_label("chat-kind-unknown").actual["fields"]["kind"], 10);
}

#[test]
fn event_chat_probes_unfrozen_enum_domains() {
    let seed = serde_json::json!({
        "consumer": "mornlea_domain",
        "rule": "chat",
        "event_id": "7",
        "player_id": "00112233445546778899aabbccddeeff",
        "companion_id": "2233445546674889aabbccddeeff00ff",
        "player_name": "Alice",
        "companion_name": "Buddy",
        "kind": 2,
        "reason": 0,
        "command": "gather stone",
        "speech": "",
    });
    let reason_zero = probe_case(
        "domain.event/1/probe-chat-rejected-reason-none",
        seed.clone(),
    );
    let outcome = execute(&reason_zero).expect("execute rejected-reason-none probe");
    assert_eq!(outcome["kind"], "error");
    assert_eq!(outcome["category"], "invalid-enum");
    assert_eq!(outcome["fields"]["rule"], "chat_event.rejected.reason");
    assert_eq!(outcome["fields"]["reason"], 0);

    let mut kind_high = seed.clone();
    kind_high["kind"] = serde_json::json!(255);
    let kind_high = probe_case("domain.event/1/probe-chat-kind-255", kind_high);
    let outcome = execute(&kind_high).expect("execute kind-255 probe");
    assert_eq!(outcome["kind"], "error");
    assert_eq!(outcome["category"], "invalid-enum");
    assert_eq!(outcome["fields"]["rule"], "chat_event.kind");
    assert_eq!(outcome["fields"]["kind"], 255);
}

#[test]
fn event_chat_rejects_malformed_nonzero_uuids() {
    let seed = serde_json::json!({
        "consumer": "mornlea_domain",
        "rule": "chat",
        "event_id": "7",
        "player_id": "00112233445546778899aabbccddeeff",
        "companion_id": "2233445546674889aabbccddeeff00ff",
        "player_name": "Alice",
        "companion_name": "Buddy",
        "kind": 1,
        "reason": 0,
        "command": "gather stone",
        "speech": "",
    });
    for (label, field, value, category, rule) in [
        (
            "player-version",
            "player_id",
            "00112233445556778899aabbccddeeff",
            "invalid-identity",
            "chat_event.player_id",
        ),
        (
            "player-variant",
            "player_id",
            "00112233445546770899aabbccddeeff",
            "invalid-identity",
            "chat_event.player_id",
        ),
        (
            "companion-version",
            "companion_id",
            "2233445546675889aabbccddeeff00ff",
            "invalid-value",
            "chat_event.companion_id",
        ),
        (
            "companion-variant",
            "companion_id",
            "22334455466748892abbccddeeff00ff",
            "invalid-value",
            "chat_event.companion_id",
        ),
    ] {
        let mut input = seed.clone();
        input[field] = serde_json::json!(value);
        let case = probe_case(&format!("domain.event/1/probe-chat-{label}"), input);
        let outcome = execute(&case).expect("execute malformed identity probe");
        assert_eq!(outcome["kind"], "error", "{label}");
        assert_eq!(outcome["category"], category, "{label}");
        assert_eq!(outcome["fields"]["rule"], rule, "{label}");
        assert_eq!(outcome["fields"][field], value, "{label}");
    }
}

fn probe_case(id: &str, input: serde_json::Value) -> FrozenCase {
    FrozenCase {
        id: id.to_string(),
        family: "domain.event".to_string(),
        version: "1".to_string(),
        consumer: CorpusConsumer::Domain,
        packet_key: None,
        operation: "admit".to_string(),
        arguments: serde_json::Value::Null,
        input_format: crate::runtime_corpus::InputFormat::Json,
        input: Vec::new(),
        input_json: Some(input),
        normalized: serde_json::Value::Null,
        encoded: None,
        category: String::new(),
    }
}
