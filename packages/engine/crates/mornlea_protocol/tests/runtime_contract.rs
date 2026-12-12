//! Foundation registration, dependency-direction, and framing contracts for
//! `protocol`. Remaining packet-family ports land one inventory row
//! at a time.

use std::fs;
use std::path::PathBuf;

#[path = "../../../tests/runtime_corpus.rs"]
mod runtime_corpus;

const FORBIDDEN_PRODUCTION_DEPS: &[&str] =
    &["mornlea_storage", "mornlea_engine", "client", "godot"];

#[test]
fn crate_identity_matches_workspace_name() {
    assert_eq!(protocol::CRATE_NAME, env!("CARGO_PKG_NAME"));
}

#[test]
fn production_manifest_depends_only_on_domain() {
    // Exactly one compression dependency is permitted: the ChunkSnapshot
    // envelope is a zstd frame with an xxhash-64 content checksum, so the
    // codec needs a real encoder rather than a decode-only crate. Every other
    // production dependency stays forbidden, including the other workspace
    // crates listed below, so this is an exact-set assertion and not a
    // "does not contain" check.
    let keys = production_dependency_keys(&read_manifest(env!("CARGO_MANIFEST_DIR")));
    assert_eq!(keys, ["mornlea_domain", "zstd"]);
    for forbidden in FORBIDDEN_PRODUCTION_DEPS {
        assert!(
            !keys.iter().any(|key| key == forbidden),
            "protocol must not depend on {forbidden}"
        );
    }
}

#[test]
fn domain_does_not_depend_on_protocol() {
    let domain_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../domain");
    let keys = production_dependency_keys(&read_manifest(domain_dir.to_str().unwrap()));
    assert!(
        !keys.iter().any(|key| key == "mornlea_protocol"),
        "domain must not depend on protocol"
    );
}

#[test]
fn inventory_assigns_protocol_families_to_this_crate() {
    let json = read_inventory();
    let owner = format!("\"eventual_owner\": \"mornlea_{}\"", env!("CARGO_PKG_NAME"));
    let count = json.matches(&owner).count();
    assert_eq!(
        count, 60,
        "protocol inventory rows drifted; update intended family ports before implementing them"
    );
    assert!(json.contains("\"id\": \"protocol.frame\""));
}

#[test]
fn frame_round_trip_preserves_packet_id_and_payload() {
    let first = protocol::write_frame(3, &[1, 2, 3]).expect("first frame");
    let second = protocol::write_frame(4, &[5, 6]).expect("second frame");
    let mut wire = first;
    wire.extend_from_slice(&second);

    let (id, payload, used) = protocol::read_frame(&wire).expect("first decode");
    assert_eq!(id, 3);
    assert_eq!(payload, [1, 2, 3]);
    let (id, payload, used_second) = protocol::read_frame(&wire[used..]).expect("second decode");
    assert_eq!(id, 4);
    assert_eq!(payload, [5, 6]);
    assert_eq!(used + used_second, wire.len());
}

#[test]
fn frame_write_uses_canonical_length_prefix() {
    let wire = protocol::write_frame(128, &[1, 2, 3]).expect("frame");
    assert_eq!(wire, [5, 0x80, 0x01, 1, 2, 3]);
}

#[test]
fn frame_read_accepts_packet_id_only() {
    let (id, payload, used) = protocol::read_frame(&[1, 7]).expect("packet id frame");
    assert_eq!(id, 7);
    assert_eq!(payload, [] as [u8; 0]);
    assert_eq!(used, 2);
}

#[test]
fn frame_read_rejects_invalid_lengths_before_payload() {
    for wire in [
        &[0u8][..],
        &[0x81, 0x80, 0x80, 0x01],
        &[0x80],
        &[0x81, 0x00],
        &[0xff, 0xff, 0xff, 0xff, 0x1f],
        &[0x80, 0x80, 0x80, 0x80, 0x80, 0],
    ] {
        assert!(
            protocol::read_frame(wire).is_err(),
            "accepted invalid length {wire:?}"
        );
    }
}

#[test]
fn frame_read_rejects_truncated_and_noncanonical_packet_id() {
    for wire in [
        &[2u8, 1][..],
        &[1, 0x80],
        &[5, 0xff, 0xff, 0xff, 0xff, 0x1f],
        &[2, 0x81, 0x00],
    ] {
        assert!(
            protocol::read_frame(wire).is_err(),
            "accepted malformed frame {wire:?}"
        );
    }
}

#[test]
fn frame_write_enforces_maximum_payload() {
    let max = vec![0u8; (protocol::MAX_FRAME_BYTES - 1) as usize];
    protocol::write_frame(0, &max).expect("maximum payload");
    let oversized = vec![0u8; protocol::MAX_FRAME_BYTES as usize];
    assert!(protocol::write_frame(0, &oversized).is_err());
}

#[test]
fn canonical_uvarint_round_trips_and_rejects_malformed() {
    for (value, encoded) in [
        (0u32, &[0x00][..]),
        (1, &[0x01]),
        (127, &[0x7f]),
        (128, &[0x80, 0x01]),
        (u32::MAX, &[0xff, 0xff, 0xff, 0xff, 0x0f]),
    ] {
        assert_eq!(protocol::encode_uvarint(value), encoded);
        let (got, used) = protocol::decode_uvarint(encoded).expect("canonical uvarint");
        assert_eq!(got, value);
        assert_eq!(used, encoded.len());
    }
    for bad in [&[0x80][..], &[0x81, 0x00], &[0xff, 0xff, 0xff, 0xff, 0x1f]] {
        assert!(
            protocol::decode_uvarint(bad).is_err(),
            "accepted malformed uvarint {bad:?}"
        );
    }
}

#[test]
fn client_hello_round_trip_preserves_current_version_bytes() {
    let hello = protocol::ClientHello::new(45).expect("current hello");
    let payload = hello.encode().expect("encode current hello");
    assert_eq!(payload, [0x2d]);
    assert_eq!(protocol::ClientHello::PACKET_ID, 0);
    let decoded = protocol::ClientHello::decode(&payload).expect("decode hello");
    assert_eq!(decoded, hello);
    assert_eq!(decoded.protocol_version, 45);
}

