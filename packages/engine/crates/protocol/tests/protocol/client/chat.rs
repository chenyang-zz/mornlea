use protocol::{
    CHAT_COMMAND_MAX_WIRE_BYTES, CHAT_COMMAND_TEXT_MAX_BYTES, ChatCommand, ProtocolError,
};

const SENTINEL: u8 = 0xa5;

const MIRA_WIRE: [u8; 13] = [
    0x0c, 0x40, 0x6d, 0x69, 0x72, 0x61, 0x20, 0x66, 0x6f, 0x6c, 0x6c, 0x6f, 0x77,
];

fn max_text_wire() -> Vec<u8> {
    let mut wire = vec![0x80, 0x08];
    wire.extend(std::iter::repeat_n(b'a', CHAT_COMMAND_TEXT_MAX_BYTES));
    wire
}

struct ClientChatVector {
    label: &'static str,
    text: String,
    payload: Vec<u8>,
}

fn client_chat_vectors() -> Vec<ClientChatVector> {
    vec![
        ClientChatVector {
            label: "@mira follow",
            text: "@mira follow".to_owned(),
            payload: MIRA_WIRE.to_vec(),
        },
        ClientChatVector {
            label: "1024 a bytes",
            text: "a".repeat(CHAT_COMMAND_TEXT_MAX_BYTES),
            payload: max_text_wire(),
        },
    ]
}

fn mutated(text: String) -> ChatCommand {
    ChatCommand { text }
}

