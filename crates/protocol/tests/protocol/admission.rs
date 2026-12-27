use protocol::{
    AdmittedLogin, InboundLoginStart, LoginAdmissionError, LoginStart, MAX_SMALL_PAYLOAD_BYTES,
    ProtocolError, admit_login,
};

const CASE_LOGIN_ZERO_ID_DISTANCE_ONE: &str = "login-zero-id-distance-one";
const CASE_LOGIN_DISTANCE_ONE: &str = "login-distance-one";
const CASE_LOGIN_DISTANCE_65: &str = "login-distance-65";
const CASE_LOGIN_NAME_TRIMMED: &str = "login-name-trimmed";
const CASE_LOGIN_LONG_RAW_NAME: &str = "login-long-raw-name";
const CASE_LOGIN_33_SCALARS: &str = "login-33-scalars";
const CASE_LOGIN_CONTROL_CHARACTER: &str = "login-control-character";
const CASE_LOGIN_MISSING_DISTANCE: &str = "login-missing-distance";
const CASE_LOGIN_TRAILING_BYTE: &str = "login-trailing-byte";
const CASE_LOGIN_INVALID_UTF8_NAME: &str = "login-invalid-utf8-name";

fn valid_uuidv4() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    for (index, slot) in bytes.iter_mut().enumerate() {
        *slot = index as u8;
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn login_payload(player_id: [u8; 16], name: &[u8], view_distance: u8) -> Vec<u8> {
    let mut payload = player_id.to_vec();
    payload.extend(protocol::encode_uvarint(
        u32::try_from(name.len()).expect("name length fits u32"),
    ));
    payload.extend_from_slice(name);
    payload.push(view_distance);
    payload
}

fn admit(payload: &[u8]) -> Result<AdmittedLogin, LoginAdmissionError> {
    let inbound = LoginStart::decode_inbound(payload).expect("structurally valid login start");
    admit_login(inbound)
}

#[test]
fn login_identity_is_decided_before_view_distance() {
    let payload = login_payload([0u8; 16], b"Alice", 1);
    assert_eq!(
        admit(&payload),
        Err(LoginAdmissionError::InvalidIdentity),
        "{CASE_LOGIN_ZERO_ID_DISTANCE_ONE} must report the identity rule"
    );
}

#[test]
fn login_view_distance_boundaries_are_protocol_violations() {
    for (case, distance) in [(CASE_LOGIN_DISTANCE_ONE, 1u8), (CASE_LOGIN_DISTANCE_65, 65)] {
        let payload = login_payload(valid_uuidv4(), b"Alice", distance);
        assert_eq!(
            admit(&payload),
            Err(LoginAdmissionError::ProtocolViolation),
            "{case} must report the distance rule"
        );
    }
}

#[test]
fn login_view_distance_interval_endpoints_are_admitted_unchanged() {
    for distance in [2u8, 64] {
        let payload = login_payload(valid_uuidv4(), b"Alice", distance);
        let admitted = admit(&payload).expect("a distance inside the interval is admitted");
        assert_eq!(
            admitted.view_distance(),
            distance,
            "admission must not clamp or rewrite the declared distance"
        );
    }
}

#[test]
fn login_name_is_trimmed_by_the_pinned_set_and_keeps_the_distance() {
    let payload = login_payload(valid_uuidv4(), b"  Alice  ", 2);
    let admitted = admit(&payload).expect("surrounding whitespace trims away");
    assert_eq!(
        admitted.display_name().as_str(),
        "Alice",
        "{CASE_LOGIN_NAME_TRIMMED} must admit the canonical trimmed name"
    );
    assert_eq!(admitted.view_distance(), 2);
}

#[test]
fn login_long_raw_name_trims_into_a_canonical_name() {
    let raw = format!("{}Alice", " ".repeat(128));
    let payload = login_payload(valid_uuidv4(), raw.as_bytes(), 2);
    assert!(
        payload.len() <= MAX_SMALL_PAYLOAD_BYTES,
        "the hand-built payload must stay inside the small-payload ceiling"
    );
    let admitted = admit(&payload).expect("the trimmed name is canonical");
    assert_eq!(
        admitted.display_name().as_str(),
        "Alice",
        "{CASE_LOGIN_LONG_RAW_NAME} must admit the trimmed name"
    );
}

#[test]
fn login_name_scalar_count_is_decided_after_trim() {
    let payload = login_payload(valid_uuidv4(), b"a".repeat(33).as_slice(), 2);
    assert_eq!(
        admit(&payload),
        Err(LoginAdmissionError::InvalidIdentity),
        "{CASE_LOGIN_33_SCALARS} must report the canonical name rule"
    );
}

#[test]
fn login_control_character_is_rejected_by_the_name_rule() {
    let payload = login_payload(valid_uuidv4(), b"Ali\x01ce", 2);
    assert_eq!(
        admit(&payload),
        Err(LoginAdmissionError::InvalidIdentity),
        "{CASE_LOGIN_CONTROL_CHARACTER} must report the canonical name rule"
    );
}

#[test]
fn login_missing_distance_byte_is_a_structural_rejection() {
    let mut payload = login_payload(valid_uuidv4(), b"Alice", 2);
    payload.pop();
    assert_eq!(
        LoginStart::decode_inbound(&payload),
        Err(ProtocolError::Truncated),
        "{CASE_LOGIN_MISSING_DISTANCE} rejects at the owning structural boundary"
    );
}

#[test]
fn login_trailing_byte_is_a_structural_rejection() {
    let mut payload = login_payload(valid_uuidv4(), b"Alice", 2);
    payload.push(0);
    assert_eq!(
        LoginStart::decode_inbound(&payload),
        Err(ProtocolError::TrailingBytes),
        "{CASE_LOGIN_TRAILING_BYTE} rejects at the owning structural boundary"
    );
}

#[test]
fn login_invalid_utf8_name_is_a_structural_rejection() {
    let payload = login_payload(valid_uuidv4(), b"Al\xffice", 2);
    assert_eq!(
        LoginStart::decode_inbound(&payload),
        Err(ProtocolError::InvalidString),
        "{CASE_LOGIN_INVALID_UTF8_NAME} rejects at the owning structural boundary"
    );
}

#[test]
fn login_payload_over_the_small_ceiling_is_a_size_refusal_before_any_field() {
    let mut payload = login_payload(valid_uuidv4(), b"Alice", 2);
    payload.extend(std::iter::repeat_n(
        0u8,
        MAX_SMALL_PAYLOAD_BYTES + 1 - payload.len(),
    ));
    assert_eq!(
        LoginStart::decode_inbound(&payload),
        Err(ProtocolError::Allocation),
        "an oversized payload is a size refusal, not a field failure"
    );
}

#[test]
fn inbound_login_start_keeps_the_raw_fields_admission_reads() {
    let payload = login_payload(valid_uuidv4(), b"  Alice  ", 2);
    let inbound = LoginStart::decode_inbound(&payload).expect("structurally valid login start");
    assert_eq!(inbound.player_id(), &valid_uuidv4());
    assert_eq!(inbound.display_name(), "  Alice  ");
    assert_eq!(inbound.view_distance(), 2);

    let moved: InboundLoginStart = inbound;
    assert_eq!(
        admit_login(moved)
            .expect("admitted")
            .display_name()
            .as_str(),
        "Alice"
    );
}

#[test]
fn strict_outbound_records_still_apply_their_own_policy() {
    let raw = format!("{}Alice", " ".repeat(128));
    assert_eq!(
        LoginStart::decode(&login_payload(valid_uuidv4(), raw.as_bytes(), 2)),
        Err(ProtocolError::InvalidString)
    );
}

#[test]
fn mutated_outbound_login_checks_name_then_distance_before_capacity() {
    let id = protocol::PlayerId::try_from_bytes(valid_uuidv4()).expect("uuid v4");
    let mut login = LoginStart::new(id, "Alice", 8).expect("valid login");
    login.display_name = "a".repeat(129);
    login.view_distance = 1;
    let mut destination = [0xa5; 32];
    assert_eq!(login.validate(), Err(ProtocolError::InvalidString));
    assert_eq!(login.encoded_len(), Err(ProtocolError::InvalidString));
    assert_eq!(
        login.encode_into(&mut destination[..0]),
        Err(ProtocolError::InvalidString)
    );
    assert_eq!(destination, [0xa5; 32]);
    assert_eq!(login.encode(), Err(ProtocolError::InvalidString));

    login.display_name = "Alice".to_string();
    assert_eq!(login.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(
        login.encode_into(&mut destination),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(destination, [0xa5; 32]);

    login.view_distance = 8;
    let needed = login.encoded_len().expect("valid encoded length");
    assert_eq!(needed, 16 + 1 + 5 + 1);
    assert_eq!(
        login.encode_into(&mut destination[..needed - 1]),
        Err(ProtocolError::OutputTooSmall {
            needed,
            available: needed - 1,
        })
    );
    assert_eq!(destination, [0xa5; 32]);
}
