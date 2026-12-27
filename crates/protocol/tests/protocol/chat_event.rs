use domain::{ChatBody, CompanionSpeaker, TaskFailure, TaskState};
use protocol::{
    CHAT_EVENT_ACCEPTED, CHAT_EVENT_COMPANION_SPEECH, CHAT_EVENT_MAX_WIRE_BYTES,
    CHAT_EVENT_REJECTED, CHAT_EVENT_TASK_COMPLETED, CHAT_EVENT_TASK_FAILED,
    CHAT_EVENT_TASK_PROGRESS, CHAT_EVENT_TASK_STARTED, CHAT_EVENT_TASK_STOPPED,
    CHAT_EVENT_TASK_TIMED_OUT, CHAT_REJECT_INVALID_FORMAT, CHAT_REJECT_NONE,
    CHAT_REJECT_NOT_FOLLOWING, CHAT_REJECT_QUEUE_FULL, CHAT_REJECT_UNKNOWN_COMPANION,
    CHAT_SPEECH_TEXT_MAX_BYTES, ChatEvent, ProtocolError, TASK_FAIL_INVALID_PLAN,
    TASK_FAIL_INVENTORY_FULL, TASK_FAIL_PATH_UNREACHABLE, TASK_FAIL_PLANNER_UNAVAILABLE,
    TASK_FAIL_WORLD_CHANGED,
};

const SENTINEL: u8 = 0xa5;

const EVENT_ID: u64 = 0x0102_0304_0506_0708;

const PLAYER_ID: [u8; 16] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
];

const COMPANION_ID: [u8; 16] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x10,
];

const PLAYER_NAME: &str = "Alice";

const COMPANION_NAME: &str = "Mira";

const COMMAND: &str = "@mira follow";

const SPEECH: &str = "On it.";

struct ChatEventVector {
    label: &'static str,
    event: ChatEvent,
    payload: Vec<u8>,
    body: ChatBody,
}

struct RecordSpec<'a> {
    event_id: u64,
    player_id: [u8; 16],
    player_name: &'a str,
    companion_id: [u8; 16],
    companion_name: &'a str,
    kind: u8,
    reject_reason: u8,
    command: &'a str,
    speech: &'a str,
}

impl<'a> RecordSpec<'a> {
    fn new(
        companion_id: [u8; 16],
        companion_name: &'a str,
        kind: u8,
        reject_reason: u8,
        command: &'a str,
        speech: &'a str,
    ) -> Self {
        Self {
            event_id: EVENT_ID,
            player_id: PLAYER_ID,
            player_name: PLAYER_NAME,
            companion_id,
            companion_name,
            kind,
            reject_reason,
            command,
            speech,
        }
    }

    fn with_event_id(mut self, event_id: u64) -> Self {
        self.event_id = event_id;
        self
    }

    fn with_player_name(mut self, player_name: &'a str) -> Self {
        self.player_name = player_name;
        self
    }
}

fn record(spec: RecordSpec<'_>) -> ChatEvent {
    let RecordSpec {
        event_id,
        player_id,
        player_name,
        companion_id,
        companion_name,
        kind,
        reject_reason,
        command,
        speech,
    } = spec;
    ChatEvent {
        event_id,
        player_id: protocol::PlayerId::try_from_bytes(player_id).expect("player identity"),
        player_name: player_name.to_owned(),
        companion_id,
        companion_name: companion_name.to_owned(),
        kind,
        reject_reason,
        command: command.to_owned(),
        speech: speech.to_owned(),
    }
}

fn speaker() -> CompanionSpeaker {
    CompanionSpeaker::new(
        domain::CompanionId::try_from_bytes(COMPANION_ID).expect("companion identity"),
        domain::CompanionName::try_from_canonical(COMPANION_NAME.to_owned())
            .expect("companion name"),
    )
}

fn command_text() -> domain::CommandText {
    domain::CommandText::try_from_canonical(COMMAND.to_owned()).expect("command text")
}

fn speech_text() -> domain::SpeechText {
    domain::SpeechText::try_from_canonical(SPEECH.to_owned()).expect("speech text")
}