#[test]
fn client_chat_records_round_trip_through_the_fallible_surface() {
    for vector in client_chat_vectors() {
        let record = ChatCommand::new(vector.text.clone()).unwrap_or_else(|err| {
            panic!(
                "{}: constructor refuses a valid text: {err:?}",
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
        if vector.label == "@mira follow" {
            assert_eq!(length, 13);
        } else {
            assert_eq!(length, CHAT_COMMAND_MAX_WIRE_BYTES);
        }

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

        let decoded = ChatCommand::decode(&vector.payload)
            .unwrap_or_else(|err| panic!("{}: decode fails: {err:?}", vector.label));
        assert_eq!(
            decoded, record,
            "{}: decoded record differs from the encoded one",
            vector.label
        );
        assert_eq!(
            decoded.text, vector.text,
            "{}: the decoded text is not carried verbatim",
            vector.label
        );
        let reencoded = decoded
            .encode()
            .unwrap_or_else(|err| panic!("{}: re-encode fails: {err:?}", vector.label));
        assert_eq!(
            reencoded, vector.payload,
            "{}: re-encoded payload differs from the reviewed bytes",
            vector.label
        );
    }
}

#[test]
fn client_chat_the_text_is_never_interpreted_on_the_wire() {
    let plain = ChatCommand::new("hello there".to_owned()).expect("plain text is wire-valid");
    let payload = plain.encode().expect("plain text encodes");
    assert_eq!(payload, {
        let mut expected = vec![11u8];
        expected.extend_from_slice(b"hello there");
        expected
    });
    assert_eq!(ChatCommand::decode(&payload), Ok(plain));

    let mention = ChatCommand::new("@mira follow".to_owned()).expect("mention text is wire-valid");
    assert_eq!(mention.text, "@mira follow");
    assert_eq!(mention.encode().expect("mention text encodes"), MIRA_WIRE);
}

#[test]
fn client_chat_text_boundaries_are_pinned() {
    let valid = ChatCommand::new("chop oak".to_owned()).expect("valid text");

    let rejects: Vec<(&str, String)> = vec![
        ("empty", String::new()),
        ("trailing space", "chop ".to_owned()),
        ("leading space", " chop".to_owned()),
        ("leading NBSP", "\u{00a0}abc".to_owned()),
        ("NUL", "a\u{0}b".to_owned()),
        ("U+007F control", "a\u{7f}b".to_owned()),
        ("1025 bytes", "a".repeat(CHAT_COMMAND_TEXT_MAX_BYTES + 1)),
    ];
    for (label, text) in rejects {
        assert!(
            ChatCommand::new(text.clone()).is_err(),
            "{label}: the constructor admits it"
        );
        assert_eq!(
            mutated(text).validate(),
            Err(ProtocolError::InvalidString),
            "{label}: the mutated field passes validation"
        );
    }

    let maximum = "a".repeat(CHAT_COMMAND_TEXT_MAX_BYTES);
    assert_eq!(
        ChatCommand::new(maximum.clone()).map(|record| record.text),
        Ok(maximum.clone())
    );
    assert_eq!(mutated(maximum).validate(), Ok(()));
    assert_eq!(valid.validate(), Ok(()));
}

struct ClientChatMutation {
    label: &'static str,
    text: String,
}

fn client_chat_mutations() -> Vec<ClientChatMutation> {
    vec![
        ClientChatMutation {
            label: "untrimmed text after construction",
            text: " x".to_owned(),
        },
        ClientChatMutation {
            label: "text above the byte bound after construction",
            text: "a".repeat(CHAT_COMMAND_TEXT_MAX_BYTES + 1),
        },
    ]
}

#[test]
fn client_chat_invalid_value_wins_over_short_capacity() {
    for mutation in client_chat_mutations() {
        let needed = ChatCommand::new("chop oak".to_owned())
            .expect("valid text")
            .encoded_len()
            .expect("the valid record sizes");
        let record = mutated(mutation.text);

        assert_eq!(
            record.validate(),
            Err(ProtocolError::InvalidString),
            "{}: validate disagrees with the mutation",
            mutation.label
        );
        assert_eq!(
            record.encoded_len(),
            Err(ProtocolError::InvalidString),
            "{}: encoded_len disagrees with the mutation",
            mutation.label
        );
        assert_eq!(
            record.encode(),
            Err(ProtocolError::InvalidString),
            "{}: encode disagrees with the mutation",
            mutation.label
        );

        let mut short = vec![SENTINEL; needed - 1];
        assert_eq!(
            record.encode_into(&mut short),
            Err(ProtocolError::InvalidString),
            "{}: a short destination masks the value error",
            mutation.label
        );
        assert!(
            short.iter().all(|byte| *byte == SENTINEL),
            "{}: a short destination was modified on a value refusal",
            mutation.label
        );

        let mut exact = vec![SENTINEL; needed];
        assert_eq!(
            record.encode_into(&mut exact),
            Err(ProtocolError::InvalidString),
            "{}: an exact destination masks the value error",
            mutation.label
        );
        assert!(
            exact.iter().all(|byte| *byte == SENTINEL),
            "{}: an exact destination was modified on a value refusal",
            mutation.label
        );
    }
}

#[test]
fn client_chat_encode_into_leaves_a_short_destination_unchanged() {
    let record = ChatCommand::new("chop oak".to_owned()).expect("valid text");
    let needed = record.encoded_len().expect("the valid record sizes");
    for available in [0usize, needed - 1, needed - 3] {
        let mut dst = vec![SENTINEL; available];
        let error = record
            .encode_into(&mut dst)
            .expect_err("a short destination must be refused");
        assert_eq!(
            error,
            ProtocolError::OutputTooSmall { needed, available },
            "short destination of {available} bytes reports the wrong error"
        );
        assert!(
            dst.iter().all(|byte| *byte == SENTINEL),
            "short destination of {available} bytes was modified"
        );
    }
}

#[test]
fn client_chat_decode_rejects_every_proper_truncation() {
    for cut in 0..MIRA_WIRE.len() {
        let truncated = &MIRA_WIRE[..cut];
        let error =
            ChatCommand::decode(truncated).expect_err("a proper truncation must never decode");
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "truncation at {cut} bytes reports {error:?}"
        );
    }
}

#[test]
fn client_chat_decode_rejects_one_trailing_byte() {
    let mut trailing = MIRA_WIRE.to_vec();
    trailing.push(0x00);
    let error = ChatCommand::decode(&trailing).expect_err("one trailing byte must never decode");
    assert_eq!(
        error,
        ProtocolError::TrailingBytes,
        "one trailing byte reports {error:?}"
    );
    let mut maximum_plus_one = max_text_wire();
    maximum_plus_one.push(0x00);
    assert_eq!(
        ChatCommand::decode(&maximum_plus_one),
        Err(ProtocolError::FrameTooLarge)
    );
}

#[test]
fn client_chat_decode_refuses_the_wire_ceiling_before_any_parse() {
    let mut above = vec![0x81, 0x08];
    above.extend(std::iter::repeat_n(b'a', CHAT_COMMAND_TEXT_MAX_BYTES + 1));
    assert_eq!(above.len(), CHAT_COMMAND_MAX_WIRE_BYTES + 1);
    assert_eq!(
        ChatCommand::decode(&above),
        Err(ProtocolError::FrameTooLarge)
    );
    assert_eq!(max_text_wire().len(), CHAT_COMMAND_MAX_WIRE_BYTES);
    assert!(ChatCommand::decode(&max_text_wire()).is_ok());
}

#[test]
fn client_chat_decode_refuses_the_pinned_invalid_values() {
    let cases: Vec<(&str, Vec<u8>, ProtocolError)> = vec![
        ("empty text", vec![0x00], ProtocolError::InvalidString),
        (
            "leading NBSP",
            vec![0x05, 0xc2, 0xa0, 0x61, 0x62, 0x63],
            ProtocolError::InvalidString,
        ),
        (
            "control character",
            vec![0x03, 0x61, 0x01, 0x62],
            ProtocolError::InvalidString,
        ),
        (
            "invalid UTF-8",
            vec![0x02, 0xc3, 0x28],
            ProtocolError::InvalidString,
        ),
        (
            "noncanonical length prefix",
            vec![0x80, 0x00, 0x61],
            ProtocolError::NonCanonicalUvarint,
        ),
        (
            "declared length the payload cannot complete",
            vec![0x0c, 0x40, 0x6d, 0x69, 0x72, 0x61],
            ProtocolError::Truncated,
        ),
    ];
    for (label, payload, error) in cases {
        assert_eq!(
            ChatCommand::decode(&payload),
            Err(error),
            "{label}: the decoder reports a different boundary"
        );
    }
}

#[test]
fn client_chat_packet_id_is_pinned() {
    assert_eq!(ChatCommand::PACKET_ID, 12);
}

#[test]
fn client_chat_the_text_bound_matches_the_planner_instruction_limit() {
    assert_eq!(CHAT_COMMAND_TEXT_MAX_BYTES, 1024);
    assert_eq!(
        CHAT_COMMAND_MAX_WIRE_BYTES,
        CHAT_COMMAND_TEXT_MAX_BYTES + 2,
        "the wire ceiling is the two-byte maximum prefix plus the text"
    );
}