#[test]
fn client_hello_rejects_unknown_version_and_malformed_payload() {
    assert_eq!(
        protocol::ClientHello::new(0),
        Err(protocol::ProtocolError::UnsupportedVersion)
    );
    assert_eq!(
        protocol::ClientHello::new(46),
        Err(protocol::ProtocolError::UnsupportedVersion)
    );
    assert_eq!(
        protocol::ClientHello::decode(&[0x2e]),
        Err(protocol::ProtocolError::UnsupportedVersion)
    );
    assert!(protocol::ClientHello::decode(&[]).is_err());
    assert!(protocol::ClientHello::decode(&[0x80]).is_err());
    assert!(protocol::ClientHello::decode(&[0x81, 0x00]).is_err());
    assert_eq!(
        protocol::ClientHello::decode(&[0x2d, 0x00]),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn server_hello_round_trip_preserves_current_version_bytes() {
    let hello = protocol::ServerHello::new(45).expect("current hello");
    let payload = hello.encode().expect("encode hello");
    assert_eq!(payload, [0x2d]);
    assert_eq!(protocol::ServerHello::PACKET_ID, 0);
    let decoded = protocol::ServerHello::decode(&payload).expect("decode hello");
    assert_eq!(decoded, hello);
    assert_eq!(decoded.protocol_version, 45);
}

#[test]
fn server_hello_rejects_unknown_version_and_malformed_payload() {
    assert_eq!(
        protocol::ServerHello::new(0),
        Err(protocol::ProtocolError::UnsupportedVersion)
    );
    assert_eq!(
        protocol::ServerHello::decode(&[0x2e]),
        Err(protocol::ProtocolError::UnsupportedVersion)
    );
    assert!(protocol::ServerHello::decode(&[]).is_err());
    assert_eq!(
        protocol::ServerHello::decode(&[0x2d, 0x00]),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn handshake_reject_round_trip_preserves_golden_bytes() {
    let reject = protocol::HandshakeReject::new(42, 1, "no").expect("reject");
    let payload = reject.encode().expect("encode reject");
    assert_eq!(payload, [0x2a, 0x01, 0x02, b'n', b'o']);
    assert_eq!(protocol::HandshakeReject::PACKET_ID, 1);
    let decoded = protocol::HandshakeReject::decode(&payload).expect("decode");
    assert_eq!(decoded, reject);
    assert_eq!(decoded.server_protocol_version, 42);
    assert_eq!(decoded.code, 1);
    assert_eq!(decoded.message, "no");
}

#[test]
fn handshake_reject_round_trip_preserves_empty_message() {
    let reject = protocol::HandshakeReject::new(8, 1, "").expect("empty message");
    let payload = reject.encode().expect("encode reject");
    assert_eq!(payload, [0x08, 0x01, 0x00]);
    let decoded = protocol::HandshakeReject::decode(&payload).expect("decode");
    assert_eq!(decoded, reject);
}

#[test]
fn handshake_reject_rejects_unknown_code_and_malformed_payload() {
    assert_eq!(
        protocol::HandshakeReject::new(45, 0, ""),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::HandshakeReject::new(45, 2, ""),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::HandshakeReject::decode(&[0x2a, 0x00, 0x00]),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert!(protocol::HandshakeReject::decode(&[]).is_err());
    assert_eq!(
        protocol::HandshakeReject::decode(&[0x2a, 0x01, 0x02, b'n', b'o', 0x00]),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    assert_eq!(
        protocol::HandshakeReject::decode(&[0x2a, 0x01, 0x01, 0xff]),
        Err(protocol::ProtocolError::InvalidString)
    );
    let mut oversized = vec![0x2a, 0x01];
    oversized.extend(protocol::encode_uvarint(257));
    oversized.extend(std::iter::repeat_n(b'a', 257));
    assert_eq!(
        protocol::HandshakeReject::decode(&oversized),
        Err(protocol::ProtocolError::InvalidString)
    );
}

const GOLDEN_PLAYER_ID: [u8; 16] = [
    0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
];

#[test]
fn login_start_round_trip_preserves_golden_bytes() {
    let id = protocol::PlayerId::try_from_bytes(GOLDEN_PLAYER_ID).expect("uuid v4");
    let login = protocol::LoginStart::new(id, "Chen", 32).expect("login");
    let payload = login.encode().expect("encode current login");
    assert_eq!(
        payload,
        [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff, 0x04, b'C', b'h', b'e', b'n', 0x20,
        ]
    );
    assert_eq!(protocol::LoginStart::PACKET_ID, 0);
    let decoded = protocol::LoginStart::decode(&payload).expect("decode");
    assert_eq!(decoded, login);
    assert_eq!(decoded.player_id, id);
    assert_eq!(decoded.display_name, "Chen");
    assert_eq!(decoded.view_distance, 32);
}

#[test]
fn login_start_rejects_invalid_identity_name_range_and_malformed_payload() {
    assert_eq!(
        protocol::PlayerId::try_from_bytes([0; 16]),
        Err(domain::DomainError::InvalidIdentity)
    );
    let mut not_v4 = GOLDEN_PLAYER_ID;
    not_v4[6] = 0x55;
    assert_eq!(
        protocol::PlayerId::try_from_bytes(not_v4),
        Err(domain::DomainError::InvalidIdentity)
    );
    let id = protocol::PlayerId::try_from_bytes(GOLDEN_PLAYER_ID).expect("uuid v4");
    assert_eq!(
        protocol::LoginStart::new(id, "Chen\nName", 32),
        Err(protocol::ProtocolError::InvalidString)
    );
    assert_eq!(
        protocol::LoginStart::new(id, "Chen", 1),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::LoginStart::new(id, "Chen", 65),
        Err(protocol::ProtocolError::InvalidRange)
    );
    let mut truncated = GOLDEN_PLAYER_ID.to_vec();
    truncated.extend_from_slice(&[0x04, b'C', b'h', b'e', b'n']);
    assert!(protocol::LoginStart::decode(&truncated).is_err());
    let mut trailing = GOLDEN_PLAYER_ID.to_vec();
    trailing.extend_from_slice(&[0x04, b'C', b'h', b'e', b'n', 0x20, 0x00]);
    assert_eq!(
        protocol::LoginStart::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn login_success_round_trip_preserves_golden_bytes() {
    let id = protocol::PlayerId::try_from_bytes(GOLDEN_PLAYER_ID).expect("uuid v4");
    let success = protocol::LoginSuccess::new(id, 0x1122_3344_5566_7788);
    let payload = success.encode().expect("encode success");
    assert_eq!(
        payload,
        [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11,
        ]
    );
    assert_eq!(protocol::LoginSuccess::PACKET_ID, 0);
    let decoded = protocol::LoginSuccess::decode(&payload).expect("decode");
    assert_eq!(decoded, success);
    assert_eq!(decoded.player_id, id);
    assert_eq!(decoded.world_seed, 0x1122_3344_5566_7788);
}

#[test]
fn login_success_rejects_invalid_identity_and_malformed_payload() {
    let zero = protocol::LoginSuccess::decode(&[0; 24]);
    assert_eq!(zero, Err(protocol::ProtocolError::InvalidIdentity));
    assert!(protocol::LoginSuccess::decode(&[0; 15]).is_err());
    let mut trailing = GOLDEN_PLAYER_ID.to_vec();
    trailing.extend_from_slice(&[0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0x00]);
    assert_eq!(
        protocol::LoginSuccess::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let id = protocol::PlayerId::try_from_bytes(GOLDEN_PLAYER_ID).expect("uuid v4");
    let zero_seed = protocol::LoginSuccess::new(id, 0);
    assert_eq!(zero_seed.world_seed, 0);
    assert_eq!(
        protocol::LoginSuccess::decode(&zero_seed.encode().expect("encode zero seed"))
            .expect("decode zero seed"),
        zero_seed
    );
}

#[test]
fn login_reject_round_trip_preserves_golden_bytes() {
    let reject = protocol::LoginReject::new(2, "no").expect("reject");
    let payload = reject.encode().expect("encode reject");
    assert_eq!(payload, [0x02, 0x02, b'n', b'o']);
    assert_eq!(protocol::LoginReject::PACKET_ID, 1);
    let decoded = protocol::LoginReject::decode(&payload).expect("decode");
    assert_eq!(decoded, reject);
    assert_eq!(decoded.code, 2);
    assert_eq!(decoded.message, "no");
}

#[test]
fn login_reject_round_trip_preserves_empty_message_codes() {
    for (code, wire) in [
        (1u8, [0x01, 0x00]),
        (2, [0x02, 0x00]),
        (3, [0x03, 0x00]),
        (4, [0x04, 0x00]),
        (5, [0x05, 0x00]),
        (6, [0x06, 0x00]),
        (7, [0x07, 0x00]),
    ] {
        let reject = protocol::LoginReject::new(code, "").expect("empty message");
        let payload = reject.encode().expect("encode reject");
        assert_eq!(payload, wire, "code {code}");
        let decoded = protocol::LoginReject::decode(&payload).expect("decode");
        assert_eq!(decoded, reject);
        assert_eq!(decoded.code, code);
        assert_eq!(decoded.message, "");
    }
}

#[test]
fn login_reject_rejects_unknown_code_and_malformed_payload() {
    assert_eq!(
        protocol::LoginReject::new(0, ""),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::LoginReject::new(8, ""),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::LoginReject::decode(&[0x00, 0x00]),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert!(protocol::LoginReject::decode(&[]).is_err());
    assert_eq!(
        protocol::LoginReject::decode(&[0x02, 0x02, b'n', b'o', 0x00]),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    assert_eq!(
        protocol::LoginReject::decode(&[0x02, 0x01, 0xff]),
        Err(protocol::ProtocolError::InvalidString)
    );
    let mut oversized = vec![0x02];
    oversized.extend(protocol::encode_uvarint(257));
    oversized.extend(std::iter::repeat_n(b'a', 257));
    assert_eq!(
        protocol::LoginReject::decode(&oversized),
        Err(protocol::ProtocolError::InvalidString)
    );
}

#[test]
fn disconnect_round_trip_preserves_golden_bytes() {
    let disconnect = protocol::Disconnect::new(2, "bye").expect("disconnect");
    let payload = disconnect.encode().expect("encode disconnect");
    assert_eq!(payload, [0x02, 0x03, b'b', b'y', b'e']);
    assert_eq!(protocol::Disconnect::PACKET_ID, 6);
    let decoded = protocol::Disconnect::decode(&payload).expect("decode");
    assert_eq!(decoded, disconnect);
    assert_eq!(decoded.code, 2);
    assert_eq!(decoded.message, "bye");
}

#[test]
fn disconnect_round_trip_preserves_empty_message_codes() {
    for (code, wire) in [
        (1u8, [0x01, 0x00]),
        (2, [0x02, 0x00]),
        (3, [0x03, 0x00]),
        (4, [0x04, 0x00]),
        (5, [0x05, 0x00]),
    ] {
        let disconnect = protocol::Disconnect::new(code, "").expect("empty message");
        let payload = disconnect.encode().expect("encode disconnect");
        assert_eq!(payload, wire, "code {code}");
        let decoded = protocol::Disconnect::decode(&payload).expect("decode");
        assert_eq!(decoded, disconnect);
        assert_eq!(decoded.code, code);
        assert_eq!(decoded.message, "");
    }
}

#[test]
fn disconnect_rejects_unknown_code_and_malformed_payload() {
    assert_eq!(
        protocol::Disconnect::new(0, ""),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::Disconnect::new(6, ""),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::Disconnect::decode(&[0x00, 0x00]),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert!(protocol::Disconnect::decode(&[]).is_err());
    assert_eq!(
        protocol::Disconnect::decode(&[0x02, 0x03, b'b', b'y', b'e', 0x00]),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    assert_eq!(
        protocol::Disconnect::decode(&[0x02, 0x01, 0xff]),
        Err(protocol::ProtocolError::InvalidString)
    );
    let mut oversized = vec![0x02];
    oversized.extend(protocol::encode_uvarint(257));
    oversized.extend(std::iter::repeat_n(b'a', 257));
    assert_eq!(
        protocol::Disconnect::decode(&oversized),
        Err(protocol::ProtocolError::InvalidString)
    );
}

#[test]
fn keep_alive_round_trip_preserves_golden_bytes() {
    let keep_alive = protocol::KeepAlive::new(8).expect("keep alive");
    let payload = keep_alive.encode().expect("encode keep alive");
    assert_eq!(payload, [0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(protocol::KeepAlive::PACKET_ID, 5);
    let decoded = protocol::KeepAlive::decode(&payload).expect("decode");
    assert_eq!(decoded, keep_alive);
    assert_eq!(decoded.token, 8);
}

#[test]
fn keep_alive_rejects_zero_token_and_malformed_payload() {
    assert_eq!(
        protocol::KeepAlive::new(0),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::KeepAlive::decode(&[0; 8]),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::KeepAlive::decode(&[0x08]).is_err());
    let mut trailing = vec![0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    trailing.push(0x00);
    assert_eq!(
        protocol::KeepAlive::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn keep_alive_reply_round_trip_preserves_golden_bytes() {
    let reply = protocol::KeepAliveReply::new(6).expect("keep alive reply");
    let payload = reply.encode().expect("encode reply");
    assert_eq!(payload, [0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(protocol::KeepAliveReply::PACKET_ID, 4);
    let decoded = protocol::KeepAliveReply::decode(&payload).expect("decode");
    assert_eq!(decoded, reply);
    assert_eq!(decoded.token, 6);
}

#[test]
fn keep_alive_reply_rejects_zero_token_and_malformed_payload() {
    assert_eq!(
        protocol::KeepAliveReply::new(0),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::KeepAliveReply::decode(&[0; 8]),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::KeepAliveReply::decode(&[0x06]).is_err());
    let mut trailing = vec![0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    trailing.push(0x00);
    assert_eq!(
        protocol::KeepAliveReply::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn place_block_succeeded_round_trip_preserves_golden_bytes() {
    let ack = protocol::PlaceBlockSucceeded::new(0x1122_3344_5566_7788);
    let payload = ack.encode().expect("encode ack");
    assert_eq!(payload, [0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]);
    assert_eq!(protocol::PlaceBlockSucceeded::PACKET_ID, 20);
    let decoded = protocol::PlaceBlockSucceeded::decode(&payload).expect("decode");
    assert_eq!(decoded, ack);
    assert_eq!(decoded.sequence, 0x1122_3344_5566_7788);
}

#[test]
fn place_block_succeeded_rejects_malformed_payload_and_accepts_zero_sequence() {
    assert!(protocol::PlaceBlockSucceeded::decode(&[0x88]).is_err());
    let mut trailing = vec![0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11];
    trailing.push(0x00);
    assert_eq!(
        protocol::PlaceBlockSucceeded::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let zero = protocol::PlaceBlockSucceeded::new(0);
    assert_eq!(zero.sequence, 0);
    assert_eq!(
        protocol::PlaceBlockSucceeded::decode(&zero.encode().expect("encode zero"))
            .expect("decode zero"),
        zero
    );
}

#[test]
fn command_rejected_round_trip_preserves_golden_bytes() {
    let rejected = protocol::CommandRejected::new(7, 6).expect("occupied");
    let payload = rejected.encode().expect("encode occupied");
    assert_eq!(
        payload,
        [0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06]
    );
    assert_eq!(protocol::CommandRejected::PACKET_ID, 4);
    let decoded = protocol::CommandRejected::decode(&payload).expect("decode");
    assert_eq!(decoded, rejected);
    assert_eq!(decoded.sequence, 7);
    assert_eq!(decoded.reason, 6);
}

#[test]
fn command_rejected_round_trip_preserves_frozen_reason_ids() {
    for reason in 1u8..=15 {
        let rejected = protocol::CommandRejected::new(1, reason).expect("reason");
        let mut want = vec![0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, reason];
        let payload = rejected.encode().expect("encode reason");
        assert_eq!(payload, want, "reason {reason}");
        let decoded = protocol::CommandRejected::decode(&payload).expect("decode");
        assert_eq!(decoded.reason, reason);
        want.push(0x00);
        assert_eq!(
            protocol::CommandRejected::decode(&want),
            Err(protocol::ProtocolError::TrailingBytes)
        );
    }
}

#[test]
fn command_rejected_rejects_unknown_reason_and_malformed_payload() {
    assert_eq!(
        protocol::CommandRejected::new(1, 0),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::CommandRejected::new(1, 16),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::CommandRejected::decode(&[0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert!(protocol::CommandRejected::decode(&[0x01]).is_err());
}

#[test]
fn select_hotbar_round_trip_preserves_golden_bytes() {
    let select = protocol::SelectHotbar::new(9, 8).expect("select");
    let payload = select.encode().expect("encode select");
    assert_eq!(
        payload,
        [0x09, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08]
    );
    assert_eq!(protocol::SelectHotbar::PACKET_ID, 5);
    let decoded = protocol::SelectHotbar::decode(&payload).expect("decode");
    assert_eq!(decoded, select);
    assert_eq!(decoded.sequence, 9);
    assert_eq!(decoded.slot, 8);
}

#[test]
fn select_hotbar_rejects_invalid_slot_and_malformed_payload() {
    assert_eq!(
        protocol::SelectHotbar::new(1, 9),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::SelectHotbar::decode(&[0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09]),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::SelectHotbar::decode(&[0x09]).is_err());
    let mut trailing = vec![0x09, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08];
    trailing.push(0x00);
    assert_eq!(
        protocol::SelectHotbar::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let first = protocol::SelectHotbar::new(0, 0).expect("slot zero");
    assert_eq!(first.slot, 0);
    assert_eq!(
        protocol::SelectHotbar::decode(&first.encode().expect("encode slot zero"))
            .expect("decode slot zero"),
        first
    );
}

#[test]
fn drop_selected_item_round_trip_preserves_golden_bytes() {
    let drop = protocol::DropSelectedItem::new(0x1122_3344_5566_7788);
    let payload = drop.encode().expect("encode drop");
    assert_eq!(payload, [0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]);
    assert_eq!(protocol::DropSelectedItem::PACKET_ID, 11);
    let decoded = protocol::DropSelectedItem::decode(&payload).expect("decode");
    assert_eq!(decoded, drop);
    assert_eq!(decoded.sequence, 0x1122_3344_5566_7788);
}

#[test]
fn drop_selected_item_rejects_malformed_payload_and_accepts_zero_sequence() {
    assert!(protocol::DropSelectedItem::decode(&[0x88]).is_err());
    let mut trailing = vec![0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11];
    trailing.push(0x00);
    assert_eq!(
        protocol::DropSelectedItem::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let zero = protocol::DropSelectedItem::new(0);
    assert_eq!(zero.sequence, 0);
    assert_eq!(
        protocol::DropSelectedItem::decode(&zero.encode().expect("encode zero"))
            .expect("decode zero"),
        zero
    );
}

#[test]
fn equip_armor_round_trip_preserves_golden_bytes() {
    let equip = protocol::EquipArmor::new(18);
    let payload = equip.encode().expect("encode equip");
    assert_eq!(payload, [0x12, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(protocol::EquipArmor::PACKET_ID, 18);
    let decoded = protocol::EquipArmor::decode(&payload).expect("decode");
    assert_eq!(decoded, equip);
    assert_eq!(decoded.sequence, 18);
}

#[test]
fn equip_armor_rejects_malformed_payload_and_accepts_zero_sequence() {
    assert!(protocol::EquipArmor::decode(&[0x12]).is_err());
    let mut trailing = vec![0x12, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    trailing.push(0x00);
    assert_eq!(
        protocol::EquipArmor::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let zero = protocol::EquipArmor::new(0);
    assert_eq!(zero.sequence, 0);
    assert_eq!(
        protocol::EquipArmor::decode(&zero.encode().expect("encode zero")).expect("decode zero"),
        zero
    );
}

#[test]
fn take_crafting_output_round_trip_preserves_golden_bytes() {
    let take = protocol::TakeCraftingOutput::new(0x1122_3344_5566_7788).expect("take");
    let payload = take.encode().expect("encode take");
    assert_eq!(payload, [0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]);
    assert_eq!(protocol::TakeCraftingOutput::PACKET_ID, 15);
    let decoded = protocol::TakeCraftingOutput::decode(&payload).expect("decode");
    assert_eq!(decoded, take);
    assert_eq!(decoded.sequence, 0x1122_3344_5566_7788);
}

#[test]
fn take_crafting_output_rejects_zero_sequence_and_malformed_payload() {
    assert_eq!(
        protocol::TakeCraftingOutput::new(0),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::TakeCraftingOutput::decode(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::TakeCraftingOutput::decode(&[0x88]).is_err());
    let mut trailing = vec![0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11];
    trailing.push(0x00);
    assert_eq!(
        protocol::TakeCraftingOutput::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn move_inventory_stack_round_trip_preserves_golden_bytes() {
    let mov = protocol::MoveInventoryStack::new(10, 3, 35).expect("move");
    let payload = mov.encode().expect("encode move");
    assert_eq!(
        payload,
        [0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x23]
    );
    assert_eq!(protocol::MoveInventoryStack::PACKET_ID, 6);
    assert_eq!(protocol::INVENTORY_SLOTS, 36);
    let decoded = protocol::MoveInventoryStack::decode(&payload).expect("decode");
    assert_eq!(decoded, mov);
    assert_eq!(decoded.sequence, 10);
    assert_eq!(decoded.from, 3);
    assert_eq!(decoded.to, 35);
}

#[test]
fn move_inventory_stack_rejects_invalid_slots_and_malformed_payload() {
    assert_eq!(
        protocol::MoveInventoryStack::new(1, 36, 0),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveInventoryStack::new(1, 0, 36),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveInventoryStack::new(1, 2, 2),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveInventoryStack::decode(&[
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 36
        ]),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::MoveInventoryStack::decode(&[0x0a]).is_err());
    let mut trailing = vec![0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x23];
    trailing.push(0x00);
    assert_eq!(
        protocol::MoveInventoryStack::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let first = protocol::MoveInventoryStack::new(0, 0, 35).expect("boundary");
    assert_eq!(first.from, 0);
    assert_eq!(first.to, 35);
    assert_eq!(
        protocol::MoveInventoryStack::decode(&first.encode().expect("encode boundary"))
            .expect("decode boundary"),
        first
    );
}

#[test]
fn move_crafting_stack_round_trip_preserves_golden_bytes() {
    let mov = protocol::MoveCraftingStack::new(11, 9, 0).expect("move");
    let payload = mov.encode().expect("encode move");
    assert_eq!(
        payload,
        [0x0b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x00]
    );
    assert_eq!(protocol::MoveCraftingStack::PACKET_ID, 7);
    assert_eq!(protocol::CRAFTING_GRID_SLOTS, 9);
    assert_eq!(protocol::GRID_CRAFTING_VIEW_SLOTS, 45);
    let decoded = protocol::MoveCraftingStack::decode(&payload).expect("decode");
    assert_eq!(decoded, mov);
    assert_eq!(decoded.sequence, 11);
    assert_eq!(decoded.from, 9);
    assert_eq!(decoded.to, 0);
}

#[test]
fn move_crafting_stack_rejects_invalid_slots_and_malformed_payload() {
    assert_eq!(
        protocol::MoveCraftingStack::new(1, 45, 0),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveCraftingStack::new(1, 0, 45),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveCraftingStack::new(1, 2, 2),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveCraftingStack::new(1, 9, 10),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveCraftingStack::decode(&[
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 9, 10
        ]),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::MoveCraftingStack::decode(&[0x0b]).is_err());
    let mut trailing = vec![0x0b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x00];
    trailing.push(0x00);
    assert_eq!(
        protocol::MoveCraftingStack::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let grid_to_inv = protocol::MoveCraftingStack::new(0, 0, 44).expect("grid to inv");
    assert_eq!(grid_to_inv.from, 0);
    assert_eq!(grid_to_inv.to, 44);
    assert_eq!(
        protocol::MoveCraftingStack::decode(&grid_to_inv.encode().expect("encode"))
            .expect("decode"),
        grid_to_inv
    );
}

#[test]
fn close_container_round_trip_preserves_golden_bytes() {
    let close = protocol::CloseContainer::new(5);
    let payload = close.encode().expect("encode close");
    assert_eq!(payload, [0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(protocol::CloseContainer::PACKET_ID, 10);
    let decoded = protocol::CloseContainer::decode(&payload).expect("decode");
    assert_eq!(decoded, close);
    assert_eq!(decoded.sequence, 5);
}

#[test]
fn close_container_rejects_malformed_payload_and_accepts_zero_sequence() {
    assert!(protocol::CloseContainer::decode(&[0x05]).is_err());
    let mut trailing = vec![0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    trailing.push(0x00);
    assert_eq!(
        protocol::CloseContainer::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let zero = protocol::CloseContainer::new(0);
    assert_eq!(zero.sequence, 0);
    assert_eq!(
        protocol::CloseContainer::decode(&zero.encode().expect("encode zero"))
            .expect("decode zero"),
        zero
    );
}

#[test]
fn place_block_round_trip_preserves_golden_bytes() {
    let place = protocol::PlaceBlock::new(3, 2.0, -1.0, 4).expect("place");
    let payload = place.encode().expect("encode place");
    assert_eq!(
        payload,
        [
            0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00,
            0x80, 0xbf, 0x04
        ]
    );
    assert_eq!(protocol::PlaceBlock::PACKET_ID, 2);
    let decoded = protocol::PlaceBlock::decode(&payload).expect("decode");
    assert_eq!(decoded, place);
    assert_eq!(decoded.sequence, 3);
    assert_eq!(decoded.yaw, 2.0);
    assert_eq!(decoded.pitch, -1.0);
    assert_eq!(decoded.slot, 4);
}

#[test]
fn place_block_rejects_invalid_slot_non_finite_and_malformed_payload() {
    assert_eq!(
        protocol::PlaceBlock::new(1, 0.0, 0.0, 9),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::PlaceBlock::new(1, f32::NAN, 0.0, 0),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert_eq!(
        protocol::PlaceBlock::new(1, 0.0, f32::INFINITY, 0),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    let mut nan_yaw = vec![0u8; 8];
    nan_yaw.extend_from_slice(&0x7fc0_0000u32.to_le_bytes());
    nan_yaw.extend_from_slice(&0f32.to_le_bytes());
    nan_yaw.push(0);
    assert_eq!(
        protocol::PlaceBlock::decode(&nan_yaw),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert_eq!(
        protocol::PlaceBlock::decode(&[
            0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00,
            0x80, 0xbf, 0x09
        ]),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::PlaceBlock::decode(&[0x03]).is_err());
    let mut trailing = vec![
        0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x80,
        0xbf, 0x04,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::PlaceBlock::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let first = protocol::PlaceBlock::new(0, 0.0, 0.0, 0).expect("slot zero");
    let last = protocol::PlaceBlock::new(0, 0.0, 0.0, 8).expect("slot eight");
    assert_eq!(first.slot, 0);
    assert_eq!(last.slot, 8);
    assert_eq!(
        protocol::PlaceBlock::decode(&first.encode().expect("encode slot zero"))
            .expect("decode slot zero"),
        first
    );
}

#[test]
fn open_container_round_trip_preserves_golden_bytes() {
    let open = protocol::OpenContainer::new(3, 1.5, -0.5).expect("open");
    let payload = open.encode().expect("encode open");
    assert_eq!(
        payload,
        [
            0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x3f, 0x00, 0x00,
            0x00, 0xbf
        ]
    );
    assert_eq!(protocol::OpenContainer::PACKET_ID, 8);
    let decoded = protocol::OpenContainer::decode(&payload).expect("decode");
    assert_eq!(decoded, open);
    assert_eq!(decoded.sequence, 3);
    assert_eq!(decoded.yaw, 1.5);
    assert_eq!(decoded.pitch, -0.5);
}

#[test]
fn open_container_rejects_non_finite_and_malformed_payload() {
    assert_eq!(
        protocol::OpenContainer::new(1, f32::NAN, 0.0),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert_eq!(
        protocol::OpenContainer::new(1, 0.0, f32::NEG_INFINITY),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    let mut inf_pitch = vec![0u8; 8];
    inf_pitch.extend_from_slice(&0f32.to_le_bytes());
    inf_pitch.extend_from_slice(&0x7f80_0000u32.to_le_bytes());
    assert_eq!(
        protocol::OpenContainer::decode(&inf_pitch),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert!(protocol::OpenContainer::decode(&[0x03]).is_err());
    let mut trailing = vec![
        0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x3f, 0x00, 0x00, 0x00,
        0xbf,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::OpenContainer::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let zero = protocol::OpenContainer::new(0, 0.0, 0.0).expect("zero");
    assert_eq!(zero.sequence, 0);
    assert_eq!(
        protocol::OpenContainer::decode(&zero.encode().expect("encode zero")).expect("decode zero"),
        zero
    );
}

#[test]
fn request_chunk_resync_round_trip_preserves_golden_bytes() {
    let resync = protocol::RequestChunkResync::new(4, domain::Dimension::OVERWORLD, -2, 3, 5);
    let payload = resync.encode().expect("encode resync");
    assert_eq!(
        payload,
        [
            0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xfe, 0xff,
            0xff, 0xff, 0x03, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00
        ]
    );
    assert_eq!(protocol::RequestChunkResync::PACKET_ID, 3);
    let decoded = protocol::RequestChunkResync::decode(&payload).expect("decode");
    assert_eq!(decoded, resync);
    assert_eq!(decoded.chunk_x, -2);
    assert_eq!(decoded.chunk_z, 3);
    assert_eq!(decoded.have_revision, 5);
    let depths = protocol::RequestChunkResync::new(0, domain::Dimension::DEPTHS, -1, -1, 0);
    assert_eq!(
        protocol::RequestChunkResync::decode(&depths.encode().expect("encode depths"))
            .expect("decode depths"),
        depths
    );
}

#[test]
fn request_chunk_resync_rejects_unknown_dimension_and_malformed_payload() {
    let mut unknown = vec![0u8; 8];
    unknown.extend_from_slice(&2i32.to_le_bytes());
    unknown.extend_from_slice(&0i32.to_le_bytes());
    unknown.extend_from_slice(&0i32.to_le_bytes());
    unknown.extend_from_slice(&0u64.to_le_bytes());
    assert_eq!(
        protocol::RequestChunkResync::decode(&unknown),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    let mut far = vec![0u8; 8];
    far.extend_from_slice(&0x0000_0100i32.to_le_bytes());
    far.extend_from_slice(&0i32.to_le_bytes());
    far.extend_from_slice(&0i32.to_le_bytes());
    far.extend_from_slice(&0u64.to_le_bytes());
    assert!(protocol::RequestChunkResync::decode(&far).is_err());
    assert!(protocol::RequestChunkResync::decode(&[0x04]).is_err());
    let mut trailing = vec![
        0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xfe, 0xff, 0xff,
        0xff, 0x03, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::RequestChunkResync::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn till_soil_round_trip_preserves_golden_bytes() {
    let till = protocol::TillSoil::new(12, 2.0, -1.0).expect("till");
    let payload = till.encode().expect("encode till");
    assert_eq!(
        payload,
        [
            0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00,
            0x80, 0xbf
        ]
    );
    assert_eq!(protocol::TillSoil::PACKET_ID, 13);
    let decoded = protocol::TillSoil::decode(&payload).expect("decode");
    assert_eq!(decoded, till);
    assert_eq!(decoded.yaw, 2.0);
    assert_eq!(decoded.pitch, -1.0);
}

#[test]
fn till_soil_rejects_non_finite_and_malformed_payload() {
    assert_eq!(
        protocol::TillSoil::new(1, f32::NAN, 0.0),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert_eq!(
        protocol::TillSoil::new(1, 0.0, f32::NEG_INFINITY),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert!(protocol::TillSoil::decode(&[0x0c]).is_err());
    let mut trailing = vec![
        0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x80,
        0xbf,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::TillSoil::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let zero = protocol::TillSoil::new(0, 0.0, 0.0).expect("zero");
    assert_eq!(
        protocol::TillSoil::decode(&zero.encode().expect("encode zero")).expect("decode zero"),
        zero
    );
}

#[test]
fn bone_meal_round_trip_preserves_golden_bytes() {
    let packet = protocol::BoneMeal::new(12, 2.0, -1.0).expect("codec");
    let payload = packet.encode().expect("encode bone meal");
    assert_eq!(
        payload,
        [
            0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00,
            0x80, 0xbf
        ]
    );
    assert_eq!(protocol::BoneMeal::PACKET_ID, 14);
    let decoded = protocol::BoneMeal::decode(&payload).expect("decode");
    assert_eq!(decoded, packet);
    assert_eq!(decoded.sequence, 12);
    assert_eq!(decoded.yaw, 2.0);
    assert_eq!(decoded.pitch, -1.0);
}

#[test]
fn bone_meal_rejects_non_finite_and_malformed_payload() {
    assert_eq!(
        protocol::BoneMeal::new(1, f32::NAN, 0.0),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert_eq!(
        protocol::BoneMeal::new(1, 0.0, f32::NEG_INFINITY),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    let mut inf_pitch = vec![0u8; 8];
    inf_pitch.extend_from_slice(&0f32.to_le_bytes());
    inf_pitch.extend_from_slice(&0x7f80_0000u32.to_le_bytes());
    assert_eq!(
        protocol::BoneMeal::decode(&inf_pitch),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert!(protocol::BoneMeal::decode(&[0x03]).is_err());
    let mut trailing = vec![
        0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x80,
        0xbf,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::BoneMeal::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let zero = protocol::BoneMeal::new(0, 0.0, 0.0).expect("zero");
    assert_eq!(
        protocol::BoneMeal::decode(&zero.encode().expect("encode zero")).expect("decode zero"),
        zero
    );
}

#[test]
fn collect_water_round_trip_preserves_golden_bytes() {
    let packet = protocol::CollectWater::new(16, 2.0, -1.0).expect("codec");
    let payload = packet.encode().expect("encode collect water");
    assert_eq!(
        payload,
        [
            0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00,
            0x80, 0xbf
        ]
    );
    assert_eq!(protocol::CollectWater::PACKET_ID, 16);
    let decoded = protocol::CollectWater::decode(&payload).expect("decode");
    assert_eq!(decoded, packet);
    assert_eq!(decoded.sequence, 16);
    assert_eq!(decoded.yaw, 2.0);
    assert_eq!(decoded.pitch, -1.0);
}

#[test]
fn collect_water_rejects_non_finite_and_malformed_payload() {
    assert_eq!(
        protocol::CollectWater::new(1, f32::NAN, 0.0),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert_eq!(
        protocol::CollectWater::new(1, 0.0, f32::NEG_INFINITY),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    let mut inf_pitch = vec![0u8; 8];
    inf_pitch.extend_from_slice(&0f32.to_le_bytes());
    inf_pitch.extend_from_slice(&0x7f80_0000u32.to_le_bytes());
    assert_eq!(
        protocol::CollectWater::decode(&inf_pitch),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert!(protocol::CollectWater::decode(&[0x03]).is_err());
    let mut trailing = vec![
        0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x80,
        0xbf,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::CollectWater::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let zero = protocol::CollectWater::new(0, 0.0, 0.0).expect("zero");
    assert_eq!(
        protocol::CollectWater::decode(&zero.encode().expect("encode zero")).expect("decode zero"),
        zero
    );
}

#[test]
fn place_water_round_trip_preserves_golden_bytes() {
    let packet = protocol::PlaceWater::new(17, 2.0, -1.0).expect("codec");
    let payload = packet.encode().expect("encode place water");
    assert_eq!(
        payload,
        [
            0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00,
            0x80, 0xbf
        ]
    );
    assert_eq!(protocol::PlaceWater::PACKET_ID, 17);
    let decoded = protocol::PlaceWater::decode(&payload).expect("decode");
    assert_eq!(decoded, packet);
    assert_eq!(decoded.sequence, 17);
    assert_eq!(decoded.yaw, 2.0);
    assert_eq!(decoded.pitch, -1.0);
}

#[test]
fn place_water_rejects_non_finite_and_malformed_payload() {
    assert_eq!(
        protocol::PlaceWater::new(1, f32::NAN, 0.0),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert_eq!(
        protocol::PlaceWater::new(1, 0.0, f32::NEG_INFINITY),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    let mut inf_pitch = vec![0u8; 8];
    inf_pitch.extend_from_slice(&0f32.to_le_bytes());
    inf_pitch.extend_from_slice(&0x7f80_0000u32.to_le_bytes());
    assert_eq!(
        protocol::PlaceWater::decode(&inf_pitch),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert!(protocol::PlaceWater::decode(&[0x03]).is_err());
    let mut trailing = vec![
        0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x80,
        0xbf,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::PlaceWater::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let zero = protocol::PlaceWater::new(0, 0.0, 0.0).expect("zero");
    assert_eq!(
        protocol::PlaceWater::decode(&zero.encode().expect("encode zero")).expect("decode zero"),
        zero
    );
}

#[test]
fn move_container_stack_round_trip_preserves_golden_bytes() {
    let container = protocol::ContainerRef {
        dimension: 0,
        chunk_x: -3,
        chunk_z: 7,
        kind: 0,
        slot: 5,
        generation: 9,
    };
    let move_stack = protocol::MoveContainerStack::new(4, container, 0, 36).expect("move");
    let payload = move_stack
        .encode()
        .expect("validated container move is encodable");
    assert_eq!(
        payload,
        [
            0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xfd, 0xff,
            0xff, 0xff, 0x07, 0x00, 0x00, 0x00, 0x00, 0x05, 0x09, 0x00, 0x00, 0x00, 0x00, 0x24
        ]
    );
    assert_eq!(protocol::MoveContainerStack::PACKET_ID, 9);
    assert_eq!(payload.len(), 28);
    let decoded = protocol::MoveContainerStack::decode(&payload).expect("decode");
    assert_eq!(decoded, move_stack);
    assert_eq!(decoded.container, container);
    assert_eq!(decoded.from, 0);
    assert_eq!(decoded.to, 36);
    let chest = protocol::ContainerRef {
        dimension: 0,
        chunk_x: 1,
        chunk_z: -2,
        kind: 1,
        slot: 3,
        generation: 4,
    };
    let chest_move = protocol::MoveContainerStack::new(5, chest, 62, 3).expect("chest move");
    assert_eq!(
        protocol::MoveContainerStack::decode(
            &chest_move
                .encode()
                .expect("validated chest move is encodable"),
        )
        .expect("decode chest"),
        chest_move
    );
}

#[test]
fn move_container_stack_rejects_invalid_container_and_malformed_payload() {
    let container = protocol::ContainerRef {
        dimension: 0,
        chunk_x: -3,
        chunk_z: 7,
        kind: 0,
        slot: 5,
        generation: 9,
    };
    assert_eq!(
        protocol::MoveContainerStack::new(1, container, 0, 0),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveContainerStack::new(1, container, 0, 38),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveContainerStack::new(1, container, 39, 0),
        Err(protocol::ProtocolError::InvalidRange)
    );
    let chest = protocol::ContainerRef {
        dimension: 0,
        chunk_x: 1,
        chunk_z: -2,
        kind: 1,
        slot: 3,
        generation: 4,
    };
    assert_eq!(
        protocol::MoveContainerStack::new(1, chest, 0, 63),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::ContainerRef {
            dimension: 0,
            chunk_x: 1,
            chunk_z: 2,
            kind: 2,
            slot: 0,
            generation: 1,
        }
        .to_domain_present(),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::ContainerRef {
            dimension: 0,
            chunk_x: 1,
            chunk_z: 2,
            kind: 0,
            slot: 32,
            generation: 1,
        }
        .to_domain_present(),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::ContainerRef {
            dimension: 0,
            chunk_x: 1,
            chunk_z: 2,
            kind: 1,
            slot: 16,
            generation: 1,
        }
        .to_domain_present(),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::ContainerRef {
            dimension: 0,
            chunk_x: 1,
            chunk_z: 2,
            kind: 0,
            slot: 0,
            generation: 0,
        }
        .to_domain_present(),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::ContainerRef {
            dimension: 1,
            chunk_x: 1,
            chunk_z: 2,
            kind: 0,
            slot: 0,
            generation: 1,
        }
        .to_domain_present(),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::MoveContainerStack::decode(&[0x04]).is_err());
    let mut trailing = vec![
        0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xfd, 0xff, 0xff,
        0xff, 0x07, 0x00, 0x00, 0x00, 0x00, 0x05, 0x09, 0x00, 0x00, 0x00, 0x00, 0x24,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::MoveContainerStack::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn move_stack_partial_round_trip_preserves_golden_bytes() {
    let container = protocol::ContainerRef {
        dimension: 0,
        chunk_x: -3,
        chunk_z: 7,
        kind: 1,
        slot: 5,
        generation: 9,
    };
    let partial = protocol::MoveStackPartial::new(19, container, 2, 10, 34, true).expect("partial");
    let payload = partial
        .encode()
        .expect("validated stack split move is encodable");
    assert_eq!(
        payload,
        [
            0x13, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xfd, 0xff,
            0xff, 0xff, 0x07, 0x00, 0x00, 0x00, 0x01, 0x05, 0x09, 0x00, 0x00, 0x00, 0x02, 0x0a,
            0x22, 0x01
        ]
    );
    assert_eq!(protocol::MoveStackPartial::PACKET_ID, 19);
    assert_eq!(payload.len(), 30);
    let decoded = protocol::MoveStackPartial::decode(&payload).expect("decode");
    assert_eq!(decoded, partial);
    assert!(decoded.single);
    assert_eq!(decoded.view, 2);
    let inventory = protocol::MoveStackPartial::new(
        7,
        protocol::ContainerRef::NONE,
        protocol::STACK_VIEW_INVENTORY,
        0,
        35,
        false,
    )
    .expect("inventory split");
    assert_eq!(
        protocol::MoveStackPartial::decode(
            &inventory
                .encode()
                .expect("validated inventory split is encodable"),
        )
        .expect("decode inventory"),
        inventory
    );
}

#[test]
fn move_stack_partial_rejects_invalid_view_and_malformed_payload() {
    let container = protocol::ContainerRef {
        dimension: 0,
        chunk_x: -3,
        chunk_z: 7,
        kind: 1,
        slot: 5,
        generation: 9,
    };
    assert_eq!(
        protocol::MoveStackPartial::new(1, container, 2, 0, 0, true),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveStackPartial::new(1, container, 2, 0, 63, true),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveStackPartial::new(1, protocol::ContainerRef::NONE, 0, 0, 36, true),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveStackPartial::new(1, container, 0, 0, 1, true),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveStackPartial::new(1, protocol::ContainerRef::NONE, 1, 0, 45, true),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::MoveStackPartial::new(1, protocol::ContainerRef::NONE, 3, 0, 1, true),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    let mut bad_single = vec![
        0x13, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xfd, 0xff, 0xff,
        0xff, 0x07, 0x00, 0x00, 0x00, 0x01, 0x05, 0x09, 0x00, 0x00, 0x00, 0x02, 0x0a, 0x22, 0x02,
    ];
    assert_eq!(
        protocol::MoveStackPartial::decode(&bad_single),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert!(protocol::MoveStackPartial::decode(&[0x13]).is_err());
    bad_single.truncate(bad_single.len() - 1);
    assert!(protocol::MoveStackPartial::decode(&bad_single).is_err());
    let mut trailing = vec![
        0x13, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xfd, 0xff, 0xff,
        0xff, 0x07, 0x00, 0x00, 0x00, 0x01, 0x05, 0x09, 0x00, 0x00, 0x00, 0x02, 0x0a, 0x22, 0x01,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::MoveStackPartial::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn quick_move_stack_round_trip_preserves_golden_bytes() {
    let container = protocol::ContainerRef {
        dimension: 0,
        chunk_x: 4,
        chunk_z: -2,
        kind: 0,
        slot: 3,
        generation: 5,
    };
    let quick = protocol::QuickMoveStack::new(20, container, 2, 38).expect("quick");
    let payload = quick.encode().expect("validated quick move is encodable");
    assert_eq!(
        payload,
        [
            0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00,
            0x00, 0x00, 0xfe, 0xff, 0xff, 0xff, 0x00, 0x03, 0x05, 0x00, 0x00, 0x00, 0x02, 0x26
        ]
    );
    assert_eq!(protocol::QuickMoveStack::PACKET_ID, 20);
    assert_eq!(payload.len(), 28);
    let decoded = protocol::QuickMoveStack::decode(&payload).expect("decode");
    assert_eq!(decoded, quick);
    assert_eq!(decoded.from, 38);
    let crafting = protocol::QuickMoveStack::new(
        8,
        protocol::ContainerRef::NONE,
        protocol::STACK_VIEW_CRAFTING,
        44,
    )
    .expect("crafting quick");
    assert_eq!(
        protocol::QuickMoveStack::decode(
            &crafting
                .encode()
                .expect("validated crafting quick move is encodable"),
        )
        .expect("decode crafting"),
        crafting
    );
}

#[test]
fn quick_move_stack_rejects_invalid_view_and_malformed_payload() {
    let container = protocol::ContainerRef {
        dimension: 0,
        chunk_x: 4,
        chunk_z: -2,
        kind: 0,
        slot: 3,
        generation: 5,
    };
    assert_eq!(
        protocol::QuickMoveStack::new(1, container, 2, 39),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::QuickMoveStack::new(1, protocol::ContainerRef::NONE, 0, 36),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::QuickMoveStack::new(1, protocol::ContainerRef::NONE, 1, 45),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::QuickMoveStack::new(1, protocol::ContainerRef::NONE, 9, 0),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::QuickMoveStack::new(1, container, 0, 0),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::QuickMoveStack::decode(&[0x14]).is_err());
    let mut trailing = vec![
        0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00,
        0x00, 0xfe, 0xff, 0xff, 0xff, 0x00, 0x03, 0x05, 0x00, 0x00, 0x00, 0x02, 0x26,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::QuickMoveStack::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn drop_stack_round_trip_preserves_golden_bytes() {
    let container = protocol::ContainerRef {
        dimension: 0,
        chunk_x: -3,
        chunk_z: 7,
        kind: 1,
        slot: 5,
        generation: 9,
    };
    let drop = protocol::DropStack::new(21, container, 2, 62).expect("drop");
    let payload = drop.encode().expect("validated stack drop is encodable");
    assert_eq!(
        payload,
        [
            0x15, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xfd, 0xff,
            0xff, 0xff, 0x07, 0x00, 0x00, 0x00, 0x01, 0x05, 0x09, 0x00, 0x00, 0x00, 0x02, 0x3e
        ]
    );
    assert_eq!(protocol::DropStack::PACKET_ID, 21);
    assert_eq!(payload.len(), 28);
    let decoded = protocol::DropStack::decode(&payload).expect("decode");
    assert_eq!(decoded, drop);
    assert_eq!(decoded.slot, 62);
    assert_eq!(decoded.view, 2);
    let inventory = protocol::DropStack::new(1, protocol::ContainerRef::NONE, 0, 35).expect("drop");
    assert_eq!(
        protocol::DropStack::decode(
            &inventory
                .encode()
                .expect("validated inventory drop is encodable"),
        )
        .expect("decode inventory"),
        inventory
    );
}

#[test]
fn drop_stack_rejects_invalid_view_and_malformed_payload() {
    let container = protocol::ContainerRef {
        dimension: 0,
        chunk_x: -3,
        chunk_z: 7,
        kind: 1,
        slot: 5,
        generation: 9,
    };
    assert_eq!(
        protocol::DropStack::new(1, container, 2, 63),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::DropStack::new(1, protocol::ContainerRef::NONE, 0, 36),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::DropStack::new(1, protocol::ContainerRef::NONE, 1, 45),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::DropStack::new(1, protocol::ContainerRef::NONE, 7, 0),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::DropStack::new(1, container, 1, 0),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::DropStack::decode(&[0x15]).is_err());
    let mut trailing = vec![
        0x15, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xfd, 0xff, 0xff,
        0xff, 0x07, 0x00, 0x00, 0x00, 0x01, 0x05, 0x09, 0x00, 0x00, 0x00, 0x02, 0x3e,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::DropStack::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn chat_command_round_trip_preserves_golden_bytes() {
    let command = protocol::ChatCommand::new("chop oak".to_owned()).expect("command");
    let payload = command.encode().expect("encode command");
    assert_eq!(
        payload,
        [0x08, 0x63, 0x68, 0x6f, 0x70, 0x20, 0x6f, 0x61, 0x6b]
    );
    assert_eq!(protocol::ChatCommand::PACKET_ID, 12);
    let decoded = protocol::ChatCommand::decode(&payload).expect("decode");
    assert_eq!(decoded, command);
    assert_eq!(decoded.text, "chop oak");
}

#[test]
fn chat_command_rejects_blank_control_and_malformed_payload() {
    assert!(protocol::ChatCommand::new(String::new()).is_err());
    assert!(protocol::ChatCommand::new("  ".to_owned()).is_err());
    assert!(protocol::ChatCommand::new(" chop".to_owned()).is_err());
    assert!(protocol::ChatCommand::new("chop ".to_owned()).is_err());
    assert!(protocol::ChatCommand::new("ch\u{7}op".to_owned()).is_err());
    let oversized = "a".repeat(protocol::CHAT_COMMAND_TEXT_MAX_BYTES + 1);
    assert!(protocol::ChatCommand::new(oversized).is_err());
    let maximum = "a".repeat(protocol::CHAT_COMMAND_TEXT_MAX_BYTES);
    assert_eq!(
        protocol::ChatCommand::decode(
            &protocol::ChatCommand::new(maximum.clone())
                .expect("maximum")
                .encode()
                .expect("encode maximum")
        )
        .expect("decode maximum")
        .text,
        maximum
    );
    assert_eq!(
        protocol::ChatCommand::decode(&[0x00]),
        Err(protocol::ProtocolError::InvalidString)
    );
    // A declared length the remaining payload cannot complete is an
    // incomplete payload: the family's own reader reports `Truncated`, which
    // is the frozen corpus category the Go producer publishes for the same
    // bytes through its rejected-proper-prefix resolver.
    assert_eq!(
        protocol::ChatCommand::decode(&[0x08, 0x63, 0x68, 0x6f]),
        Err(protocol::ProtocolError::Truncated)
    );
    assert_eq!(
        protocol::ChatCommand::decode(&[0x08, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]),
        Err(protocol::ProtocolError::InvalidString)
    );
    let mut trailing = vec![0x08, 0x63, 0x68, 0x6f, 0x70, 0x20, 0x6f, 0x61, 0x6b];
    trailing.push(0x00);
    assert_eq!(
        protocol::ChatCommand::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn player_input_round_trip_preserves_golden_bytes() {
    let input = protocol::PlayerInput::new(1, -1, 1, true, 1.5, -0.5, true, false, false, false)
        .expect("input");
    let payload = input.encode().expect("encode input");
    assert_eq!(
        payload,
        [
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0x01, 0x01, 0x00, 0x00, 0xc0,
            0x3f, 0x00, 0x00, 0x00, 0xbf, 0x01, 0x00, 0x00, 0x00
        ]
    );
    assert_eq!(protocol::PlayerInput::PACKET_ID, 0);
    let decoded = protocol::PlayerInput::decode(&payload).expect("decode");
    assert_eq!(decoded, input);
    assert_eq!(decoded.move_x, -1);
    assert_eq!(decoded.move_z, 1);
    assert!(decoded.jump);
    assert!(decoded.mining);
    assert!(!decoded.eating);
    assert!(!decoded.sprinting);
    assert!(!decoded.sneaking);
    let eating = protocol::PlayerInput::new(2, 0, 0, false, 0.0, 0.0, false, true, false, false)
        .expect("eating input");
    assert_eq!(
        protocol::PlayerInput::decode(&eating.encode().expect("encode eating"))
            .expect("decode eating"),
        eating
    );
}

#[test]
fn player_input_rejects_non_finite_and_malformed_payload() {
    assert_eq!(
        protocol::PlayerInput::new(1, 0, 0, false, f32::NAN, 0.0, false, false, false, false),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert_eq!(
        protocol::PlayerInput::new(
            1,
            0,
            0,
            false,
            0.0,
            f32::INFINITY,
            false,
            false,
            false,
            false
        ),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    let mut nan_yaw = vec![0u8; 8];
    nan_yaw.extend_from_slice(&0i8.to_le_bytes());
    nan_yaw.extend_from_slice(&0i8.to_le_bytes());
    nan_yaw.push(0);
    nan_yaw.extend_from_slice(&0x7fc0_0000u32.to_le_bytes());
    nan_yaw.extend_from_slice(&0f32.to_le_bytes());
    nan_yaw.extend_from_slice(&[0, 0, 0, 0]);
    assert_eq!(
        protocol::PlayerInput::decode(&nan_yaw),
        Err(protocol::ProtocolError::InvalidFloat)
    );
    assert!(protocol::PlayerInput::decode(&[0x01]).is_err());
    let mut trailing = vec![
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0x01, 0x01, 0x00, 0x00, 0xc0, 0x3f,
        0x00, 0x00, 0x00, 0xbf, 0x01, 0x00, 0x00, 0x00,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::PlayerInput::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let mut bad_flag = vec![
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    assert_eq!(
        protocol::PlayerInput::decode(&bad_flag),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    bad_flag.truncate(bad_flag.len() - 1);
    assert!(protocol::PlayerInput::decode(&bad_flag).is_err());
}

#[test]
fn combat_hit_round_trip_preserves_golden_bytes() {
    let hit = protocol::CombatHit::new(0x0102_0304_0506_0708, 6, 2).expect("hit");
    let payload = hit.encode().expect("encode hit");
    assert_eq!(
        payload,
        [0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x06, 0x02]
    );
    assert_eq!(protocol::CombatHit::PACKET_ID, 25);
    assert_eq!(payload.len(), 10);
    let decoded = protocol::CombatHit::decode(&payload).expect("decode");
    assert_eq!(decoded, hit);
    assert_eq!(decoded.damage, 6);
    assert_eq!(decoded.target_kind, 2);
}

#[test]
fn combat_hit_rejects_invalid_range_and_malformed_payload() {
    assert_eq!(
        protocol::CombatHit::new(0, 6, 2),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::CombatHit::new(1, 0, 2),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::CombatHit::new(1, protocol::MAX_HEALTH + 1, 2),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::CombatHit::new(1, 6, 0),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    assert_eq!(
        protocol::CombatHit::new(1, 6, 4),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    for kind in [
        protocol::COMBAT_TARGET_PLAYER,
        protocol::COMBAT_TARGET_HOSTILE,
        protocol::COMBAT_TARGET_PASSIVE,
    ] {
        let full = protocol::CombatHit::new(1, 1, kind).expect("kind");
        assert_eq!(
            protocol::CombatHit::decode(&full.encode().expect("encode full")).expect("decode full"),
            full
        );
    }
    assert!(
        protocol::CombatHit::decode(&[0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x06])
            .is_err()
    );
    let mut trailing = vec![0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x06, 0x02];
    trailing.push(0x00);
    assert_eq!(
        protocol::CombatHit::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn remote_player_despawn_round_trip_preserves_golden_bytes() {
    let player = protocol::PlayerId::try_from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ])
    .expect("player");
    let despawn = protocol::RemotePlayerDespawn::new(player);
    let payload = despawn.encode().expect("encode despawn");
    assert_eq!(
        payload,
        [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff
        ]
    );
    assert_eq!(protocol::RemotePlayerDespawn::PACKET_ID, 8);
    assert_eq!(payload.len(), 16);
    let decoded = protocol::RemotePlayerDespawn::decode(&payload).expect("decode");
    assert_eq!(decoded, despawn);
}

#[test]
fn remote_player_despawn_rejects_invalid_identity_and_malformed_payload() {
    let mut not_v4 = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ];
    not_v4[6] = 0x06;
    assert_eq!(
        protocol::RemotePlayerDespawn::decode(&not_v4),
        Err(protocol::ProtocolError::InvalidIdentity)
    );
    assert_eq!(
        protocol::RemotePlayerDespawn::decode(&[0u8; 16]),
        Err(protocol::ProtocolError::InvalidIdentity)
    );
    assert!(
        protocol::RemotePlayerDespawn::decode(&[
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee
        ])
        .is_err()
    );
    let mut trailing = vec![
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::RemotePlayerDespawn::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

fn read_manifest(dir: &str) -> String {
    fs::read_to_string(PathBuf::from(dir).join("Cargo.toml")).expect("crate manifest")
}

fn read_inventory() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../testdata/runtime-migration/contracts.json");
    fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn production_dependency_keys(manifest: &str) -> Vec<String> {
    let Some(rest) = manifest.split("[dependencies]\n").nth(1) else {
        return Vec::new();
    };
    let section = rest.split("\n[").next().unwrap_or(rest);
    section
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            line.split('=')
                .next()
                .map(str::trim)
                .filter(|key| !key.is_empty())
                .map(str::to_string)
        })
        .collect()
}

#[test]
fn block_changes_round_trip_preserves_golden_bytes() {
    let changes = protocol::BlockChanges::new(
        domain::Dimension::OVERWORLD,
        1,
        -1,
        1,
        2,
        vec![protocol::BlockChange {
            x: 16,
            y: -64,
            z: -1,
            block: 2,
        }],
    )
    .expect("changes");
    let payload = changes.encode().expect("encode");
    assert_eq!(
        payload,
        [
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x01, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x10, 0x00, 0x00, 0x00, 0xc0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02,
            0x00,
        ]
    );
    assert_eq!(protocol::BlockChanges::PACKET_ID, 1);
    assert_eq!(payload.len(), 43);
    let decoded = protocol::BlockChanges::decode(&payload).expect("decode");
    assert_eq!(decoded, changes);
}

#[test]
fn block_changes_rejects_invalid_revision_position_and_malformed_payload() {
    let change = protocol::BlockChange {
        x: 16,
        y: -64,
        z: -1,
        block: 2,
    };
    let valid =
        protocol::BlockChanges::new(domain::Dimension::OVERWORLD, 1, -1, 1, 2, vec![change])
            .expect("valid");
    assert!(
        protocol::BlockChanges::new(domain::Dimension::OVERWORLD, 1, -1, 0, 1, vec![change],)
            .is_err()
    );
    assert!(
        protocol::BlockChanges::new(domain::Dimension::OVERWORLD, 1, -1, 1, 3, vec![change],)
            .is_err()
    );
    assert!(
        protocol::BlockChanges::new(
            domain::Dimension::OVERWORLD,
            1,
            -1,
            u64::MAX,
            0,
            vec![change],
        )
        .is_err()
    );
    // The block must stay inside the announced chunk.
    assert!(
        protocol::BlockChanges::new(
            domain::Dimension::OVERWORLD,
            1,
            -1,
            1,
            2,
            vec![protocol::BlockChange {
                x: 32,
                y: -64,
                z: -1,
                block: 2,
            }],
        )
        .is_err()
    );
    // World span ends below the highest Y. The Y-span check is the range
    // boundary, distinct from the unregistered-numbering boundary below: the
    // Go validator answers the two with different messages, so the split gate
    // reports a different variant for each.
    assert_eq!(
        protocol::BlockChanges::new(
            domain::Dimension::OVERWORLD,
            1,
            -1,
            1,
            2,
            vec![protocol::BlockChange {
                x: 16,
                y: 320,
                z: -1,
                block: 2,
            }],
        ),
        Err(protocol::ProtocolError::InvalidRange)
    );
    // Unregistered block numbers are rejected as the enum boundary.
    assert_eq!(
        protocol::BlockChanges::new(
            domain::Dimension::OVERWORLD,
            1,
            -1,
            1,
            2,
            vec![protocol::BlockChange {
                x: 16,
                y: -64,
                z: -1,
                block: 90,
            }],
        ),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    // Records must be sorted by chunk-ordered block index.
    assert!(
        protocol::BlockChanges::new(
            domain::Dimension::OVERWORLD,
            1,
            -1,
            1,
            2,
            vec![
                protocol::BlockChange {
                    x: 17,
                    y: -64,
                    z: -1,
                    block: 2,
                },
                change,
            ],
        )
        .is_err()
    );
    // Truncated and trailing payloads fail before publication.
    assert!(protocol::BlockChanges::decode(&valid.encode().expect("encode")[..42]).is_err());
    let mut trailing = valid.encode().expect("encode");
    trailing.push(0x00);
    assert_eq!(
        protocol::BlockChanges::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn forget_chunks_round_trip_preserves_golden_bytes() {
    let forget = protocol::ForgetChunks::new(domain::Dimension::OVERWORLD, vec![(1, -1), (2, 3)])
        .expect("forget");
    let payload = forget.encode().expect("encode");
    assert_eq!(
        payload,
        [
            0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x02,
            0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
        ]
    );
    assert_eq!(protocol::ForgetChunks::PACKET_ID, 2);
    assert_eq!(payload.len(), 21);
    let decoded = protocol::ForgetChunks::decode(&payload).expect("decode");
    assert_eq!(decoded, forget);
}

#[test]
fn forget_chunks_rejects_empty_duplicate_and_malformed_payload() {
    let forget = protocol::ForgetChunks::new(domain::Dimension::OVERWORLD, vec![(1, -1), (2, 3)])
        .expect("forget");
    assert_eq!(
        protocol::ForgetChunks::new(domain::Dimension::OVERWORLD, Vec::new()),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(
        protocol::ForgetChunks::new(domain::Dimension::OVERWORLD, vec![(1, -1), (1, -1)],).is_err()
    );
    assert!(protocol::ForgetChunks::new(domain::Dimension::DEPTHS, vec![(1, -1), (2, 3)],).is_ok());
    // A truncated batch never publishes partial coordinates.
    assert!(protocol::ForgetChunks::decode(&forget.encode().expect("encode")[..17]).is_err());
    // A zero count carries no observable meaning.
    assert!(protocol::ForgetChunks::decode(&[0, 0, 0, 0, 0]).is_err());
    let mut trailing = forget.encode().expect("encode");
    trailing.push(0x00);
    assert_eq!(
        protocol::ForgetChunks::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn companion_despawn_round_trip_preserves_identity_bytes() {
    let companion = protocol::CompanionId::try_from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ])
    .expect("companion");
    let despawn = protocol::CompanionDespawn::new(companion);
    let payload = despawn.encode().expect("encode despawn");
    assert_eq!(
        payload,
        [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff
        ]
    );
    assert_eq!(protocol::CompanionDespawn::PACKET_ID, 19);
    assert_eq!(payload.len(), 16);
    assert_eq!(
        protocol::CompanionDespawn::decode(&payload).expect("decode"),
        despawn
    );
}

#[test]
fn companion_despawn_rejects_invalid_identity_and_malformed_payload() {
    let mut not_v4 = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ];
    not_v4[6] = 0x06;
    assert_eq!(
        protocol::CompanionDespawn::decode(&not_v4),
        Err(protocol::ProtocolError::InvalidIdentity)
    );
    assert!(protocol::CompanionDespawn::decode(&[0u8; 16]).is_err());
    assert!(protocol::CompanionDespawn::decode(&[0u8; 15]).is_err());
    let mut trailing = vec![
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ];
    trailing.push(0x00);
    assert_eq!(
        protocol::CompanionDespawn::decode(&trailing),
        Err(protocol::ProtocolError::FrameTooLarge)
    );
}

/// Wraps one nonzero hostile identity the domain rule admits.
fn hostile_id(id: u64) -> protocol::HostileId {
    protocol::HostileId::try_new(id).expect("reviewed nonzero hostile identity")
}

/// Wraps one nonzero passive identity the domain rule admits.
fn passive_id(id: u64) -> protocol::PassiveId {
    protocol::PassiveId::try_new(id).expect("reviewed nonzero passive identity")
}

fn projectile_id(id: u64) -> protocol::ProjectileId {
    protocol::ProjectileId::try_new(id).expect("reviewed nonzero projectile identity")
}

#[test]
fn hostile_despawn_round_trip_preserves_batch_bytes() {
    let despawn = protocol::HostileDespawn::new(
        0x0102_0304_0506_0708,
        vec![hostile_id(7), hostile_id(9), hostile_id(12)],
    )
    .expect("batch");
    let payload = despawn.encode().expect("encode");
    assert_eq!(
        payload,
        [
            0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x03, 0x07, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x09, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00,
        ]
    );
    assert_eq!(protocol::HostileDespawn::PACKET_ID, 24);
    assert_eq!(payload.len(), 9 + 3 * 8);
    assert_eq!(
        protocol::HostileDespawn::decode(&payload).expect("decode"),
        despawn
    );
}

#[test]
fn hostile_despawn_rejects_unsorted_zero_and_malformed_payload() {
    assert!(protocol::HostileDespawn::new(1, Vec::new()).is_err());
    assert!(protocol::HostileDespawn::new(1, vec![hostile_id(7), hostile_id(7)]).is_err());
    assert!(protocol::HostileDespawn::new(1, vec![hostile_id(9), hostile_id(7)]).is_err());
    // A zero identity is refused where the identity is read, because the
    // checked domain `HostileId` has no zero form to construct.
    let mut zero_id = vec![1, 0, 0, 0, 0, 0, 0, 0, 0x01];
    zero_id.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        protocol::HostileDespawn::decode(&zero_id),
        Err(protocol::ProtocolError::InvalidIdentity)
    );
    let mut over = Vec::new();
    for id in 1..=protocol::MAX_HOSTILE_RECORDS {
        over.push(hostile_id(u64::from(id)));
    }
    over.push(hostile_id(u64::from(protocol::MAX_HOSTILE_RECORDS) + 1));
    assert!(protocol::HostileDespawn::new(1, over).is_err());
    // A payload whose length disagrees with the count is rejected whole.
    let mut short = vec![1, 0, 0, 0, 0, 0, 0, 0, 0x02];
    short.extend_from_slice(&[7, 0, 0, 0, 0, 0, 0, 0]);
    assert!(protocol::HostileDespawn::decode(&short).is_err());
    // A payload longer than the declared records fails the exact-length
    // check before any record is published.
    let padded = vec![1, 0, 0, 0, 0, 0, 0, 0, 0x01, 7, 0, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(
        protocol::HostileDespawn::decode(&padded),
        Err(protocol::ProtocolError::Truncated)
    );
    let exact = vec![1, 0, 0, 0, 0, 0, 0, 0, 0x01, 7, 0, 0, 0, 0, 0, 0, 0];
    assert!(protocol::HostileDespawn::decode(&exact).is_ok());
    assert!(protocol::HostileDespawn::decode(&[1, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
}

#[test]
fn projectile_despawn_round_trip_preserves_batch_bytes() {
    let despawn = protocol::ProjectileDespawn::new(
        0x0102_0304_0506_0708,
        vec![projectile_id(3), projectile_id(200)],
    )
    .expect("batch");
    let payload = despawn.encode().expect("encode");
    assert_eq!(
        payload,
        [
            0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x02, 0x03, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0xc8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]
    );
    assert_eq!(protocol::ProjectileDespawn::PACKET_ID, 31);
    assert_eq!(payload.len(), 9 + 2 * 8);
    assert_eq!(
        protocol::ProjectileDespawn::decode(&payload).expect("decode"),
        despawn
    );
}

#[test]
fn projectile_despawn_rejects_unsorted_zero_and_malformed_payload() {
    assert!(protocol::ProjectileDespawn::new(1, Vec::new()).is_err());
    assert!(protocol::ProjectileDespawn::new(1, vec![projectile_id(4), projectile_id(4)]).is_err());
    assert!(protocol::ProjectileDespawn::new(1, vec![projectile_id(9), projectile_id(4)]).is_err());
    // A zero identity is refused where the identity is read, because the
    // checked domain `ProjectileId` has no zero form to construct.
    let mut zero_id = vec![1, 0, 0, 0, 0, 0, 0, 0, 0x01];
    zero_id.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        protocol::ProjectileDespawn::decode(&zero_id),
        Err(protocol::ProtocolError::InvalidIdentity)
    );
    let mut over = Vec::new();
    for id in 1..=protocol::MAX_PROJECTILE_RECORDS {
        over.push(projectile_id(u64::from(id)));
    }
    over.push(projectile_id(
        u64::from(protocol::MAX_PROJECTILE_RECORDS) + 1,
    ));
    assert!(protocol::ProjectileDespawn::new(1, over).is_err());
    let short = vec![1, 0, 0, 0, 0, 0, 0, 0, 0x02, 3, 0, 0, 0, 0, 0, 0, 0];
    assert!(protocol::ProjectileDespawn::decode(&short).is_err());
    assert!(protocol::ProjectileDespawn::decode(&[1, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
}

#[test]
fn passive_despawn_round_trip_preserves_batch_bytes() {
    let despawn = protocol::PassiveDespawn::new(
        0x0102_0304_0506_0708,
        vec![
            protocol::PassiveDespawnRecord {
                id: passive_id(4),
                reason: protocol::PASSIVE_DESPAWN_VANISHED,
            },
            protocol::PassiveDespawnRecord {
                id: passive_id(9),
                reason: protocol::PASSIVE_DESPAWN_DIED,
            },
        ],
    )
    .expect("batch");
    let payload = despawn.encode().expect("encode");
    assert_eq!(
        payload,
        [
            0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x02, 0x04, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x09, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
        ]
    );
    assert_eq!(protocol::PassiveDespawn::PACKET_ID, 28);
    assert_eq!(payload.len(), 9 + 2 * 9);
    assert_eq!(
        protocol::PassiveDespawn::decode(&payload).expect("decode"),
        despawn
    );
}

#[test]
fn passive_despawn_rejects_unsorted_zero_reason_and_malformed_payload() {
    let vanished = protocol::PassiveDespawnRecord {
        id: passive_id(4),
        reason: protocol::PASSIVE_DESPAWN_VANISHED,
    };
    let died = protocol::PassiveDespawnRecord {
        id: passive_id(9),
        reason: protocol::PASSIVE_DESPAWN_DIED,
    };
    assert!(protocol::PassiveDespawn::new(1, Vec::new()).is_err());
    assert!(protocol::PassiveDespawn::new(1, vec![died, vanished]).is_err());
    // A zero identity is refused where the identity is read, because the
    // checked domain `PassiveId` has no zero form to construct.
    let mut zero_id = vec![1, 0, 0, 0, 0, 0, 0, 0, 0x01];
    zero_id.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
    zero_id.push(0);
    assert_eq!(
        protocol::PassiveDespawn::decode(&zero_id),
        Err(protocol::ProtocolError::InvalidIdentity)
    );
    assert_eq!(
        protocol::PassiveDespawn::new(
            1,
            vec![protocol::PassiveDespawnRecord {
                id: passive_id(4),
                reason: 2
            }],
        ),
        Err(protocol::ProtocolError::InvalidEnum)
    );
    // A payload whose length disagrees with the count is rejected whole.
    let short = vec![1, 0, 0, 0, 0, 0, 0, 0, 0x02, 4, 0, 0, 0, 0, 0, 0, 0, 0];
    assert!(protocol::PassiveDespawn::decode(&short).is_err());
    assert!(protocol::PassiveDespawn::decode(&[1, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
}

#[test]
fn chest_state_round_trip_preserves_slot_bytes() {
    let chest = protocol::ContainerRef {
        dimension: 0,
        chunk_x: 5,
        chunk_z: -6,
        kind: protocol::CONTAINER_KIND_CHEST,
        slot: 3,
        generation: 11,
    };
    let mut items = [protocol::ItemStack::EMPTY; protocol::CHEST_SLOTS];
    items[0] = protocol::ItemStack::try_new(1, 5, 0).expect("stone");
    items[26] = protocol::ItemStack::try_new(2, 1, 0).expect("dirt");
    let state = protocol::ChestState::new(chest, items).expect("state");
    let payload = state.encode().expect("encode");
    assert_eq!(protocol::ChestState::PACKET_ID, 15);
    assert_eq!(payload.len(), 18 + protocol::CHEST_SLOTS * 5);
    assert_eq!(&payload[18..23], &[0x01, 0x00, 0x05, 0x00, 0x00]);
    assert_eq!(
        &payload[payload.len() - 5..],
        &[0x02, 0x00, 0x01, 0x00, 0x00]
    );
    let decoded = protocol::ChestState::decode(&payload).expect("decode");
    assert_eq!(decoded, state);
}

#[test]
fn chest_state_rejects_wrong_reference_and_malformed_payload() {
    let furnace = protocol::ContainerRef {
        dimension: 0,
        chunk_x: 5,
        chunk_z: -6,
        kind: protocol::CONTAINER_KIND_FURNACE,
        slot: 3,
        generation: 11,
    };
    let items = [protocol::ItemStack::EMPTY; protocol::CHEST_SLOTS];
    // A chest state must name a chest, not a furnace.
    assert!(protocol::ChestState::new(furnace, items).is_err());
    assert!(protocol::ChestState::new(protocol::ContainerRef::NONE, items).is_err());
    let chest = protocol::ContainerRef {
        dimension: 0,
        chunk_x: 5,
        chunk_z: -6,
        kind: protocol::CONTAINER_KIND_CHEST,
        slot: 3,
        generation: 11,
    };
    let state = protocol::ChestState::new(chest, items).expect("state");
    let payload = state.encode().expect("encode");
    // A registered chest reference is accepted and round-trips.
    assert_eq!(
        protocol::ChestState::decode(&payload).expect("decode"),
        state
    );
    // Truncated and trailing payloads fail before publication.
    assert!(protocol::ChestState::decode(&payload[..payload.len() - 1]).is_err());
    let mut trailing = payload.clone();
    trailing.push(0x00);
    assert_eq!(
        protocol::ChestState::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn furnace_state_round_trip_preserves_golden_bytes() {
    let furnace = protocol::ContainerRef {
        dimension: 0,
        chunk_x: 1,
        chunk_z: -1,
        kind: protocol::CONTAINER_KIND_FURNACE,
        slot: 5,
        generation: 7,
    };
    let state = protocol::FurnaceState::new(
        furnace,
        protocol::ItemStack::try_new(6, 3, 0).expect("raw iron"),
        protocol::ItemStack::EMPTY,
        protocol::ItemStack::try_new(7, 1, 0).expect("iron ingot"),
        120,
        1600,
    )
    .expect("state");
    let payload = state.encode().expect("encode");
    assert_eq!(protocol::FurnaceState::PACKET_ID, 13);
    assert_eq!(payload.len(), 18 + 3 * 5 + 3);
    // The furnace reference stays the shared 18-byte layout.
    assert_eq!(
        &payload[..18],
        &[
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x00, 0x05,
            0x07, 0x00, 0x00, 0x00,
        ]
    );
    // Input, fuel, and output follow in that fixed order.
    assert_eq!(&payload[18..23], &[0x06, 0x00, 0x03, 0x00, 0x00]);
    assert_eq!(&payload[23..28], &[0x00, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[28..33], &[0x07, 0x00, 0x01, 0x00, 0x00]);
    // Progress is a single byte and burn time a little-endian u16.
    assert_eq!(payload[33], 120);
    assert_eq!(&payload[34..36], &[0x40, 0x06]);
    assert_eq!(protocol::FurnaceState::PACKET_ID, 13);
    assert_eq!(payload.len(), 18 + 3 * 5 + 3);
    assert_eq!(
        protocol::FurnaceState::decode(&payload).expect("decode"),
        state
    );
}

#[test]
fn furnace_state_rejects_invalid_slots_timers_and_malformed_payload() {
    let furnace = protocol::ContainerRef {
        dimension: 0,
        chunk_x: 1,
        chunk_z: -1,
        kind: protocol::CONTAINER_KIND_FURNACE,
        slot: 5,
        generation: 7,
    };
    let chest = protocol::ContainerRef {
        dimension: 0,
        chunk_x: 1,
        chunk_z: -1,
        kind: protocol::CONTAINER_KIND_CHEST,
        slot: 5,
        generation: 7,
    };
    let base = protocol::FurnaceState::new(
        furnace,
        protocol::ItemStack::try_new(6, 3, 0).expect("raw iron"),
        protocol::ItemStack::EMPTY,
        protocol::ItemStack::try_new(7, 1, 0).expect("iron ingot"),
        120,
        1600,
    )
    .expect("state");
    // A furnace state must name a furnace.
    assert!(
        protocol::FurnaceState::new(
            chest,
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::EMPTY,
            0,
            0,
        )
        .is_err()
    );
    // Timer bounds come from the authoritative furnace contract.
    assert_eq!(
        protocol::FurnaceState::new(
            furnace,
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::EMPTY,
            protocol::FURNACE_SMELT_TICKS,
            0,
        ),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert_eq!(
        protocol::FurnaceState::new(
            furnace,
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::EMPTY,
            0,
            protocol::FURNACE_BURN_TICKS + 1,
        ),
        Err(protocol::ProtocolError::InvalidRange)
    );
    // The input slot only accepts a registered smelting input, the fuel slot
    // only empty or coal, and the output slot only a fixed smelting product.
    assert!(
        protocol::FurnaceState::new(
            furnace,
            protocol::ItemStack::try_new(1, 1, 0).expect("stone"),
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::EMPTY,
            0,
            0,
        )
        .is_err()
    );
    assert!(
        protocol::FurnaceState::new(
            furnace,
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::try_new(1, 1, 0).expect("stone"),
            protocol::ItemStack::EMPTY,
            0,
            0,
        )
        .is_err()
    );
    assert!(
        protocol::FurnaceState::new(
            furnace,
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::try_new(1, 1, 0).expect("stone"),
            0,
            0,
        )
        .is_err()
    );
    // Coal is a legal fuel.
    assert!(
        protocol::FurnaceState::new(
            furnace,
            protocol::ItemStack::EMPTY,
            protocol::ItemStack::try_new(5, 1, 0).expect("coal"),
            protocol::ItemStack::EMPTY,
            0,
            0,
        )
        .is_ok()
    );
    let payload = base.encode().expect("encode");
    assert!(protocol::FurnaceState::decode(&payload[..payload.len() - 1]).is_err());
    let mut trailing = payload.clone();
    trailing.push(0x00);
    assert_eq!(
        protocol::FurnaceState::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn crafting_state_round_trip_preserves_golden_bytes() {
    let mut slots = [protocol::ItemStack::EMPTY; 9];
    slots[0] = protocol::ItemStack::try_new(1, 2, 0).expect("stone");
    slots[4] = protocol::ItemStack::try_new(37, 1, 0).expect("stick");
    let state = protocol::CraftingState::new(
        3,
        slots,
        protocol::ItemStack::try_new(4, 4, 0).expect("stone brick"),
    )
    .expect("state");
    let payload = state.encode().expect("encode");
    assert_eq!(protocol::CraftingState::PACKET_ID, 21);
    assert_eq!(payload.len(), 1 + 9 * 5 + 5);
    assert_eq!(payload[0], 3);
    // Grid slot 0 carries the stone stack, slot 4 the stick, the rest empty.
    assert_eq!(&payload[1..6], &[0x01, 0x00, 0x02, 0x00, 0x00]);
    assert_eq!(&payload[6..21], &[0x00; 15]);
    assert_eq!(&payload[21..26], &[0x25, 0x00, 0x01, 0x00, 0x00]);
    assert_eq!(&payload[26..46], &[0x00; 20]);
    // The derived output slot is always present.
    assert_eq!(&payload[46..51], &[0x04, 0x00, 0x04, 0x00, 0x00]);
    assert_eq!(protocol::CraftingState::PACKET_ID, 21);
    assert_eq!(payload.len(), 1 + 9 * 5 + 5);
    assert_eq!(
        protocol::CraftingState::decode(&payload).expect("decode"),
        state
    );
}

#[test]
fn crafting_state_rejects_unknown_size_residue_and_malformed_payload() {
    let empty = [protocol::ItemStack::EMPTY; 9];
    for size in [0u8, 1, 4, 255] {
        assert!(protocol::CraftingState::new(size, empty, protocol::ItemStack::EMPTY).is_err());
    }
    let mut personal = empty;
    personal[0] = protocol::ItemStack::try_new(1, 1, 0).expect("stone");
    assert!(
        protocol::CraftingState::new(
            protocol::CRAFTING_GRID_SIZE_PERSONAL,
            personal,
            protocol::ItemStack::EMPTY
        )
        .is_ok()
    );
    personal[4] = protocol::ItemStack::try_new(1, 1, 0).expect("stone");
    // A personal grid may not carry residue beyond its own size.
    assert!(
        protocol::CraftingState::new(
            protocol::CRAFTING_GRID_SIZE_PERSONAL,
            personal,
            protocol::ItemStack::EMPTY
        )
        .is_err()
    );
    let mut slots = personal;
    slots[4] = protocol::ItemStack::EMPTY;
    let state = protocol::CraftingState::new(
        protocol::CRAFTING_GRID_SIZE_WORKBENCH,
        slots,
        protocol::ItemStack::EMPTY,
    )
    .expect("state");
    let payload = state.encode().expect("encode");
    assert!(protocol::CraftingState::decode(&payload[..payload.len() - 1]).is_err());
    let mut trailing = payload.clone();
    trailing.push(0x00);
    assert_eq!(
        protocol::CraftingState::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
}

#[test]
fn inventory_state_round_trip_preserves_golden_bytes() {
    let mut hotbar = [protocol::ItemStack::EMPTY; protocol::HOTBAR_SLOTS];
    hotbar[0] = protocol::ItemStack::try_new(1, 5, 0).expect("stone");
    hotbar[4] = protocol::ItemStack::try_new(3, 64, 0).expect("grass");
    let mut backpack = [protocol::ItemStack::EMPTY; protocol::BACKPACK_SLOTS];
    backpack[0] = protocol::ItemStack::try_new(2, 1, 0).expect("dirt");
    backpack[protocol::BACKPACK_SLOTS - 1] = protocol::ItemStack::try_new(1, 9, 0).expect("stone");
    let state = protocol::InventoryState::new(2, hotbar, backpack).expect("state");
    let payload = state.encode().expect("encode");
    assert_eq!(protocol::InventoryState::PACKET_ID, 10);
    assert_eq!(payload.len(), protocol::INVENTORY_STATE_WIRE_BYTES);
    assert_eq!(payload[0], 2);
    assert_eq!(&payload[1..6], &[0x01, 0x00, 0x05, 0x00, 0x00]);
    assert_eq!(&payload[21..26], &[0x03, 0x00, 0x40, 0x00, 0x00]);
    let backpack_start = 1 + protocol::HOTBAR_SLOTS * 5;
    assert_eq!(
        &payload[backpack_start..backpack_start + 5],
        &[0x02, 0x00, 0x01, 0x00, 0x00]
    );
    let tail = payload.len() - 5;
    assert_eq!(&payload[tail..], &[0x01, 0x00, 0x09, 0x00, 0x00]);
    assert_eq!(
        protocol::InventoryState::decode(&payload).expect("decode"),
        state
    );
}

#[test]
fn inventory_state_rejects_unknown_selected_and_malformed_payload() {
    let empty_hotbar = [protocol::ItemStack::EMPTY; protocol::HOTBAR_SLOTS];
    let empty_backpack = [protocol::ItemStack::EMPTY; protocol::BACKPACK_SLOTS];
    assert_eq!(
        protocol::InventoryState::new(9, empty_hotbar, empty_backpack),
        Err(protocol::ProtocolError::InvalidRange)
    );
    assert!(protocol::InventoryState::new(8, empty_hotbar, empty_backpack).is_ok());
    let state = protocol::InventoryState::new(0, empty_hotbar, empty_backpack).expect("state");
    let payload = state.encode().expect("encode");
    assert!(protocol::InventoryState::decode(&payload[..payload.len() - 1]).is_err());
    let mut trailing = payload.clone();
    trailing.push(0x00);
    assert_eq!(
        protocol::InventoryState::decode(&trailing),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    // An unregistered item number in any slot is rejected.
    // Item 66 is the exclusive upper bound of registered item numbers.
    assert!(protocol::ItemStack::try_new(66, 1, 0).is_err());
    let mut hotbar = empty_hotbar;
    hotbar[3] = protocol::ItemStack::try_new(65, 1, 0).expect("item");
    let encoded = protocol::InventoryState::new(0, hotbar, empty_backpack)
        .expect("state")
        .encode()
        .expect("encode");
    let slot = 1 + 3 * 5;
    let mut corrupt = encoded.clone();
    corrupt[slot] = 0xff;
    corrupt[slot + 1] = 0xff;
    assert!(protocol::InventoryState::decode(&corrupt).is_err());
}

#[test]
fn hostile_spawn_round_trip_preserves_batch_bytes() {
    let spawn = protocol::HostileSpawn::new(
        0x0102_0304_0506_0708,
        vec![
            protocol::HostileSpawnRecord {
                id: hostile_id(7),
                dimension: domain::Dimension::OVERWORLD,
                position: [2.5, 1.0, -3.25],
                yaw: 1.25,
                health: 14,
                kind: protocol::HOSTILE_KIND_BONE_THROWER,
            },
            protocol::HostileSpawnRecord {
                id: hostile_id(9),
                dimension: domain::Dimension::OVERWORLD,
                position: [-8.5, 65.5, 12.75],
                yaw: -2.5,
                health: 20,
                kind: protocol::HOSTILE_KIND_NIGHTWALKER,
            },
        ],
    )
    .expect("spawn");
    let payload = spawn.encode().expect("encode");
    assert_eq!(protocol::HostileSpawn::PACKET_ID, 22);
    assert_eq!(payload.len(), 9 + 2 * 30);
    assert_eq!(
        &payload[..9],
        &[0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x02]
    );
    assert_eq!(&payload[9..17], &[0x07, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&payload[17..21], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[21..25], &[0x00, 0x00, 0x20, 0x40]);
    assert_eq!(&payload[25..29], &[0x00, 0x00, 0x80, 0x3f]);
    assert_eq!(&payload[29..33], &[0x00, 0x00, 0x50, 0xc0]);
    assert_eq!(&payload[33..37], &[0x00, 0x00, 0xa0, 0x3f]);
    assert_eq!(payload[37], 14);
    assert_eq!(payload[38], 1);
    // The second record starts at the fixed 30-byte stride after the first.
    assert_eq!(&payload[39..43], &[0x09, 0, 0, 0]);
    assert_eq!(payload.len(), 9 + 2 * 30);
    assert_eq!(
        protocol::HostileSpawn::decode(&payload).expect("decode"),
        spawn
    );
}

#[test]
fn hostile_spawn_rejects_invalid_records_and_malformed_payload() {
    let record = protocol::HostileSpawnRecord {
        id: hostile_id(7),
        dimension: domain::Dimension::OVERWORLD,
        position: [1.0, 2.0, 3.0],
        yaw: 0.5,
        health: 10,
        kind: protocol::HOSTILE_KIND_NIGHTWALKER,
    };
    let base = |record: protocol::HostileSpawnRecord| protocol::HostileSpawnRecord { ..record };
    let mut foreign = base(record);
    foreign.dimension = domain::Dimension::DEPTHS;
    let mut bad_health = base(record);
    bad_health.health = 0;
    let mut over_health = base(record);
    over_health.health = 21;
    let mut bad_kind = base(record);
    bad_kind.kind = 2;
    let mut bad_yaw = base(record);
    bad_yaw.yaw = f32::NAN;
    for bad in [foreign, bad_health, over_health, bad_kind, bad_yaw] {
        assert!(protocol::HostileSpawn::new(1, vec![bad]).is_err());
    }
    assert!(protocol::HostileSpawn::new(1, vec![base(record), base(record)]).is_err());
    assert!(protocol::HostileSpawn::new(1, Vec::new()).is_err());
    // A zero identity is refused where the identity is read, because the
    // checked domain `HostileId` has no zero form to construct.
    let mut zero_id = vec![0, 0, 0, 0, 0, 0, 0, 0, 0x01];
    zero_id.extend_from_slice(&[0u8; 30]);
    assert_eq!(
        protocol::HostileSpawn::decode(&zero_id),
        Err(protocol::ProtocolError::InvalidIdentity)
    );
    let valid = protocol::HostileSpawn::new(1, vec![record]).expect("spawn");
    let payload = valid.encode().expect("encode");
    assert!(protocol::HostileSpawn::decode(&payload[..payload.len() - 1]).is_err());
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::HostileSpawn::decode(&padded),
        Err(protocol::ProtocolError::Truncated)
    );
}

#[test]
fn hostile_state_round_trip_preserves_batch_bytes() {
    let state = protocol::HostileState::new(
        0x0102_0304_0506_0708,
        vec![protocol::HostileStateRecord {
            id: hostile_id(7),
            position: [2.5, 1.0, -3.25],
            velocity: [0.5, -1.25, 0.0],
            yaw: 1.25,
            health: 13,
            kind: protocol::HOSTILE_KIND_BONE_THROWER,
        }],
    )
    .expect("state");
    let payload = state.encode().expect("encode");
    assert_eq!(protocol::HostileState::PACKET_ID, 23);
    assert_eq!(payload.len(), 9 + 38);
    assert_eq!(
        &payload[..9],
        &[0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x01]
    );
    assert_eq!(&payload[9..17], &[0x07, 0, 0, 0, 0, 0, 0, 0]);
    // Position is 2.5, 1.0, -3.25 and velocity 0.5, -1.25, 0.0 in that order.
    assert_eq!(&payload[17..21], &[0x00, 0x00, 0x20, 0x40]);
    assert_eq!(&payload[21..25], &[0x00, 0x00, 0x80, 0x3f]);
    assert_eq!(&payload[25..29], &[0x00, 0x00, 0x50, 0xc0]);
    assert_eq!(&payload[29..33], &[0x00, 0x00, 0x00, 0x3f]);
    assert_eq!(&payload[33..37], &[0x00, 0x00, 0xa0, 0xbf]);
    assert_eq!(&payload[37..41], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(payload.len(), 9 + 38);
    assert_eq!(
        protocol::HostileState::decode(&payload).expect("decode"),
        state
    );
}

#[test]
fn hostile_state_rejects_invalid_records_and_malformed_payload() {
    let record = protocol::HostileStateRecord {
        id: hostile_id(7),
        position: [1.0, 2.0, 3.0],
        velocity: [0.0, 0.0, 0.0],
        yaw: 0.5,
        health: 10,
        kind: protocol::HOSTILE_KIND_NIGHTWALKER,
    };
    let mut bad_velocity = record;
    bad_velocity.velocity = [f32::INFINITY, 0.0, 0.0];
    let mut bad_health = record;
    bad_health.health = 21;
    let mut bad_kind = record;
    bad_kind.kind = 2;
    for bad in [bad_velocity, bad_health, bad_kind] {
        assert!(protocol::HostileState::new(1, vec![bad]).is_err());
    }
    assert!(protocol::HostileState::new(1, vec![record, record]).is_err());
    assert!(protocol::HostileState::new(1, Vec::new()).is_err());
    // A zero identity is refused where the identity is read, because the
    // checked domain `HostileId` has no zero form to construct.
    let mut zero_id = vec![0, 0, 0, 0, 0, 0, 0, 0, 0x01];
    zero_id.extend_from_slice(&[0u8; 38]);
    assert_eq!(
        protocol::HostileState::decode(&zero_id),
        Err(protocol::ProtocolError::InvalidIdentity)
    );
    let valid = protocol::HostileState::new(1, vec![record]).expect("state");
    let payload = valid.encode().expect("encode");
    assert!(protocol::HostileState::decode(&payload[..payload.len() - 1]).is_err());
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::HostileState::decode(&padded),
        Err(protocol::ProtocolError::Truncated)
    );
}

#[test]
fn player_state_round_trip_preserves_golden_bytes() {
    let active = protocol::PlayerState::new(
        0,
        0,
        domain::Dimension::OVERWORLD,
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        0.0,
        0.0,
        false,
        false,
        false,
        true,
        protocol::BlockPos { x: 1, y: 2, z: 3 },
        6,
        15,
        true,
        15,
        300,
        0,
        false,
        0,
        24000,
        0,
        0,
        0,
        0,
        0,
    )
    .expect("active player state");
    let payload = active.encode().expect("encode active");
    assert_eq!(protocol::PlayerState::PACKET_ID, 3);
    assert_eq!(payload.len(), 93);
    // Mining state sits after the four boolean phase bits.
    assert_eq!(&payload[52..56], &[0x00, 0x00, 0x00, 0x01]);
    assert_eq!(&payload[56..60], &[0x01, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[60..64], &[0x02, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[64..68], &[0x03, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[68..70], &[0x06, 0x00]);
    assert_eq!(&payload[70..72], &[0x0f, 0x00]);
    assert_eq!(payload[72], 0x01);
    // Health, then the u16 oxygen, lock the survival field order.
    assert_eq!(payload[73], 0x0f);
    assert_eq!(&payload[74..76], &[0x2c, 0x01]);
    assert_eq!(&payload[80..88], &24000u64.to_le_bytes());
    assert_eq!(
        protocol::PlayerState::decode(&payload).expect("decode"),
        active
    );

    // A mid-range oxygen and day phase offset prove both are u16 little-endian
    // in their own slots rather than adjacent zero-value neighbours.
    let drowned = protocol::PlayerState::new(
        0,
        0,
        domain::Dimension::OVERWORLD,
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        0.0,
        0.0,
        false,
        false,
        false,
        false,
        protocol::BlockPos { x: 0, y: 0, z: 0 },
        0,
        0,
        false,
        15,
        0x0101,
        0,
        false,
        0x0101,
        24000,
        0,
        0,
        0,
        0,
        0,
    )
    .expect("drowned player state");
    let payload = drowned.encode().expect("encode drowned");
    assert_eq!(payload.len(), 93);
    assert_eq!(&payload[74..76], &[0x01, 0x01]);
    assert_eq!(&payload[78..80], &[0x01, 0x01]);
    assert_eq!(
        protocol::PlayerState::decode(&payload).expect("decode"),
        drowned
    );

    // Weather, season, in-season progress, temperature and armor points are the
    // five trailing bytes; a mid-value sample per byte pins the order.
    let seasonal = protocol::PlayerState::new(
        0,
        0,
        domain::Dimension::OVERWORLD,
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        0.0,
        0.0,
        false,
        false,
        false,
        false,
        protocol::BlockPos { x: 0, y: 0, z: 0 },
        0,
        0,
        false,
        15,
        300,
        12,
        false,
        0,
        24000,
        protocol::WEATHER_RAIN,
        protocol::SEASON_AUTUMN,
        128,
        -8,
        15,
    )
    .expect("seasonal player state");
    let payload = seasonal.encode().expect("encode seasonal");
    assert_eq!(payload.len(), 93);
    assert_eq!(payload[76], 12);
    assert_eq!(payload[88], protocol::WEATHER_RAIN);
    assert_eq!(payload[89], protocol::SEASON_AUTUMN);
    assert_eq!(payload[90], 128);
    assert_eq!(payload[91], 0xf8);
    assert_eq!(payload[92], 15);
    assert_eq!(
        protocol::PlayerState::decode(&payload).expect("decode"),
        seasonal
    );
}

#[test]
fn player_state_rejects_out_of_range_fields_and_malformed_payload() {
    let active = protocol::PlayerState::new(
        7,
        9,
        domain::Dimension::OVERWORLD,
        [1.0, 2.0, 3.0],
        [0.5, 0.0, 0.0],
        0.25,
        -0.5,
        true,
        true,
        false,
        true,
        protocol::BlockPos { x: 4, y: 5, z: 6 },
        6,
        15,
        true,
        20,
        300,
        20,
        false,
        23999,
        24000,
        2,
        3,
        255,
        45,
        20,
    )
    .expect("active player state");

    let mut bad_health = active.clone();
    bad_health.health = 21;
    let mut bad_oxygen = active.clone();
    bad_oxygen.oxygen = 301;
    let mut bad_hunger = active.clone();
    bad_hunger.hunger = 21;
    let mut bad_phase = active.clone();
    bad_phase.day_phase_offset = 24000;
    let mut bad_weather = active.clone();
    bad_weather.weather_kind = 3;
    let mut bad_season = active.clone();
    bad_season.season = 4;
    let mut bad_armor = active.clone();
    bad_armor.armor_points = 21;
    let mut bad_position = active.clone();
    bad_position.position = [f32::NAN, 0.0, 0.0];
    let mut bad_yaw = active.clone();
    bad_yaw.yaw = f32::INFINITY;
    for bad in [
        bad_health,
        bad_oxygen,
        bad_hunger,
        bad_phase,
        bad_weather,
        bad_season,
        bad_armor,
        bad_position,
        bad_yaw,
    ] {
        assert!(
            bad.validate().is_err(),
            "accepted out-of-range player state"
        );
    }

    // An inactive mining block must be entirely empty, and an active one must
    // carry progress strictly below the requirement.
    let mut dirty_inactive = active.clone();
    dirty_inactive.mining_active = false;
    dirty_inactive.mining_target = protocol::BlockPos { x: 1, y: 0, z: 0 };
    assert!(dirty_inactive.validate().is_err());
    let mut dirty_progress = active.clone();
    dirty_progress.mining_progress_ticks = 0;
    assert!(dirty_progress.validate().is_err());
    let mut finished_progress = active.clone();
    finished_progress.mining_progress_ticks = 15;
    assert!(finished_progress.validate().is_err());

    let payload = active.encode().expect("encode active");
    for length in 0..payload.len() {
        assert!(
            protocol::PlayerState::decode(&payload[..length]).is_err(),
            "accepted truncated player state at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::PlayerState::decode(&padded),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    // An out-of-range weather byte is rejected by the same validation the Go
    // decoder applies after the last field.
    let mut bad_weather_payload = payload.clone();
    bad_weather_payload[88] = 3;
    assert!(protocol::PlayerState::decode(&bad_weather_payload).is_err());
}

#[test]
fn companion_spawn_round_trip_preserves_golden_bytes() {
    let spawn = protocol::CompanionSpawn::new(
        protocol::CompanionId::try_from_bytes([
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ])
        .expect("companion id"),
        "Mira".to_owned(),
        0x0102_0304_0506_0708,
        domain::Dimension::OVERWORLD,
        [2.5, 1.0, -3.25],
        1.25,
        -0.5,
    )
    .expect("spawn");
    let payload = spawn.encode().expect("encode spawn");
    assert_eq!(protocol::CompanionSpawn::PACKET_ID, 17);
    // 16 ID + (1 length prefix + 4 name) + 8 tick + 4 dimension + 12 position
    // + 4 yaw + 4 pitch.
    assert_eq!(payload.len(), 53);
    assert_eq!(&payload[..16], &spawn.companion_id().bytes());
    assert_eq!(payload[16], 4);
    assert_eq!(&payload[17..21], b"Mira");
    assert_eq!(&payload[21..29], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(&payload[29..33], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[33..37], &[0x00, 0x00, 0x20, 0x40]);
    assert_eq!(&payload[37..41], &[0x00, 0x00, 0x80, 0x3f]);
    assert_eq!(&payload[41..45], &[0x00, 0x00, 0x50, 0xc0]);
    assert_eq!(&payload[45..49], &[0x00, 0x00, 0xa0, 0x3f]);
    assert_eq!(&payload[49..53], &[0x00, 0x00, 0x00, 0xbf]);
    assert_eq!(
        protocol::CompanionSpawn::decode(&payload).expect("decode"),
        spawn
    );
}

#[test]
fn companion_spawn_rejects_invalid_identity_name_and_pose() {
    let spawn = protocol::CompanionSpawn::new(
        protocol::CompanionId::try_from_bytes([
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ])
        .expect("companion id"),
        "Mira".to_owned(),
        1,
        domain::Dimension::OVERWORLD,
        [1.0, 2.0, 3.0],
        0.0,
        0.0,
    )
    .expect("spawn");

    let mut foreign = spawn.clone();
    foreign.dimension = domain::Dimension::DEPTHS;
    let mut bad_name = spawn.clone();
    bad_name.name = "has space".to_owned();
    let mut padded_name = spawn.clone();
    padded_name.name = " padded".to_owned();
    let mut long_name = spawn.clone();
    long_name.name = "x".repeat(33);
    let mut bad_pose = spawn.clone();
    bad_pose.position = [f32::NAN, 0.0, 0.0];
    let mut bad_pitch = spawn.clone();
    bad_pitch.pitch = 1.6;
    for bad in [
        foreign,
        bad_name,
        padded_name,
        long_name,
        bad_pose,
        bad_pitch,
    ] {
        assert!(
            bad.validate().is_err(),
            "accepted invalid companion spawn field"
        );
    }
    assert!(
        protocol::CompanionId::try_from_bytes([0xff; 16]).is_err(),
        "accepted non-UUIDv4 companion identity"
    );

    let payload = spawn.encode().expect("encode spawn");
    for length in 0..payload.len() {
        assert!(
            protocol::CompanionSpawn::decode(&payload[..length]).is_err(),
            "accepted truncated companion spawn at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::CompanionSpawn::decode(&padded),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    // A name length prefix that overruns the remaining payload is rejected
    // before any bytes are copied.
    let mut bad_length = payload.clone();
    bad_length[16] = 200;
    assert!(protocol::CompanionSpawn::decode(&bad_length).is_err());
}

#[test]
fn companion_states_round_trip_preserves_batch_bytes() {
    let first = protocol::CompanionId::try_from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xf0,
    ])
    .expect("first companion id");
    let second = protocol::CompanionId::try_from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ])
    .expect("second companion id");
    let states = protocol::CompanionStates::new(
        0x0102_0304_0506_0708,
        vec![
            protocol::CompanionState {
                companion_id: first,
                dimension: domain::Dimension::OVERWORLD,
                position: [2.5, 1.0, -3.25],
                yaw: 1.25,
                pitch: -0.5,
                reset: true,
            },
            protocol::CompanionState {
                companion_id: second,
                dimension: domain::Dimension::OVERWORLD,
                position: [-8.5, 65.5, 12.75],
                yaw: -2.5,
                pitch: 0.0,
                reset: false,
            },
        ],
    )
    .expect("states");
    let payload = states.encode().expect("encode states");
    assert_eq!(protocol::CompanionStates::PACKET_ID, 18);
    assert_eq!(payload.len(), 8 + 1 + 2 * 41);
    assert_eq!(&payload[..8], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(payload[8], 2);
    assert_eq!(&payload[9..25], &first.bytes());
    assert_eq!(&payload[25..29], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[29..33], &[0x00, 0x00, 0x20, 0x40]);
    assert_eq!(&payload[41..45], &[0x00, 0x00, 0xa0, 0x3f]);
    assert_eq!(&payload[45..49], &[0x00, 0x00, 0x00, 0xbf]);
    assert_eq!(payload[49], 1);
    // The second record starts one fixed 41-byte stride later.
    assert_eq!(&payload[50..66], &second.bytes());
    assert_eq!(payload[90], 0);
    assert_eq!(
        protocol::CompanionStates::decode(&payload).expect("decode"),
        states
    );
}

#[test]
fn companion_states_rejects_unsorted_invalid_and_malformed_payload() {
    let first = protocol::CompanionId::try_from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xf0,
    ])
    .expect("first companion id");
    let second = protocol::CompanionId::try_from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ])
    .expect("second companion id");
    let record = protocol::CompanionState {
        companion_id: first,
        dimension: domain::Dimension::OVERWORLD,
        position: [1.0, 2.0, 3.0],
        yaw: 0.5,
        pitch: 0.0,
        reset: false,
    };

    let mut foreign = record;
    foreign.dimension = domain::Dimension::DEPTHS;
    let mut bad_pitch = record;
    bad_pitch.pitch = 1.6;
    let mut bad_position = record;
    bad_position.position = [f32::INFINITY, 0.0, 0.0];
    for bad in [foreign, bad_pitch, bad_position] {
        assert!(
            protocol::CompanionStates::new(1, vec![bad]).is_err(),
            "accepted invalid companion state record"
        );
    }
    assert!(protocol::CompanionStates::new(1, Vec::new()).is_err());
    assert!(
        protocol::CompanionStates::new(1, vec![record, record]).is_err(),
        "accepted duplicate companion state records"
    );
    assert!(
        protocol::CompanionStates::new(
            1,
            vec![
                protocol::CompanionState {
                    companion_id: second,
                    ..record
                },
                record,
            ]
        )
        .is_err(),
        "accepted descending companion state records"
    );
    // The batch ceiling is the shared companion activity limit.
    let mut full = Vec::new();
    for index in 0..protocol::MAX_COMPANION_STATES {
        full.push(protocol::CompanionState {
            companion_id: protocol::CompanionId::try_from_bytes([
                0,
                0,
                0,
                0,
                0,
                0,
                0x40 + index as u8,
                0,
                0x80 + index as u8,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ])
            .expect("companion id"),
            ..record
        });
    }
    assert!(
        protocol::CompanionStates::new(1, full).is_ok(),
        "rejected a full companion state batch"
    );

    let valid = protocol::CompanionStates::new(1, vec![record]).expect("states");
    let payload = valid.encode().expect("encode states");
    for length in 0..payload.len() {
        assert!(
            protocol::CompanionStates::decode(&payload[..length]).is_err(),
            "accepted truncated companion states at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::CompanionStates::decode(&padded),
        Err(protocol::ProtocolError::Truncated)
    );
    // A count that does not match the remaining record bytes is rejected
    // before any record is read.
    let mut mismatched = payload.clone();
    mismatched[8] = 2;
    assert_eq!(
        protocol::CompanionStates::decode(&mismatched),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut empty = payload.clone();
    empty[8] = 0;
    assert!(protocol::CompanionStates::decode(&empty).is_err());
    let mut over = payload.clone();
    over[8] = (protocol::MAX_COMPANION_STATES + 1) as u8;
    assert!(protocol::CompanionStates::decode(&over).is_err());
}

#[test]
fn item_drop_upserts_round_trip_preserves_batch_bytes() {
    let upserts = protocol::ItemDropUpserts::new(
        0x0102_0304_0506_0708,
        vec![
            protocol::ItemDrop {
                id: protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 1, 1)
                    .expect("first drop id"),
                block_index: 100,
                item: protocol::ITEM_STONE,
                count: 5,
                durability: 0,
            },
            protocol::ItemDrop {
                id: protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 2, 1)
                    .expect("second drop id"),
                block_index: 200,
                item: protocol::ITEM_COAL,
                count: 10,
                durability: 0,
            },
        ],
    )
    .expect("upserts");
    let payload = upserts.encode().expect("encode upserts");
    assert_eq!(protocol::ItemDropUpserts::PACKET_ID, 11);
    assert_eq!(payload.len(), 8 + 1 + 2 * 26);
    assert_eq!(&payload[..8], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(payload[8], 2);
    // One drop is a 17-byte identity, a u32 block index, and a 5-byte stack.
    assert_eq!(&payload[9..13], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(payload[21], 1);
    assert_eq!(&payload[22..26], &1u32.to_le_bytes());
    assert_eq!(&payload[26..30], &100u32.to_le_bytes());
    assert_eq!(&payload[30..32], &protocol::ITEM_STONE.to_le_bytes());
    assert_eq!(payload[32], 5);
    assert_eq!(&payload[33..35], &[0x00, 0x00]);
    // The second record starts one fixed 26-byte stride later.
    assert_eq!(payload[47], 2);
    assert_eq!(&payload[56..58], &protocol::ITEM_COAL.to_le_bytes());
    assert_eq!(payload[58], 10);
    assert_eq!(
        protocol::ItemDropUpserts::decode(&payload).expect("decode"),
        upserts
    );
}

#[test]
fn item_drop_upserts_rejects_invalid_records_and_malformed_payload() {
    let drop = protocol::ItemDrop {
        id: protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 1, 1).expect("drop id"),
        block_index: 100,
        item: protocol::ITEM_STONE,
        count: 5,
        durability: 0,
    };

    assert!(
        protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 32, 1).is_err(),
        "accepted a drop slot outside the fixed per-chunk array"
    );
    assert!(
        protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 1, 0).is_err(),
        "accepted a drop identity with a zero generation"
    );
    let bad_block_index = protocol::ItemDrop {
        block_index: 98304,
        ..drop
    };
    let unregistered_item = protocol::ItemDrop {
        item: protocol::ITEM_ID_MAX,
        ..drop
    };
    let zero_count = protocol::ItemDrop { count: 0, ..drop };
    let over_count = protocol::ItemDrop { count: 65, ..drop };
    let bad_durability = protocol::ItemDrop {
        item: protocol::ITEM_STONE_PICKAXE,
        durability: 200,
        ..drop
    };
    // A `DropId` is a validated newtype, so an out-of-range slot or a zero
    // generation cannot be built at all; the two rejections are asserted at
    // the identity constructor above instead of through the batch.
    for bad in [
        bad_block_index,
        unregistered_item,
        zero_count,
        over_count,
        bad_durability,
    ] {
        assert!(
            protocol::ItemDropUpserts::new(1, vec![bad]).is_err(),
            "accepted invalid item drop"
        );
    }
    assert!(protocol::ItemDropUpserts::new(1, Vec::new()).is_err());
    assert!(
        protocol::ItemDropUpserts::new(1, vec![drop, drop]).is_err(),
        "accepted duplicate item drop identities"
    );
    let later = protocol::ItemDrop {
        id: protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 2, 1).expect("drop id"),
        ..drop
    };
    assert!(
        protocol::ItemDropUpserts::new(1, vec![later, drop]).is_err(),
        "accepted descending item drop identities"
    );

    let valid = protocol::ItemDropUpserts::new(1, vec![drop]).expect("upserts");
    let payload = valid.encode().expect("encode upserts");
    for length in 0..payload.len() {
        assert!(
            protocol::ItemDropUpserts::decode(&payload[..length]).is_err(),
            "accepted truncated item drop upserts at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::ItemDropUpserts::decode(&padded),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    // A count that does not match the remaining record bytes is rejected
    // before any record is read.
    let mut mismatched = payload.clone();
    mismatched[8] = 2;
    assert_eq!(
        protocol::ItemDropUpserts::decode(&mismatched),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut empty = payload.clone();
    empty[8] = 0;
    assert!(protocol::ItemDropUpserts::decode(&empty).is_err());
    let mut over = payload.clone();
    over[8] = (protocol::MAX_ITEM_DROP_BATCH + 1) as u8;
    assert!(protocol::ItemDropUpserts::decode(&over).is_err());
}

#[test]
fn item_drop_removes_round_trip_preserves_batch_bytes() {
    let removes = protocol::ItemDropRemoves::new(
        0x0102_0304_0506_0708,
        vec![
            protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 1, 1).expect("first drop id"),
            protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 2, 7)
                .expect("second drop id"),
        ],
    )
    .expect("removes");
    let payload = removes.encode().expect("encode removes");
    assert_eq!(protocol::ItemDropRemoves::PACKET_ID, 12);
    assert_eq!(payload.len(), 8 + 1 + 2 * 17);
    assert_eq!(&payload[..8], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(payload[8], 2);
    assert_eq!(&payload[9..13], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(payload[21], 1);
    assert_eq!(&payload[22..26], &1u32.to_le_bytes());
    // The second identity starts one fixed 17-byte stride later.
    assert_eq!(payload[38], 2);
    assert_eq!(&payload[39..43], &7u32.to_le_bytes());
    assert_eq!(
        protocol::ItemDropRemoves::decode(&payload).expect("decode"),
        removes
    );
}

#[test]
fn item_drop_removes_rejects_invalid_ids_and_malformed_payload() {
    let first =
        protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 1, 1).expect("first drop id");
    let second =
        protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 2, 1).expect("second drop id");

    assert!(protocol::ItemDropRemoves::new(1, Vec::new()).is_err());
    assert!(
        protocol::ItemDropRemoves::new(1, vec![first, first]).is_err(),
        "accepted duplicate drop identities"
    );
    assert!(
        protocol::ItemDropRemoves::new(1, vec![second, first]).is_err(),
        "accepted descending drop identities"
    );
    // The same identity space as the upsert batch, so the slot and generation
    // rules are enforced by `DropId` itself.
    assert!(
        protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 32, 1).is_err(),
        "accepted a drop slot outside the fixed per-chunk array"
    );

    let valid = protocol::ItemDropRemoves::new(1, vec![first]).expect("removes");
    let payload = valid.encode().expect("encode removes");
    for length in 0..payload.len() {
        assert!(
            protocol::ItemDropRemoves::decode(&payload[..length]).is_err(),
            "accepted truncated item drop removes at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::ItemDropRemoves::decode(&padded),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let mut mismatched = payload.clone();
    mismatched[8] = 2;
    assert_eq!(
        protocol::ItemDropRemoves::decode(&mismatched),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut empty = payload.clone();
    empty[8] = 0;
    assert!(protocol::ItemDropRemoves::decode(&empty).is_err());
    let mut over = payload.clone();
    over[8] = (protocol::MAX_ITEM_DROP_BATCH + 1) as u8;
    assert!(protocol::ItemDropRemoves::decode(&over).is_err());
}

#[test]
fn remote_player_spawn_round_trip_preserves_golden_bytes() {
    let spawn = protocol::RemotePlayerSpawn::new(
        protocol::PlayerId::try_from_bytes([
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ])
        .expect("player id"),
        "陈".to_owned(),
        1,
        domain::Dimension::OVERWORLD,
        [1.0, 2.0, 3.0],
        4.0,
        -5.0,
    )
    .expect("spawn");
    let payload = spawn.encode().expect("encode spawn");
    assert_eq!(protocol::RemotePlayerSpawn::PACKET_ID, 7);
    // 16 identity + (1 length prefix + 3 name bytes) + 8 tick + 4 dimension
    // + 12 position + 4 yaw + 4 pitch.
    assert_eq!(payload.len(), 52);
    assert_eq!(
        &payload[..16],
        &[
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ]
    );
    assert_eq!(payload[16], 3);
    assert_eq!(&payload[17..20], &[0xe9, 0x99, 0x88]);
    assert_eq!(&payload[20..28], &1u64.to_le_bytes());
    assert_eq!(&payload[28..32], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[32..36], &1.0f32.to_bits().to_le_bytes());
    assert_eq!(&payload[36..40], &2.0f32.to_bits().to_le_bytes());
    assert_eq!(&payload[40..44], &3.0f32.to_bits().to_le_bytes());
    assert_eq!(&payload[44..48], &4.0f32.to_bits().to_le_bytes());
    assert_eq!(&payload[48..52], &(-5.0f32).to_bits().to_le_bytes());
    assert_eq!(
        protocol::RemotePlayerSpawn::decode(&payload).expect("decode"),
        spawn
    );
    // Remote players, unlike companions and mobs, may appear in the depths.
    let depths = protocol::RemotePlayerSpawn::new(
        spawn.player_id(),
        "陈".to_owned(),
        1,
        domain::Dimension::DEPTHS,
        [1.0, 2.0, 3.0],
        4.0,
        -5.0,
    )
    .expect("depths spawn");
    assert_eq!(
        protocol::RemotePlayerSpawn::decode(&depths.encode().expect("encode depths"))
            .expect("decode"),
        depths
    );
}

#[test]
fn remote_player_spawn_rejects_invalid_identity_name_and_pose() {
    let spawn = protocol::RemotePlayerSpawn::new(
        protocol::PlayerId::try_from_bytes([
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ])
        .expect("player id"),
        "陈".to_owned(),
        1,
        domain::Dimension::OVERWORLD,
        [1.0, 2.0, 3.0],
        4.0,
        -5.0,
    )
    .expect("spawn");

    let mut padded_name = spawn.clone();
    padded_name.display_name = " 陈".to_owned();
    let mut long_name = spawn.clone();
    long_name.display_name = "x".repeat(33);
    let mut control_name = spawn.clone();
    control_name.display_name = "a\u{0}b".to_owned();
    let mut empty_name = spawn.clone();
    empty_name.display_name = String::new();
    let mut bad_position = spawn.clone();
    bad_position.position = [f32::NAN, 0.0, 0.0];
    let mut bad_yaw = spawn.clone();
    bad_yaw.yaw = f32::INFINITY;
    let mut bad_pitch = spawn.clone();
    bad_pitch.pitch = f32::NEG_INFINITY;
    for bad in [
        padded_name,
        long_name,
        control_name,
        empty_name,
        bad_position,
        bad_yaw,
        bad_pitch,
    ] {
        assert!(
            bad.validate().is_err(),
            "accepted invalid remote player spawn field"
        );
    }
    assert!(
        protocol::PlayerId::try_from_bytes([0xff; 16]).is_err(),
        "accepted non-UUIDv4 player identity"
    );

    let payload = spawn.encode().expect("encode spawn");
    for length in 0..payload.len() {
        assert!(
            protocol::RemotePlayerSpawn::decode(&payload[..length]).is_err(),
            "accepted truncated remote player spawn at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::RemotePlayerSpawn::decode(&padded),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    // A name length prefix that overruns the remaining payload is rejected
    // before any bytes are copied.
    let mut bad_length = payload.clone();
    bad_length[16] = 200;
    assert!(protocol::RemotePlayerSpawn::decode(&bad_length).is_err());
}

#[test]
fn remote_player_states_round_trip_preserves_golden_bytes() {
    let states = protocol::RemotePlayerStates::new(
        2,
        vec![protocol::RemotePlayerState {
            player_id: protocol::PlayerId::try_from_bytes([
                0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
                0xee, 0xff,
            ])
            .expect("player id"),
            dimension: domain::Dimension::OVERWORLD,
            position: [1.0, 2.0, 3.0],
            yaw: 4.0,
            pitch: -5.0,
            reset: true,
        }],
    )
    .expect("states");
    let payload = states.encode().expect("encode states");
    assert_eq!(protocol::RemotePlayerStates::PACKET_ID, 9);
    assert_eq!(payload.len(), 8 + 1 + 41);
    assert_eq!(&payload[..8], &2u64.to_le_bytes());
    assert_eq!(payload[8], 1);
    assert_eq!(
        &payload[9..25],
        &[
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ]
    );
    assert_eq!(&payload[25..29], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[29..33], &1.0f32.to_bits().to_le_bytes());
    assert_eq!(&payload[41..45], &4.0f32.to_bits().to_le_bytes());
    assert_eq!(&payload[45..49], &(-5.0f32).to_bits().to_le_bytes());
    assert_eq!(payload[49], 1);
    assert_eq!(
        protocol::RemotePlayerStates::decode(&payload).expect("decode"),
        states
    );
    // The depths are a legal dimension for a peer session, as for its spawn.
    let depths = protocol::RemotePlayerStates::new(
        2,
        vec![protocol::RemotePlayerState {
            dimension: domain::Dimension::DEPTHS,
            ..states.players[0]
        }],
    )
    .expect("depths states");
    assert_eq!(
        protocol::RemotePlayerStates::decode(&depths.encode().expect("encode depths"))
            .expect("decode"),
        depths
    );
}

#[test]
fn remote_player_states_rejects_unsorted_invalid_and_malformed_payload() {
    let first = protocol::PlayerId::try_from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xf0,
    ])
    .expect("first player id");
    let second = protocol::PlayerId::try_from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ])
    .expect("second player id");
    let record = protocol::RemotePlayerState {
        player_id: first,
        dimension: domain::Dimension::OVERWORLD,
        position: [1.0, 2.0, 3.0],
        yaw: 4.0,
        pitch: -5.0,
        reset: false,
    };

    let mut bad_position = record;
    bad_position.position = [f32::NAN, 0.0, 0.0];
    let mut bad_yaw = record;
    bad_yaw.yaw = f32::INFINITY;
    for bad in [bad_position, bad_yaw] {
        assert!(
            protocol::RemotePlayerStates::new(1, vec![bad]).is_err(),
            "accepted invalid remote player state record"
        );
    }
    assert!(protocol::RemotePlayerStates::new(1, Vec::new()).is_err());
    assert!(
        protocol::RemotePlayerStates::new(1, vec![record, record]).is_err(),
        "accepted duplicate remote player state records"
    );
    assert!(
        protocol::RemotePlayerStates::new(
            1,
            vec![
                protocol::RemotePlayerState {
                    player_id: second,
                    ..record
                },
                record,
            ]
        )
        .is_err(),
        "accepted descending remote player state records"
    );
    // The batch ceiling is the fixed peer-session budget, not the companion
    // activity limit.
    let full: Vec<_> = (0..protocol::MAX_REMOTE_PLAYER_STATES)
        .map(|index| protocol::RemotePlayerState {
            player_id: protocol::PlayerId::try_from_bytes([
                0,
                0,
                0,
                0,
                0,
                0,
                0x40 + index as u8,
                0,
                0x80 + index as u8,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ])
            .expect("player id"),
            ..record
        })
        .collect();
    assert!(
        protocol::RemotePlayerStates::new(1, full).is_ok(),
        "rejected a full remote player state batch"
    );

    let valid = protocol::RemotePlayerStates::new(1, vec![record]).expect("states");
    let payload = valid.encode().expect("encode states");
    for length in 0..payload.len() {
        assert!(
            protocol::RemotePlayerStates::decode(&payload[..length]).is_err(),
            "accepted truncated remote player states at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::RemotePlayerStates::decode(&padded),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    let mut mismatched = payload.clone();
    mismatched[8] = 2;
    assert_eq!(
        protocol::RemotePlayerStates::decode(&mismatched),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut empty = payload.clone();
    empty[8] = 0;
    assert!(protocol::RemotePlayerStates::decode(&empty).is_err());
    let mut over = payload.clone();
    over[8] = (protocol::MAX_REMOTE_PLAYER_STATES + 1) as u8;
    assert!(protocol::RemotePlayerStates::decode(&over).is_err());
    // A payload above the fixed wire ceiling is rejected before any record is
    // read, which is the pre-allocation guard the Go decoder applies.
    let oversized = vec![0u8; protocol::REMOTE_PLAYER_STATES_MAX_WIRE_BYTES + 1];
    assert_eq!(
        protocol::RemotePlayerStates::decode(&oversized),
        Err(protocol::ProtocolError::FrameTooLarge)
    );
}

#[test]
fn passive_spawn_round_trip_preserves_batch_bytes() {
    let spawn = protocol::PassiveSpawn::new(
        0x0102_0304_0506_0708,
        vec![
            protocol::PassiveSpawnRecord {
                id: passive_id(7),
                dimension: domain::Dimension::OVERWORLD,
                position: [2.5, 1.0, -3.25],
                yaw: 1.25,
                health: 14,
            },
            protocol::PassiveSpawnRecord {
                id: passive_id(9),
                dimension: domain::Dimension::OVERWORLD,
                position: [-8.5, 65.5, 12.75],
                yaw: -2.5,
                health: 20,
            },
        ],
    )
    .expect("spawn");
    let payload = spawn.encode().expect("encode");
    assert_eq!(protocol::PassiveSpawn::PACKET_ID, 26);
    assert_eq!(payload.len(), 8 + 1 + 2 * 29);
    assert_eq!(&payload[..8], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(payload[8], 2);
    assert_eq!(&payload[9..17], &[0x07, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&payload[17..21], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[21..25], &[0x00, 0x00, 0x20, 0x40]);
    assert_eq!(&payload[33..37], &[0x00, 0x00, 0xa0, 0x3f]);
    assert_eq!(payload[37], 14);
    // The second record starts one fixed 29-byte stride later.
    assert_eq!(&payload[38..46], &[0x09, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(payload[66], 20);
    assert_eq!(
        protocol::PassiveSpawn::decode(&payload).expect("decode"),
        spawn
    );
}

#[test]
fn passive_spawn_rejects_invalid_records_and_malformed_payload() {
    let record = protocol::PassiveSpawnRecord {
        id: passive_id(7),
        dimension: domain::Dimension::OVERWORLD,
        position: [1.0, 2.0, 3.0],
        yaw: 0.5,
        health: 10,
    };

    let mut foreign = record;
    foreign.dimension = domain::Dimension::DEPTHS;
    let mut bad_health = record;
    bad_health.health = 0;
    let mut over_health = record;
    over_health.health = 21;
    let mut bad_yaw = record;
    bad_yaw.yaw = f32::NAN;
    for bad in [foreign, bad_health, over_health, bad_yaw] {
        assert!(
            protocol::PassiveSpawn::new(1, vec![bad]).is_err(),
            "accepted invalid passive spawn record"
        );
    }
    assert!(protocol::PassiveSpawn::new(1, vec![record, record]).is_err());
    assert!(protocol::PassiveSpawn::new(1, Vec::new()).is_err());
    // The protocol ceiling is the record budget, not the smaller live capacity
    // the authority converges on.
    let full: Vec<_> = (1..=protocol::MAX_PASSIVE_SPAWN_RECORDS as u64)
        .map(|id| protocol::PassiveSpawnRecord {
            id: passive_id(id),
            ..record
        })
        .collect();
    assert!(
        protocol::PassiveSpawn::new(1, full).is_ok(),
        "rejected a full passive spawn batch"
    );
    // A zero identity is refused where the identity is read, because the
    // checked domain `PassiveId` has no zero form to construct.
    let mut zero_id = vec![0, 0, 0, 0, 0, 0, 0, 0, 0x01];
    zero_id.extend_from_slice(&[0u8; 29]);
    assert_eq!(
        protocol::PassiveSpawn::decode(&zero_id),
        Err(protocol::ProtocolError::InvalidIdentity)
    );

    let valid = protocol::PassiveSpawn::new(1, vec![record]).expect("spawn");
    let payload = valid.encode().expect("encode");
    for length in 0..payload.len() {
        assert!(
            protocol::PassiveSpawn::decode(&payload[..length]).is_err(),
            "accepted truncated passive spawn at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::PassiveSpawn::decode(&padded),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut mismatched = payload.clone();
    mismatched[8] = 2;
    assert_eq!(
        protocol::PassiveSpawn::decode(&mismatched),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut empty = payload.clone();
    empty[8] = 0;
    assert!(protocol::PassiveSpawn::decode(&empty).is_err());
    let mut over = payload.clone();
    over[8] = protocol::MAX_PASSIVE_SPAWN_RECORDS + 1;
    assert!(protocol::PassiveSpawn::decode(&over).is_err());
}

#[test]
fn passive_state_round_trip_preserves_batch_bytes() {
    let state = protocol::PassiveState::new(
        0x0102_0304_0506_0708,
        vec![
            protocol::PassiveStateRecord {
                id: passive_id(7),
                position: [2.5, 1.0, -3.25],
                velocity: [0.5, -1.25, 0.0],
                yaw: 1.25,
                health: 13,
                grazing: 1,
            },
            protocol::PassiveStateRecord {
                id: passive_id(9),
                position: [-8.5, 65.5, 12.75],
                velocity: [0.0, 0.0, 0.0],
                yaw: -2.5,
                health: 20,
                grazing: 0,
            },
        ],
    )
    .expect("state");
    let payload = state.encode().expect("encode");
    assert_eq!(protocol::PassiveState::PACKET_ID, 27);
    assert_eq!(payload.len(), 8 + 1 + 2 * 38);
    assert_eq!(&payload[..8], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(payload[8], 2);
    assert_eq!(&payload[9..17], &[0x07, 0, 0, 0, 0, 0, 0, 0]);
    // Position is 2.5, 1.0, -3.25 and velocity 0.5, -1.25, 0.0 in that order.
    assert_eq!(&payload[17..21], &[0x00, 0x00, 0x20, 0x40]);
    assert_eq!(&payload[21..25], &[0x00, 0x00, 0x80, 0x3f]);
    assert_eq!(&payload[25..29], &[0x00, 0x00, 0x50, 0xc0]);
    assert_eq!(&payload[29..33], &[0x00, 0x00, 0x00, 0x3f]);
    assert_eq!(&payload[33..37], &[0x00, 0x00, 0xa0, 0xbf]);
    assert_eq!(&payload[37..41], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[41..45], &[0x00, 0x00, 0xa0, 0x3f]);
    assert_eq!(payload[45], 13);
    assert_eq!(payload[46], 1);
    // The second record starts one fixed 38-byte stride later.
    assert_eq!(&payload[47..55], &[0x09, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(payload[83], 20);
    assert_eq!(payload[84], 0);
    assert_eq!(
        protocol::PassiveState::decode(&payload).expect("decode"),
        state
    );
}

#[test]
fn passive_state_rejects_invalid_records_and_malformed_payload() {
    let record = protocol::PassiveStateRecord {
        id: passive_id(7),
        position: [1.0, 2.0, 3.0],
        velocity: [0.0, 0.0, 0.0],
        yaw: 0.5,
        health: 10,
        grazing: 0,
    };

    let mut bad_velocity = record;
    bad_velocity.velocity = [f32::INFINITY, 0.0, 0.0];
    let mut bad_health = record;
    bad_health.health = 0;
    let mut over_health = record;
    over_health.health = 21;
    let mut bad_grazing = record;
    bad_grazing.grazing = 2;
    for bad in [bad_velocity, bad_health, over_health, bad_grazing] {
        assert!(
            protocol::PassiveState::new(1, vec![bad]).is_err(),
            "accepted invalid passive state record"
        );
    }
    assert!(protocol::PassiveState::new(1, vec![record, record]).is_err());
    assert!(protocol::PassiveState::new(1, Vec::new()).is_err());
    // A zero identity is refused where the identity is read, because the
    // checked domain `PassiveId` has no zero form to construct.
    let mut zero_id = vec![0, 0, 0, 0, 0, 0, 0, 0, 0x01];
    zero_id.extend_from_slice(&[0u8; 38]);
    assert_eq!(
        protocol::PassiveState::decode(&zero_id),
        Err(protocol::ProtocolError::InvalidIdentity)
    );

    let valid = protocol::PassiveState::new(1, vec![record]).expect("state");
    let payload = valid.encode().expect("encode");
    for length in 0..payload.len() {
        assert!(
            protocol::PassiveState::decode(&payload[..length]).is_err(),
            "accepted truncated passive state at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::PassiveState::decode(&padded),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut mismatched = payload.clone();
    mismatched[8] = 2;
    assert_eq!(
        protocol::PassiveState::decode(&mismatched),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut empty = payload.clone();
    empty[8] = 0;
    assert!(protocol::PassiveState::decode(&empty).is_err());
    let mut over = payload.clone();
    over[8] = protocol::MAX_PASSIVE_RECORDS + 1;
    assert!(protocol::PassiveState::decode(&over).is_err());
    // A grazing byte outside 0/1 is a range violation the Go decoder reports
    // after the last field, not a silently accepted boolean.
    let mut bad_grazing_payload = payload.clone();
    bad_grazing_payload[46] = 2;
    assert!(protocol::PassiveState::decode(&bad_grazing_payload).is_err());
}

#[test]
fn projectile_spawn_round_trip_preserves_batch_bytes() {
    let spawn = protocol::ProjectileSpawn::new(
        0x0102_0304_0506_0708,
        vec![
            protocol::ProjectileSpawnRecord {
                id: projectile_id(7),
                kind: protocol::PROJECTILE_KIND_ARROW,
                dimension: domain::Dimension::OVERWORLD,
                position: [2.5, 1.0, -3.25],
                velocity: [0.5, -1.25, 0.0],
            },
            protocol::ProjectileSpawnRecord {
                id: projectile_id(9),
                kind: protocol::PROJECTILE_KIND_SHARD,
                dimension: domain::Dimension::DEPTHS,
                position: [-8.5, 65.5, 12.75],
                velocity: [1.0, 2.0, 3.0],
            },
        ],
    )
    .expect("spawn");
    let payload = spawn.encode().expect("encode");
    assert_eq!(protocol::ProjectileSpawn::PACKET_ID, 29);
    assert_eq!(payload.len(), 8 + 1 + 2 * 37);
    assert_eq!(&payload[..8], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(payload[8], 2);
    assert_eq!(&payload[9..17], &[0x07, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(payload[17], protocol::PROJECTILE_KIND_ARROW);
    assert_eq!(&payload[18..22], &[0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&payload[22..26], &[0x00, 0x00, 0x20, 0x40]);
    assert_eq!(&payload[34..38], &[0x00, 0x00, 0x00, 0x3f]);
    // The second record starts one fixed 37-byte stride later.
    assert_eq!(&payload[46..54], &[0x09, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(payload[54], protocol::PROJECTILE_KIND_SHARD);
    assert_eq!(&payload[55..59], &[0x01, 0x00, 0x00, 0x00]);
    assert_eq!(
        protocol::ProjectileSpawn::decode(&payload).expect("decode"),
        spawn
    );
}

#[test]
fn projectile_spawn_rejects_invalid_records_and_malformed_payload() {
    let record = protocol::ProjectileSpawnRecord {
        id: projectile_id(7),
        kind: protocol::PROJECTILE_KIND_SHARD,
        dimension: domain::Dimension::OVERWORLD,
        position: [1.0, 2.0, 3.0],
        velocity: [0.5, 0.0, 0.0],
    };

    let mut bad_kind = record;
    bad_kind.kind = 2;
    let mut bad_velocity = record;
    bad_velocity.velocity = [f32::NAN, 0.0, 0.0];
    for bad in [bad_kind, bad_velocity] {
        assert!(
            protocol::ProjectileSpawn::new(1, vec![bad]).is_err(),
            "accepted invalid projectile spawn record"
        );
    }
    assert!(protocol::ProjectileSpawn::new(1, vec![record, record]).is_err());
    assert!(protocol::ProjectileSpawn::new(1, Vec::new()).is_err());
    // A projectile is a peer-reachable entity, so the depths are a legal
    // dimension here even though mob spawns are overworld-only.
    let depths = protocol::ProjectileSpawnRecord {
        dimension: domain::Dimension::DEPTHS,
        ..record
    };
    assert!(protocol::ProjectileSpawn::new(1, vec![depths]).is_ok());

    let valid = protocol::ProjectileSpawn::new(1, vec![record]).expect("spawn");
    let payload = valid.encode().expect("encode");
    // A zero identity is refused where the identity is read, because the
    // checked domain `ProjectileId` has no zero form to construct.
    let mut zero_id = payload[..9].to_vec();
    zero_id.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
    zero_id.extend_from_slice(&payload[17..]);
    assert_eq!(
        protocol::ProjectileSpawn::decode(&zero_id),
        Err(protocol::ProtocolError::InvalidIdentity)
    );
    for length in 0..payload.len() {
        assert!(
            protocol::ProjectileSpawn::decode(&payload[..length]).is_err(),
            "accepted truncated projectile spawn at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::ProjectileSpawn::decode(&padded),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut mismatched = payload.clone();
    mismatched[8] = 2;
    assert_eq!(
        protocol::ProjectileSpawn::decode(&mismatched),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut empty = payload.clone();
    empty[8] = 0;
    assert!(protocol::ProjectileSpawn::decode(&empty).is_err());
    let mut over = payload.clone();
    over[8] = protocol::MAX_PROJECTILE_RECORDS + 1;
    assert!(protocol::ProjectileSpawn::decode(&over).is_err());
}

#[test]
fn projectile_state_round_trip_preserves_batch_bytes() {
    let state = protocol::ProjectileState::new(
        0x0102_0304_0506_0708,
        vec![
            protocol::ProjectileStateRecord {
                id: projectile_id(7),
                position: [2.5, 1.0, -3.25],
            },
            protocol::ProjectileStateRecord {
                id: projectile_id(9),
                position: [-8.5, 65.5, 12.75],
            },
        ],
    )
    .expect("state");
    let payload = state.encode().expect("encode");
    assert_eq!(protocol::ProjectileState::PACKET_ID, 30);
    assert_eq!(payload.len(), 8 + 1 + 2 * 20);
    assert_eq!(&payload[..8], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(payload[8], 2);
    assert_eq!(&payload[9..17], &[0x07, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&payload[17..21], &[0x00, 0x00, 0x20, 0x40]);
    assert_eq!(&payload[21..25], &[0x00, 0x00, 0x80, 0x3f]);
    assert_eq!(&payload[25..29], &[0x00, 0x00, 0x50, 0xc0]);
    // The second record starts one fixed 20-byte stride later.
    assert_eq!(&payload[29..37], &[0x09, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        protocol::ProjectileState::decode(&payload).expect("decode"),
        state
    );
}

#[test]
fn projectile_state_rejects_invalid_records_and_malformed_payload() {
    let record = protocol::ProjectileStateRecord {
        id: projectile_id(7),
        position: [1.0, 2.0, 3.0],
    };

    let mut bad_position = record;
    bad_position.position = [f32::INFINITY, 0.0, 0.0];
    assert!(
        protocol::ProjectileState::new(1, vec![bad_position]).is_err(),
        "accepted invalid projectile state record"
    );
    assert!(protocol::ProjectileState::new(1, vec![record, record]).is_err());
    assert!(protocol::ProjectileState::new(1, Vec::new()).is_err());

    let valid = protocol::ProjectileState::new(1, vec![record]).expect("state");
    let payload = valid.encode().expect("encode");
    // A zero identity is refused where the identity is read, because the
    // checked domain `ProjectileId` has no zero form to construct.
    let mut zero_id = payload[..9].to_vec();
    zero_id.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
    zero_id.extend_from_slice(&payload[17..]);
    assert_eq!(
        protocol::ProjectileState::decode(&zero_id),
        Err(protocol::ProtocolError::InvalidIdentity)
    );
    for length in 0..payload.len() {
        assert!(
            protocol::ProjectileState::decode(&payload[..length]).is_err(),
            "accepted truncated projectile state at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::ProjectileState::decode(&padded),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut mismatched = payload.clone();
    mismatched[8] = 2;
    assert_eq!(
        protocol::ProjectileState::decode(&mismatched),
        Err(protocol::ProtocolError::Truncated)
    );
    let mut empty = payload.clone();
    empty[8] = 0;
    assert!(protocol::ProjectileState::decode(&empty).is_err());
    let mut over = payload.clone();
    over[8] = protocol::MAX_PROJECTILE_RECORDS + 1;
    assert!(protocol::ProjectileState::decode(&over).is_err());
}

#[test]
fn chat_event_round_trip_preserves_golden_bytes() {
    let accepted = protocol::ChatEvent::new(protocol::ChatEvent {
        event_id: 0x0102_0304_0506_0708,
        player_id: protocol::PlayerId::try_from_bytes([
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ])
        .expect("player id"),
        player_name: "陈".to_owned(),
        companion_id: [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xfe,
        ],
        companion_name: "Mira".to_owned(),
        kind: protocol::CHAT_EVENT_ACCEPTED,
        reject_reason: protocol::CHAT_REJECT_NONE,
        command: "follow me".to_owned(),
        speech: String::new(),
    })
    .expect("accepted chat event");
    let payload = accepted.encode().expect("accepted chat event encodes");
    assert_eq!(protocol::ChatEvent::PACKET_ID, 16);
    // 8 event ID + 16 player ID + (1 + 3 name) + 16 companion ID
    // + (1 + 4 name) + 1 kind + 1 reason + (1 + 9 command).
    assert_eq!(payload.len(), 61);
    assert_eq!(&payload[..8], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(&payload[8..24], &accepted.player_id.bytes());
    assert_eq!(payload[24], 3);
    assert_eq!(&payload[25..28], &[0xe9, 0x99, 0x88]);
    assert_eq!(&payload[28..44], &accepted.companion_id);
    assert_eq!(payload[44], 4);
    assert_eq!(&payload[45..49], b"Mira");
    assert_eq!(payload[49], protocol::CHAT_EVENT_ACCEPTED);
    assert_eq!(payload[50], protocol::CHAT_REJECT_NONE);
    assert_eq!(payload[51], 9);
    assert_eq!(&payload[52..61], b"follow me");
    assert_eq!(
        protocol::ChatEvent::decode(&payload).expect("decode"),
        accepted
    );

    // A companion speech event reuses the same text slot with a tighter bound,
    // and must not restate the player command.
    let speech = protocol::ChatEvent::new(protocol::ChatEvent {
        kind: protocol::CHAT_EVENT_COMPANION_SPEECH,
        command: String::new(),
        speech: "hello there".to_owned(),
        ..accepted.clone()
    })
    .expect("speech chat event");
    let payload = speech.encode().expect("speech chat event encodes");
    assert_eq!(payload.len(), 63);
    assert_eq!(payload[49], protocol::CHAT_EVENT_COMPANION_SPEECH);
    assert_eq!(payload[51], 11);
    assert_eq!(&payload[52..63], b"hello there");
    assert_eq!(
        protocol::ChatEvent::decode(&payload).expect("decode"),
        speech
    );

    // A rejection that never addressed a companion carries the absent identity
    // and no text at all, which is why the identity needs an absent form.
    let unaddressed = protocol::ChatEvent::new(protocol::ChatEvent {
        companion_id: [0u8; 16],
        companion_name: String::new(),
        kind: protocol::CHAT_EVENT_REJECTED,
        reject_reason: protocol::CHAT_REJECT_INVALID_FORMAT,
        command: String::new(),
        speech: String::new(),
        ..accepted.clone()
    })
    .expect("unaddressed chat event");
    let payload = unaddressed
        .encode()
        .expect("unaddressed chat event encodes");
    assert_eq!(payload.len(), 48);
    assert_eq!(&payload[28..44], &[0u8; 16]);
    assert_eq!(payload[44], 0);
    assert_eq!(payload[45], protocol::CHAT_EVENT_REJECTED);
    assert_eq!(payload[46], protocol::CHAT_REJECT_INVALID_FORMAT);
    assert_eq!(payload[47], 0);
    assert_eq!(
        protocol::ChatEvent::decode(&payload).expect("decode"),
        unaddressed
    );
}

#[test]
fn chat_event_rejects_invalid_kind_combinations_and_malformed_payload() {
    let base = protocol::ChatEvent {
        event_id: 0x0102_0304_0506_0708,
        player_id: protocol::PlayerId::try_from_bytes([
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ])
        .expect("player id"),
        player_name: "陈".to_owned(),
        companion_id: [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xfe,
        ],
        companion_name: "Mira".to_owned(),
        kind: protocol::CHAT_EVENT_ACCEPTED,
        reject_reason: protocol::CHAT_REJECT_NONE,
        command: "follow me".to_owned(),
        speech: String::new(),
    };

    let mut zero_event_id = base.clone();
    zero_event_id.event_id = 0;
    let mut padded_player_name = base.clone();
    padded_player_name.player_name = " 陈".to_owned();
    let mut unknown_kind = base.clone();
    unknown_kind.kind = 10;
    let mut zero_kind = base.clone();
    zero_kind.kind = 0;
    let mut accepted_with_reason = base.clone();
    accepted_with_reason.reject_reason = protocol::CHAT_REJECT_QUEUE_FULL;
    let mut accepted_with_speech = base.clone();
    accepted_with_speech.speech = "hello".to_owned();
    let mut spaced_companion_name = base.clone();
    spaced_companion_name.companion_name = "has space".to_owned();
    let mut blank_command = base.clone();
    blank_command.command = String::new();
    let mut padded_command = base.clone();
    padded_command.command = " follow me".to_owned();
    let mut control_command = base.clone();
    control_command.command = "follow\u{0} me".to_owned();
    for bad in [
        zero_event_id,
        padded_player_name,
        unknown_kind,
        zero_kind,
        accepted_with_reason,
        accepted_with_speech,
        spaced_companion_name,
        blank_command,
        padded_command,
        control_command,
    ] {
        assert!(
            bad.validate().is_err(),
            "accepted invalid accepted chat event"
        );
    }

    // A format rejection must not leak a companion identity or the command.
    let mut leaking_format = base.clone();
    leaking_format.kind = protocol::CHAT_EVENT_REJECTED;
    leaking_format.reject_reason = protocol::CHAT_REJECT_INVALID_FORMAT;
    leaking_format.companion_name = String::new();
    leaking_format.command = String::new();
    assert!(
        leaking_format.validate().is_err(),
        "accepted a format rejection that keeps a companion identity"
    );
    let clean_format = protocol::ChatEvent {
        companion_id: [0u8; 16],
        kind: protocol::CHAT_EVENT_REJECTED,
        reject_reason: protocol::CHAT_REJECT_INVALID_FORMAT,
        companion_name: String::new(),
        command: String::new(),
        ..base.clone()
    };
    assert!(clean_format.validate().is_ok());
    // Reason 3 is reserved and unassigned.
    let mut reserved_reason = clean_format.clone();
    reserved_reason.reject_reason = 3;
    assert!(reserved_reason.validate().is_err());

    // A queue-full rejection must carry the full companion identity.
    let mut anonymous_queue_full = base.clone();
    anonymous_queue_full.kind = protocol::CHAT_EVENT_REJECTED;
    anonymous_queue_full.reject_reason = protocol::CHAT_REJECT_QUEUE_FULL;
    anonymous_queue_full.companion_id = [0u8; 16];
    assert!(anonymous_queue_full.validate().is_err());

    // Task events restate the command and keep the reason slot empty.
    let mut task_with_reason = base.clone();
    task_with_reason.kind = protocol::CHAT_EVENT_TASK_STARTED;
    task_with_reason.reject_reason = protocol::CHAT_REJECT_QUEUE_FULL;
    assert!(task_with_reason.validate().is_err());
    let task = protocol::ChatEvent {
        kind: protocol::CHAT_EVENT_TASK_STARTED,
        ..base.clone()
    };
    assert!(task.validate().is_ok());

    // A failed task carries a task failure reason, not a chat rejection reason.
    let mut failed_with_chat_reason = base.clone();
    failed_with_chat_reason.kind = protocol::CHAT_EVENT_TASK_FAILED;
    failed_with_chat_reason.reject_reason = protocol::CHAT_REJECT_QUEUE_FULL;
    assert!(failed_with_chat_reason.validate().is_err());
    let failed = protocol::ChatEvent {
        kind: protocol::CHAT_EVENT_TASK_FAILED,
        reject_reason: protocol::TASK_FAIL_WORLD_CHANGED,
        ..base.clone()
    };
    assert!(failed.validate().is_ok());

    // A speech event must not restate the command and must carry bounded text.
    let mut speech_with_command = base.clone();
    speech_with_command.kind = protocol::CHAT_EVENT_COMPANION_SPEECH;
    speech_with_command.speech = "hello".to_owned();
    assert!(speech_with_command.validate().is_err());
    let mut empty_speech = base.clone();
    empty_speech.kind = protocol::CHAT_EVENT_COMPANION_SPEECH;
    assert!(empty_speech.validate().is_err());
    let mut over_long_speech = base.clone();
    over_long_speech.kind = protocol::CHAT_EVENT_COMPANION_SPEECH;
    over_long_speech.speech = "x".repeat(257);
    assert!(over_long_speech.validate().is_err());
    let mut padded_speech = base.clone();
    padded_speech.kind = protocol::CHAT_EVENT_COMPANION_SPEECH;
    padded_speech.speech = " hello".to_owned();
    assert!(padded_speech.validate().is_err());
    let speech = protocol::ChatEvent {
        kind: protocol::CHAT_EVENT_COMPANION_SPEECH,
        command: String::new(),
        speech: "hello".to_owned(),
        ..base.clone()
    };
    assert!(speech.validate().is_ok());

    let payload = base.encode().expect("accepted chat event encodes");
    for length in 0..payload.len() {
        assert!(
            protocol::ChatEvent::decode(&payload[..length]).is_err(),
            "accepted truncated chat event at {length}"
        );
    }
    let mut padded = payload.clone();
    padded.push(0x00);
    assert_eq!(
        protocol::ChatEvent::decode(&padded),
        Err(protocol::ProtocolError::TrailingBytes)
    );
    // An unknown kind is rejected by the same validation the Go decoder
    // applies after the last field, before the text slot is interpreted.
    let mut bad_kind = payload.clone();
    bad_kind[49] = 10;
    assert!(protocol::ChatEvent::decode(&bad_kind).is_err());
}

/// Section field offsets inside one logical snapshot payload, walked with the
/// same layout the encoder writes so mutation tests target real bytes.
struct SnapshotSectionOffsets {
    y: usize,
    storage: usize,
    bits: usize,
    palette_count: usize,
    first_palette: usize,
    word_count: usize,
    first_word: usize,
}

fn snapshot_section_offsets(logical: &[u8]) -> Vec<SnapshotSectionOffsets> {
    let mut offset = 20;
    let (count, used) = protocol::decode_uvarint(&logical[offset..]).expect("section count");
    offset += used;
    let mut offsets = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let y = offset;
        let storage = offset + 1;
        offset += 2;
        let mut entry = SnapshotSectionOffsets {
            y,
            storage,
            bits: 0,
            palette_count: 0,
            first_palette: 0,
            word_count: 0,
            first_word: 0,
        };
        match logical[storage] {
            0 => offset += 2,
            1 => {
                entry.bits = offset;
                offset += 1;
                entry.palette_count = offset;
                let (palette_count, used) =
                    protocol::decode_uvarint(&logical[offset..]).expect("palette count");
                offset += used;
                entry.first_palette = offset;
                offset += palette_count as usize * 2;
                entry.word_count = offset;
                let (word_count, used) =
                    protocol::decode_uvarint(&logical[offset..]).expect("word count");
                offset += used;
                entry.first_word = offset;
                offset += word_count as usize * 8;
            }
            _ => {
                entry.bits = offset;
                offset += 1;
                entry.word_count = offset;
                let (word_count, used) =
                    protocol::decode_uvarint(&logical[offset..]).expect("word count");
                offset += used;
                entry.first_word = offset;
                offset += word_count as usize * 8;
            }
        }
        offsets.push(entry);
    }
    offsets
}

/// Packs a section's block slots the way the Go fixture builder does, so the
/// golden snapshot is the same logical value the committed fixture carries.
fn snapshot_packed_words(bits: u8, modulus: usize, seed: usize) -> Vec<u64> {
    let per_word = 64 / bits as usize;
    let words = (protocol::BLOCKS_PER_SECTION + per_word - 1) / per_word;
    let mut packed = vec![0u64; words];
    for index in 0..protocol::BLOCKS_PER_SECTION {
        let value = ((index + seed) % modulus) as u64;
        packed[index / per_word] |= value << ((index % per_word) * bits as usize);
    }
    packed
}

/// The committed fixture's logical snapshot: overworld chunk (-3, 7) at
/// revision 19, cycling through all three section storages.
fn golden_chunk_snapshot() -> protocol::ChunkSnapshot {
    let mut sections = Vec::with_capacity(protocol::SECTIONS_PER_CHUNK);
    for y in 0..protocol::SECTIONS_PER_CHUNK {
        let section = match y % 4 {
            0 => protocol::SectionData::single(y as i32, (y % 6) as u16),
            1 => protocol::SectionData::indexed(
                y as i32,
                4,
                vec![0, 2, 3],
                snapshot_packed_words(4, 3, y),
            ),
            2 => protocol::SectionData::indexed(
                y as i32,
                8,
                vec![0, 1, 2, 3, 4, 5, 27, 34],
                snapshot_packed_words(8, 8, y),
            ),
            _ => protocol::SectionData::direct(y as i32, snapshot_packed_words(15, 35, y)),
        };
        sections.push(section);
    }
    protocol::ChunkSnapshot::new(domain::Dimension::OVERWORLD, -3, 7, 19, sections)
        .expect("golden snapshot")
}

fn read_go_snapshot_fixture() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../packages/shared/network/codec/testdata/chunk-snapshot-v1.bin");
    fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn snapshot_envelope(decoded_length: u32, compressed: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(8 + compressed.len());
    payload.extend_from_slice(&decoded_length.to_le_bytes());
    payload.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    payload.extend_from_slice(compressed);
    payload
}

#[test]
fn chunk_snapshot_round_trip_preserves_golden_bytes() {
    let snapshot = golden_chunk_snapshot();
    let logical = snapshot.encode_logical_checked().expect("golden logical");
    // The Go fixture's logical payload length, derived from its envelope.
    assert_eq!(logical.len(), 86_295);
    assert_eq!(snapshot.logical_size(), 86_295);
    // Identity fields lead the logical payload: dimension, chunk, revision,
    // then the 24-section count.
    assert_eq!(&logical[0..4], &0i32.to_le_bytes());
    assert_eq!(&logical[4..8], &(-3i32).to_le_bytes());
    assert_eq!(&logical[8..12], &7i32.to_le_bytes());
    assert_eq!(&logical[12..20], &19u64.to_le_bytes());
    assert_eq!(logical[20], 24);
    assert_eq!(protocol::ChunkSnapshot::PACKET_ID, 0);

    // Decode exactness: the committed fixture's logical payload must be
    // reproduced byte for byte by decoding it, which the logical layer can
    // prove because it is uncompressed and deterministic.
    let fixture = read_go_snapshot_fixture();
    let envelope = protocol::ChunkSnapshot::decode_envelope(&fixture).expect("fixture envelope");
    assert_eq!(envelope.decoded_length(), 86_295);
    assert_eq!(envelope.compressed().len(), 439);
    assert_eq!(envelope.decompress().expect("fixture logical"), logical);
    assert_eq!(
        protocol::ChunkSnapshot::decode(&fixture).expect("fixture decode"),
        snapshot
    );
    assert_eq!(
        protocol::ChunkSnapshot::decode_logical(&logical).expect("logical decode"),
        snapshot
    );
}

#[test]
fn chunk_snapshot_round_trips_through_committed_fixture() {
    let fixture = read_go_snapshot_fixture();
    let decoded = protocol::ChunkSnapshot::decode(&fixture).expect("fixture decode");
    let mut reencoded = vec![0u8; fixture.len() + 64];
    let mut codec = protocol::ProtocolCodec::new().expect("snapshot codec");
    let written = codec
        .encode_snapshot_into(&decoded, &mut reencoded)
        .expect("re-encoded payload");
    reencoded.truncate(written);
    let again = protocol::ChunkSnapshot::decode(&reencoded).expect("re-encoded decode");
    assert_eq!(again, decoded);

    // The compressed block payload legitimately differs from the Go encoder's,
    // so only the self-describing frame envelope and the logical snapshot are
    // compared. The zstd magic, the frame header descriptor, the four-byte
    // content size, and the trailing xxhash-64 content checksum are the parts
    // that are byte-identical across the two implementations.
    let fixture_frame = &fixture[8..];
    let rust_frame = &reencoded[8..];
    assert_eq!(&fixture_frame[0..4], &rust_frame[0..4]);
    assert_eq!(&fixture_frame[0..4], &[0x28, 0xb5, 0x2f, 0xfd]);
    assert_eq!(fixture_frame[4], rust_frame[4]);
    assert_eq!(fixture_frame[4], 0xa4);
    assert_eq!(&fixture_frame[5..9], &rust_frame[5..9]);
    assert_eq!(
        &fixture_frame[5..9],
        &(86_295u32).to_le_bytes(),
        "frame content size must equal the logical length"
    );
    assert_eq!(
        &fixture_frame[fixture_frame.len() - 4..],
        &rust_frame[rust_frame.len() - 4..],
        "xxhash-64 content checksum must match across implementations"
    );
    assert_eq!(&reencoded[0..4], &(86_295u32).to_le_bytes());
}

#[test]
fn chunk_snapshot_rejects_malformed_envelope_and_bounds() {
    let snapshot = golden_chunk_snapshot();
    let logical = snapshot.encode_logical_checked().expect("golden logical");
    let mut valid = vec![0u8; snapshot.logical_size() + 64];
    let mut codec = protocol::ProtocolCodec::new().expect("snapshot codec");
    let written = codec
        .encode_snapshot_into(&snapshot, &mut valid)
        .expect("valid payload");
    valid.truncate(written);

    for length in 0..8 {
        assert!(
            protocol::ChunkSnapshot::decode(&valid[..length]).is_err(),
            "accepted truncated snapshot envelope at {length}"
        );
    }

    let mut mismatched = valid.clone();
    let declared = u32::from_le_bytes(mismatched[4..8].try_into().unwrap());
    mismatched[4..8].copy_from_slice(&(declared + 1).to_le_bytes());
    assert!(protocol::ChunkSnapshot::decode(&mismatched).is_err());

    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(protocol::ChunkSnapshot::decode(&trailing).is_err());

    let mut short_declared = valid.clone();
    short_declared[0..4].copy_from_slice(&(logical.len() as u32 + 1).to_le_bytes());
    assert!(protocol::ChunkSnapshot::decode(&short_declared).is_err());

    let mut long_declared = valid.clone();
    long_declared[0..4].copy_from_slice(&(logical.len() as u32 - 1).to_le_bytes());
    assert!(protocol::ChunkSnapshot::decode(&long_declared).is_err());

    // The frame's own content checksum is enforced, so a corrupted tail is a
    // corrupt payload rather than a silently accepted one.
    let mut bad_checksum = valid.clone();
    let last = bad_checksum.len() - 1;
    bad_checksum[last] ^= 0xff;
    assert!(protocol::ChunkSnapshot::decode(&bad_checksum).is_err());

    // Bounds are rejected before decompression: a non-zstd payload of the
    // declared size satisfies every envelope check and is refused by the zstd
    // layer itself, which is the integrity boundary — the envelope could not
    // catch it.
    for size in [
        protocol::MAX_COMPRESSED_SNAPSHOT - 1,
        protocol::MAX_COMPRESSED_SNAPSHOT,
    ] {
        let payload = snapshot_envelope(1, &vec![0u8; size]);
        assert_eq!(
            protocol::ChunkSnapshot::decode(&payload),
            Err(protocol::ProtocolError::Integrity),
            "compressed length {size} must reach the zstd decoder"
        );
    }
    let oversized = snapshot_envelope(1, &vec![0u8; protocol::MAX_COMPRESSED_SNAPSHOT + 1]);
    assert_eq!(
        protocol::ChunkSnapshot::decode(&oversized),
        Err(protocol::ProtocolError::FrameTooLarge)
    );
    let oversized_decoded = snapshot_envelope(protocol::MAX_DECODED_SNAPSHOT as u32 + 1, &[0u8]);
    assert_eq!(
        protocol::ChunkSnapshot::decode(&oversized_decoded),
        Err(protocol::ProtocolError::FrameTooLarge)
    );

    // A frame that decodes past the declared ceiling is an expansion bomb and
    // must be rejected rather than decompressed into a larger buffer.
    let bomb = vec![0u8; protocol::MAX_DECODED_SNAPSHOT + 1];
    let frame = zstd::bulk::compress(&bomb, 3).expect("compress test-only bomb");
    let payload = snapshot_envelope(protocol::MAX_DECODED_SNAPSHOT as u32, &frame);
    assert!(protocol::ChunkSnapshot::decode(&payload).is_err());
}

#[test]
fn chunk_snapshot_rejects_malformed_logical_payload() {
    let snapshot = golden_chunk_snapshot();
    let logical = snapshot.encode_logical_checked().expect("golden logical");
    let offsets = snapshot_section_offsets(&logical);

    let mut cases: Vec<(&str, Box<dyn Fn(&mut Vec<u8>)>)> = Vec::new();
    cases.push((
        "section count",
        Box::new(|data: &mut Vec<u8>| data[20] = protocol::SECTIONS_PER_CHUNK as u8 - 1),
    ));
    cases.push((
        "section order",
        Box::new(|data: &mut Vec<u8>| data[offsets[4].y] = 5),
    ));
    // An unknown storage byte is the future-version rejection for this family:
    // the wire defines exactly three storage kinds and this version has no
    // repair for a fourth.
    cases.push((
        "unknown storage",
        Box::new(|data: &mut Vec<u8>| data[offsets[0].storage] = 3),
    ));
    cases.push((
        "indexed bits",
        Box::new(|data: &mut Vec<u8>| data[offsets[1].bits] = 5),
    ));
    cases.push((
        "palette count before allocation",
        Box::new(|data: &mut Vec<u8>| data[offsets[1].palette_count] = 17),
    ));
    cases.push((
        "duplicate palette block ID",
        Box::new(|data: &mut Vec<u8>| {
            let at = offsets[1].first_palette;
            let first = u16::from_le_bytes(data[at..at + 2].try_into().unwrap());
            data[at + 2..at + 4].copy_from_slice(&first.to_le_bytes());
        }),
    ));
    cases.push((
        "invalid palette block ID",
        Box::new(|data: &mut Vec<u8>| {
            let at = offsets[1].first_palette;
            data[at..at + 2].copy_from_slice(&(1u16 << 15).to_le_bytes());
        }),
    ));
    cases.push((
        "invalid palette slot",
        Box::new(|data: &mut Vec<u8>| {
            let at = offsets[1].first_word;
            let word = u64::from_le_bytes(data[at..at + 8].try_into().unwrap());
            data[at..at + 8].copy_from_slice(&(word | 0xf).to_le_bytes());
        }),
    ));
    cases.push((
        "indexed word count before allocation",
        Box::new(|data: &mut Vec<u8>| data[offsets[1].word_count] = 0),
    ));
    cases.push((
        "direct bits",
        Box::new(|data: &mut Vec<u8>| data[offsets[3].bits] = 14),
    ));
    cases.push((
        "direct word count before allocation",
        Box::new(|data: &mut Vec<u8>| data[offsets[3].word_count] = 0),
    ));
    cases.push((
        "direct unused high bits",
        Box::new(|data: &mut Vec<u8>| {
            let at = offsets[3].first_word;
            let word = u64::from_le_bytes(data[at..at + 8].try_into().unwrap());
            data[at..at + 8].copy_from_slice(&(word | 1 << 60).to_le_bytes());
        }),
    ));
    cases.push((
        "logical trailing byte",
        Box::new(|data: &mut Vec<u8>| data.push(0)),
    ));

    for (name, mutate) in cases {
        let mut malformed = logical.clone();
        mutate(&mut malformed);
        let frame = protocol::compress_logical(&malformed).expect("compress malformed");
        let payload = snapshot_envelope(malformed.len() as u32, &frame);
        assert!(
            protocol::ChunkSnapshot::decode(&payload).is_err(),
            "malformed logical payload accepted: {name}"
        );
    }

    // No prefix of a valid logical payload decodes as a shorter snapshot. The
    // stride keeps the case count bounded while still walking every section
    // boundary, and the leading window is exhaustive because the header and
    // the first section descriptors are where a partial read is most likely to
    // be mistaken for a whole field.
    let lengths: Vec<usize> = (0..48).chain((48..logical.len()).step_by(256)).collect();
    for length in lengths {
        let frame = protocol::compress_logical(&logical[..length]).expect("compress prefix");
        let payload = snapshot_envelope(length as u32, &frame);
        assert!(
            protocol::ChunkSnapshot::decode(&payload).is_err(),
            "accepted truncated logical snapshot at {length}"
        );
    }
}

/// Renders bytes as lowercase hexadecimal, matching the Go producer's
/// `encoding/hex` output so both sides publish the same payload text.
fn hex_lower(bytes: &[u8]) -> String {
    let mut rendered = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        rendered.push_str(&format!("{byte:02x}"));
    }
    rendered
}

/// Dispatches one framing case through the real Rust consumer named by the
/// case's parsed operation.
///
/// The dispatch is a match over real consumers rather than a name count: the
/// accepted branch runs `read_frame` on the case input and the rejected branch
/// classifies the error the consumer actually returned. A consumer that decodes
/// a different result, or a mutation of the decoded packet ID, changes the
/// normalized outcome and fails the assertion instead of merely renaming a
/// case. An unclassified rejection is a hard failure because the corpus only
/// records categories both languages can name.
fn dispatch_frame(case: &runtime_corpus::FrozenCase) -> serde_json::Value {
    assert_eq!(case.family, "protocol.frame", "unexpected corpus family");
    assert!(
        case.arguments.is_null(),
        "framing carries no typed arguments, got {}",
        case.arguments
    );
    match case.operation.as_str() {
        "decode" => match protocol::read_frame(&case.input) {
            Ok((packet_id, payload, used)) => {
                assert_eq!(
                    used,
                    case.input.len(),
                    "frame reader left {} of {} bytes unconsumed",
                    case.input.len() - used,
                    case.input.len()
                );
                serde_json::json!({
                    "category": "frame",
                    "fields": {
                        "packet_id": packet_id,
                        "payload": hex_lower(&payload),
                        "payload_len": payload.len()
                    },
                    "kind": "ok"
                })
            }
            Err(err) => {
                let category = match err {
                    protocol::ProtocolError::NonCanonicalUvarint => "invalid-varint",
                    other => panic!("unclassified framing rejection for {}: {other:?}", case.id),
                };
                serde_json::json!({
                    "category": category,
                    "kind": "error"
                })
            }
        },
        other => panic!("unsupported framing operation for {}: {other}", case.id),
    }
}

#[test]
fn corpus_frame() {
    let valid = runtime_corpus::load_case("protocol.frame/45/valid");
    assert_eq!(valid.family, "protocol.frame");
    assert_eq!(valid.operation, "decode");
    runtime_corpus::assert_normalized(&valid, dispatch_frame(&valid));

    // Negative mutation check: mutating the decoded ID must fail assertion.
    let (decoded_id, decoded_payload, _) = protocol::read_frame(&valid.input)
        .expect("read_frame should succeed on valid framing case");
    let mutated = serde_json::json!({
        "category": "frame",
        "fields": {
            "packet_id": decoded_id + 1,
            "payload": hex_lower(&decoded_payload),
            "payload_len": decoded_payload.len()
        },
        "kind": "ok"
    });
    assert_ne!(valid.normalized, mutated);

    // The noncanonical length vector is a frozen case, so it is loaded from the
    // frozen manifest exactly like the accepted one. The expected outcome is the
    // one the independent Go producer recorded; the Rust consumer has to
    // reproduce it from the same bytes rather than agreeing with a
    // Rust-generated value.
    let noncanonical = runtime_corpus::load_case("protocol.frame/45/noncanonical-length");
    assert_eq!(noncanonical.operation, "decode");
    let rejected = dispatch_frame(&noncanonical);
    assert_eq!(
        rejected["kind"], "error",
        "noncanonical length vector was accepted: {rejected}"
    );
    runtime_corpus::assert_normalized(&noncanonical, rejected);
}