fn branch_payload(
    event_id: u64,
    player_id: [u8; 16],
    companion_id: [u8; 16],
    companion_name: &str,
    kind: u8,
    reject_reason: u8,
    text: &str,
) -> Vec<u8> {
    let mut wire = Vec::new();
    wire.extend_from_slice(&event_id.to_le_bytes());
    wire.extend_from_slice(&player_id);
    wire.push(PLAYER_NAME.len() as u8);
    wire.extend_from_slice(PLAYER_NAME.as_bytes());
    wire.extend_from_slice(&companion_id);
    wire.push(companion_name.len() as u8);
    wire.extend_from_slice(companion_name.as_bytes());
    wire.push(kind);
    wire.push(reject_reason);
    wire.push(text.len() as u8);
    wire.extend_from_slice(text.as_bytes());
    wire
}

fn chat_event_vectors() -> Vec<ChatEventVector> {
    let mut vectors = Vec::new();
    let mut push = |label: &'static str,
                    kind: u8,
                    reject_reason: u8,
                    companion_id: [u8; 16],
                    companion_name: &str,
                    command: &str,
                    speech: &str,
                    body: ChatBody| {
        let payload = branch_payload(
            EVENT_ID,
            PLAYER_ID,
            companion_id,
            companion_name,
            kind,
            reject_reason,
            if kind == CHAT_EVENT_COMPANION_SPEECH {
                speech
            } else {
                command
            },
        );
        vectors.push(ChatEventVector {
            label,
            event: record(RecordSpec::new(
                companion_id,
                companion_name,
                kind,
                reject_reason,
                command,
                speech,
            )),
            payload,
            body,
        });
    };

    push(
        "accepted",
        CHAT_EVENT_ACCEPTED,
        CHAT_REJECT_NONE,
        COMPANION_ID,
        COMPANION_NAME,
        COMMAND,
        "",
        ChatBody::Accepted {
            companion: speaker(),
            command: command_text(),
        },
    );
    push(
        "invalid format",
        CHAT_EVENT_REJECTED,
        CHAT_REJECT_INVALID_FORMAT,
        [0u8; 16],
        "",
        "",
        "",
        ChatBody::InvalidFormat,
    );
    push(
        "unknown companion",
        CHAT_EVENT_REJECTED,
        CHAT_REJECT_UNKNOWN_COMPANION,
        [0u8; 16],
        COMPANION_NAME,
        "",
        "",
        ChatBody::UnknownCompanion {
            name: domain::CompanionName::try_from_canonical(COMPANION_NAME.to_owned())
                .expect("companion name"),
        },
    );
    push(
        "queue full",
        CHAT_EVENT_REJECTED,
        CHAT_REJECT_QUEUE_FULL,
        COMPANION_ID,
        COMPANION_NAME,
        COMMAND,
        "",
        ChatBody::QueueFull {
            companion: speaker(),
            command: command_text(),
        },
    );
    push(
        "not following",
        CHAT_EVENT_REJECTED,
        CHAT_REJECT_NOT_FOLLOWING,
        COMPANION_ID,
        COMPANION_NAME,
        COMMAND,
        "",
        ChatBody::NotFollowing {
            companion: speaker(),
            command: command_text(),
        },
    );
    for (label, kind, state) in [
        ("task started", CHAT_EVENT_TASK_STARTED, TaskState::Started),
        (
            "task progress",
            CHAT_EVENT_TASK_PROGRESS,
            TaskState::Progress,
        ),
        (
            "task completed",
            CHAT_EVENT_TASK_COMPLETED,
            TaskState::Completed,
        ),
        (
            "task timed out",
            CHAT_EVENT_TASK_TIMED_OUT,
            TaskState::TimedOut,
        ),
        ("task stopped", CHAT_EVENT_TASK_STOPPED, TaskState::Stopped),
    ] {
        push(
            label,
            kind,
            CHAT_REJECT_NONE,
            COMPANION_ID,
            COMPANION_NAME,
            COMMAND,
            "",
            ChatBody::Task {
                companion: speaker(),
                command: command_text(),
                state,
            },
        );
    }
    for (label, reason, failure) in [
        (
            "task failed planner unavailable",
            TASK_FAIL_PLANNER_UNAVAILABLE,
            TaskFailure::PlannerUnavailable,
        ),
        (
            "task failed invalid plan",
            TASK_FAIL_INVALID_PLAN,
            TaskFailure::InvalidPlan,
        ),
        (
            "task failed path unreachable",
            TASK_FAIL_PATH_UNREACHABLE,
            TaskFailure::PathUnreachable,
        ),
        (
            "task failed world changed",
            TASK_FAIL_WORLD_CHANGED,
            TaskFailure::WorldChanged,
        ),
        (
            "task failed inventory full",
            TASK_FAIL_INVENTORY_FULL,
            TaskFailure::InventoryFull,
        ),
    ] {
        push(
            label,
            CHAT_EVENT_TASK_FAILED,
            reason,
            COMPANION_ID,
            COMPANION_NAME,
            COMMAND,
            "",
            ChatBody::Task {
                companion: speaker(),
                command: command_text(),
                state: TaskState::Failed(failure),
            },
        );
    }
    push(
        "companion speech",
        CHAT_EVENT_COMPANION_SPEECH,
        CHAT_REJECT_NONE,
        COMPANION_ID,
        COMPANION_NAME,
        "",
        SPEECH,
        ChatBody::Speech {
            companion: speaker(),
            text: speech_text(),
        },
    );
    vectors
}

#[test]
fn chat_event_records_round_trip_through_the_fallible_surface() {
    for vector in chat_event_vectors() {
        let record = ChatEvent::new(vector.event.clone()).unwrap_or_else(|err| {
            panic!(
                "{}: constructor refuses a valid record: {err:?}",
                vector.label
            )
        });
        record.validate().unwrap_or_else(|err| {
            panic!("{}: valid record fails validation: {err:?}", vector.label)
        });
        let length = record
            .encoded_len()
            .unwrap_or_else(|err| panic!("{}: encoded_len fails: {err:?}", vector.label));
        assert_eq!(
            length,
            vector.payload.len(),
            "{}: encoded_len disagrees with the reviewed payload",
            vector.label
        );
        let text = if vector.event.kind == CHAT_EVENT_COMPANION_SPEECH {
            &vector.event.speech
        } else {
            &vector.event.command
        };
        let expected = 8
            + 16
            + 1
            + PLAYER_NAME.len()
            + 16
            + 1
            + vector.event.companion_name.len()
            + 1
            + 1
            + 1
            + text.len();
        assert_eq!(
            length, expected,
            "{}: the stride decomposition disagrees",
            vector.label
        );

        let mut exact = vec![0u8; length];
        let written = record
            .encode_into(&mut exact)
            .unwrap_or_else(|err| panic!("{}: encode_into fails: {err:?}", vector.label));
        assert_eq!(
            written, length,
            "{}: encode_into reports a short write",
            vector.label
        );
        assert_eq!(
            exact, vector.payload,
            "{}: encode_into published unexpected bytes",
            vector.label
        );
        let allocated = record
            .encode()
            .unwrap_or_else(|err| panic!("{}: encode fails: {err:?}", vector.label));
        assert_eq!(
            allocated, vector.payload,
            "{}: encode disagrees with encode_into",
            vector.label
        );

        let mut padded = vec![SENTINEL; length + 3];
        let written = record
            .encode_into(&mut padded)
            .unwrap_or_else(|err| panic!("{}: padded encode_into fails: {err:?}", vector.label));
        assert_eq!(
            written, length,
            "{}: padded write reports a short length",
            vector.label
        );
        assert_eq!(
            &padded[..length],
            vector.payload.as_slice(),
            "{}: padded prefix differs from the reviewed payload",
            vector.label
        );
        assert!(
            padded[length..].iter().all(|byte| *byte == SENTINEL),
            "{}: padded write touched bytes beyond the record",
            vector.label
        );

        let decoded = ChatEvent::decode(&vector.payload)
            .unwrap_or_else(|err| panic!("{}: decode fails: {err:?}", vector.label));
        assert_eq!(
            decoded, record,
            "{}: decoded record differs from the encoded one",
            vector.label
        );
        assert_eq!(
            decoded
                .encode()
                .unwrap_or_else(|err| panic!("{}: re-encode fails: {err:?}", vector.label)),
            vector.payload,
            "{}: re-encoded payload differs from the reviewed bytes",
            vector.label
        );
    }
}

#[test]
fn chat_event_every_branch_shape_maps_to_the_closed_domain_union() {
    for vector in chat_event_vectors() {
        let record = ChatEvent::new(vector.event.clone()).unwrap_or_else(|err| {
            panic!(
                "{}: constructor refuses a valid record: {err:?}",
                vector.label
            )
        });
        let domain = protocol::DomainChatEvent::try_from(record).unwrap_or_else(|err| {
            panic!(
                "{}: the domain conversion refuses it: {err:?}",
                vector.label
            )
        });
        assert_eq!(
            domain.body(),
            &vector.body,
            "{}: the domain body is not the reviewed union member",
            vector.label
        );
        assert_eq!(domain.event_id(), EVENT_ID);
        let back = ChatEvent::try_from(domain).unwrap_or_else(|err| {
            panic!(
                "{}: the reverse conversion refuses it: {err:?}",
                vector.label
            )
        });
        assert_eq!(
            back, vector.event,
            "{}: the reverse conversion rewrote the wire record",
            vector.label
        );
        assert_eq!(
            back.encode()
                .unwrap_or_else(|err| panic!("{}: re-encode fails: {err:?}", vector.label)),
            vector.payload,
            "{}: the reverse conversion does not re-encode to the reviewed bytes",
            vector.label
        );
    }
}

#[test]
fn chat_event_the_absent_companion_identity_is_wire_only_in_two_branches() {
    let zero = [0u8; 16];
    let malformed = chat_event_vectors()
        .into_iter()
        .find(|vector| vector.label == "invalid format")
        .expect("the invalid-format vector");
    assert_eq!(malformed.event.companion_id, zero);
    assert!(malformed.event.companion_name.is_empty());
    assert!(malformed.event.command.is_empty());
    let unknown = chat_event_vectors()
        .into_iter()
        .find(|vector| vector.label == "unknown companion")
        .expect("the unknown-companion vector");
    assert_eq!(unknown.event.companion_id, zero);
    assert_eq!(unknown.event.companion_name, COMPANION_NAME);

    for vector in chat_event_vectors() {
        if vector.label == "invalid format" || vector.label == "unknown companion" {
            continue;
        }
        let mut anonymous = vector.event.clone();
        anonymous.companion_id = zero;
        assert_eq!(
            anonymous.validate(),
            Err(ProtocolError::InvalidString),
            "{}: an absent companion identity is admitted",
            vector.label
        );
        assert!(
            protocol::DomainChatEvent::try_from(anonymous).is_err(),
            "{}: an absent companion identity became a domain identity",
            vector.label
        );
    }
    for label in ["invalid format", "unknown companion"] {
        let mut named = chat_event_vectors()
            .into_iter()
            .find(|vector| vector.label == label)
            .expect("the absent branch vector");
        named.event.companion_id = COMPANION_ID;
        assert_eq!(
            named.event.validate(),
            Err(ProtocolError::InvalidString),
            "{label}: a named companion identity leaks into the absent branch"
        );
    }
}

#[test]
fn chat_event_the_text_slot_is_reused_by_kind_alone() {
    let accepted = chat_event_vectors()
        .into_iter()
        .find(|vector| vector.label == "accepted")
        .expect("the accepted vector");
    let speech = chat_event_vectors()
        .into_iter()
        .find(|vector| vector.label == "companion speech")
        .expect("the speech vector");
    let text_offset = accepted.payload.len() - COMMAND.len() - 1;
    assert_eq!(accepted.payload[text_offset], COMMAND.len() as u8);
    assert_eq!(&accepted.payload[text_offset + 1..], COMMAND.as_bytes());
    let text_offset = speech.payload.len() - SPEECH.len() - 1;
    assert_eq!(speech.payload[text_offset], SPEECH.len() as u8);
    assert_eq!(&speech.payload[text_offset + 1..], SPEECH.as_bytes());

    let mut non_speech_with_line = accepted.event.clone();
    non_speech_with_line.speech = SPEECH.to_owned();
    assert_eq!(
        non_speech_with_line.validate(),
        Err(ProtocolError::InvalidString),
        "a non-speech branch carries a model-generated line"
    );
    let mut speech_with_command = speech.event.clone();
    speech_with_command.command = COMMAND.to_owned();
    assert_eq!(
        speech_with_command.validate(),
        Err(ProtocolError::InvalidString),
        "the speech branch restates the player command"
    );
}

#[test]
fn chat_event_decode_cuts_inside_the_name_and_text_regions_are_truncated() {
    let accepted = chat_event_vectors()
        .into_iter()
        .find(|vector| vector.label == "accepted")
        .expect("the accepted vector");
    for cut in 0..accepted.payload.len() {
        let error = ChatEvent::decode(&accepted.payload[..cut])
            .expect_err("a proper truncation must never decode");
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "truncation at {cut} bytes reports {error:?}"
        );
    }
    let speech = chat_event_vectors()
        .into_iter()
        .find(|vector| vector.label == "companion speech")
        .expect("the speech vector");
    for cut in 0..speech.payload.len() {
        let error = ChatEvent::decode(&speech.payload[..cut])
            .expect_err("a proper truncation must never decode");
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "speech truncation at {cut} bytes reports {error:?}"
        );
    }
}

#[test]
fn chat_event_decode_rejects_one_trailing_byte() {
    let accepted = chat_event_vectors()
        .into_iter()
        .find(|vector| vector.label == "accepted")
        .expect("the accepted vector");
    let mut trailing = accepted.payload.clone();
    trailing.push(0x00);
    assert_eq!(
        ChatEvent::decode(&trailing),
        Err(ProtocolError::TrailingBytes)
    );
}

#[test]
fn chat_event_decode_refuses_the_wire_ceiling_before_any_parse() {
    let mut above = vec![0u8; CHAT_EVENT_MAX_WIRE_BYTES + 1];
    above[0] = EVENT_ID as u8;
    assert_eq!(
        ChatEvent::decode(&above),
        Err(ProtocolError::FrameTooLarge),
        "a payload above the ceiling is parsed instead of refused"
    );
    assert_ne!(
        ChatEvent::decode(&vec![0u8; CHAT_EVENT_MAX_WIRE_BYTES]),
        Err(ProtocolError::FrameTooLarge),
        "a payload of exactly the ceiling length is refused by the ceiling"
    );
    assert_eq!(CHAT_EVENT_MAX_WIRE_BYTES, 1328);
}

#[test]
fn chat_event_decode_admits_a_maximum_record_at_the_ceiling() {
    let name = "\u{1f600}".repeat(32);
    assert_eq!(name.len(), 128);
    let event = record(
        RecordSpec::new(
            COMPANION_ID,
            &name,
            CHAT_EVENT_ACCEPTED,
            CHAT_REJECT_NONE,
            &"a".repeat(1024),
            "",
        )
        .with_player_name(&name),
    );
    let payload = event.encode().expect("the widest record encodes");
    assert_eq!(payload.len(), CHAT_EVENT_MAX_WIRE_BYTES);
    assert_eq!(ChatEvent::decode(&payload), Ok(event));
}

#[test]
fn chat_event_invalid_value_wins_over_short_capacity() {
    let needed = ChatEvent::new(
        chat_event_vectors()
            .into_iter()
            .find(|vector| vector.label == "accepted")
            .expect("the accepted vector")
            .event,
    )
    .expect("the valid record")
    .encoded_len()
    .expect("the valid record sizes");

    let cases: Vec<(&str, ChatEvent, ProtocolError)> = vec![
        (
            "unknown kind after construction",
            record(RecordSpec::new(
                COMPANION_ID,
                COMPANION_NAME,
                200,
                CHAT_REJECT_NONE,
                COMMAND,
                "",
            )),
            ProtocolError::InvalidEnum,
        ),
        (
            "reserved reject reason three",
            record(RecordSpec::new(
                COMPANION_ID,
                COMPANION_NAME,
                CHAT_EVENT_REJECTED,
                3,
                "",
                "",
            )),
            ProtocolError::InvalidEnum,
        ),
        (
            "task failed reason zero",
            record(RecordSpec::new(
                COMPANION_ID,
                COMPANION_NAME,
                CHAT_EVENT_TASK_FAILED,
                0,
                COMMAND,
                "",
            )),
            ProtocolError::InvalidEnum,
        ),
        (
            "task failed reason twenty-one",
            record(RecordSpec::new(
                COMPANION_ID,
                COMPANION_NAME,
                CHAT_EVENT_TASK_FAILED,
                21,
                COMMAND,
                "",
            )),
            ProtocolError::InvalidEnum,
        ),
        (
            "zero event id",
            record(
                RecordSpec::new(
                    COMPANION_ID,
                    COMPANION_NAME,
                    CHAT_EVENT_ACCEPTED,
                    CHAT_REJECT_NONE,
                    COMMAND,
                    "",
                )
                .with_event_id(0),
            ),
            ProtocolError::InvalidIdentity,
        ),
        (
            "noncanonical player name",
            record(
                RecordSpec::new(
                    COMPANION_ID,
                    COMPANION_NAME,
                    CHAT_EVENT_ACCEPTED,
                    CHAT_REJECT_NONE,
                    COMMAND,
                    "",
                )
                .with_player_name(" Alice"),
            ),
            ProtocolError::InvalidString,
        ),
        (
            "command above the byte bound",
            record(RecordSpec::new(
                COMPANION_ID,
                COMPANION_NAME,
                CHAT_EVENT_ACCEPTED,
                CHAT_REJECT_NONE,
                &"a".repeat(1025),
                "",
            )),
            ProtocolError::InvalidString,
        ),
        (
            "speech above the byte bound",
            record(RecordSpec::new(
                COMPANION_ID,
                COMPANION_NAME,
                CHAT_EVENT_COMPANION_SPEECH,
                CHAT_REJECT_NONE,
                "",
                &"a".repeat(CHAT_SPEECH_TEXT_MAX_BYTES + 1),
            )),
            ProtocolError::InvalidString,
        ),
        (
            "non-speech branch carries a line",
            record(RecordSpec::new(
                COMPANION_ID,
                COMPANION_NAME,
                CHAT_EVENT_TASK_STARTED,
                CHAT_REJECT_NONE,
                COMMAND,
                SPEECH,
            )),
            ProtocolError::InvalidString,
        ),
        (
            "speech branch restates the command",
            record(RecordSpec::new(
                COMPANION_ID,
                COMPANION_NAME,
                CHAT_EVENT_COMPANION_SPEECH,
                CHAT_REJECT_NONE,
                COMMAND,
                SPEECH,
            )),
            ProtocolError::InvalidString,
        ),
    ];

    for (label, mutation, error) in cases {
        assert_eq!(
            mutation.validate(),
            Err(error),
            "{label}: validate disagrees with the mutation"
        );
        assert_eq!(
            mutation.encoded_len(),
            Err(error),
            "{label}: encoded_len disagrees with the mutation"
        );
        assert_eq!(
            mutation.encode(),
            Err(error),
            "{label}: encode disagrees with the mutation"
        );

        let mut short = vec![SENTINEL; needed - 1];
        assert_eq!(
            mutation.encode_into(&mut short),
            Err(error),
            "{label}: a short destination masks the value error"
        );
        assert!(
            short.iter().all(|byte| *byte == SENTINEL),
            "{label}: a short destination was modified on a value refusal"
        );

        let mut exact = vec![SENTINEL; needed];
        assert_eq!(
            mutation.encode_into(&mut exact),
            Err(error),
            "{label}: an exact destination masks the value error"
        );
        assert!(
            exact.iter().all(|byte| *byte == SENTINEL),
            "{label}: an exact destination was modified on a value refusal"
        );
    }
}

#[test]
fn chat_event_encode_into_leaves_a_short_destination_unchanged() {
    let event = chat_event_vectors()
        .into_iter()
        .find(|vector| vector.label == "accepted")
        .expect("the accepted vector")
        .event;
    let needed = event.encoded_len().expect("the valid record sizes");
    for available in [0usize, needed - 1, needed - 3] {
        let mut dst = vec![SENTINEL; available];
        assert_eq!(
            event.encode_into(&mut dst),
            Err(ProtocolError::OutputTooSmall { needed, available }),
            "short destination of {available} bytes reports the wrong error"
        );
        assert!(
            dst.iter().all(|byte| *byte == SENTINEL),
            "short destination of {available} bytes was modified"
        );
    }
}

#[test]
fn chat_event_decode_rejects_the_pinned_invalid_values() {
    let mut vectors = chat_event_vectors().into_iter();
    let accepted = vectors.next().expect("the accepted vector").payload.clone();
    let mut cases: Vec<(&str, Vec<u8>, ProtocolError)> = vec![
        (
            "one trailing byte",
            {
                let mut trailing = accepted.clone();
                trailing.push(0x00);
                trailing
            },
            ProtocolError::TrailingBytes,
        ),
        (
            "declared player name length the payload cannot complete",
            { accepted[..24].to_vec() },
            ProtocolError::Truncated,
        ),
    ];
    let mut unknown_kind = accepted.clone();
    let kind_offset = 8 + 16 + 1 + PLAYER_NAME.len() + 16 + 1 + COMPANION_NAME.len();
    unknown_kind[kind_offset] = 10;
    cases.push(("unknown kind", unknown_kind, ProtocolError::InvalidEnum));

    for (label, payload, error) in cases {
        assert_eq!(
            ChatEvent::decode(&payload),
            Err(error),
            "{label}: the decoder reports a different boundary"
        );
    }
}

#[test]
fn chat_event_packet_id_is_pinned() {
    assert_eq!(ChatEvent::PACKET_ID, 16);
}

#[test]
fn chat_event_the_two_text_bounds_are_distinct() {
    assert_eq!(CHAT_SPEECH_TEXT_MAX_BYTES, 256);
    assert_eq!(
        CHAT_EVENT_MAX_WIRE_BYTES,
        8 + 16 + 130 + 16 + 130 + 1 + 1 + 1024 + 2
    );
}
