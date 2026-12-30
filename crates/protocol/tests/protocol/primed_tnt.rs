use domain::{
    Dimension, Event, FiniteVec3, PrimedTntDespawn as DomainPrimedTntDespawn,
    PrimedTntDespawnParts, PrimedTntId, PrimedTntSpawn as DomainPrimedTntSpawn,
    PrimedTntSpawnParts, PrimedTntSpawnRecord as DomainPrimedTntSpawnRecord,
    PrimedTntSpawnRecordParts, PrimedTntState as DomainPrimedTntState, PrimedTntStateParts,
    PrimedTntStateRecord as DomainPrimedTntStateRecord, PrimedTntStateRecordParts,
};
use protocol::{
    MAX_PRIMED_TNT_RECORDS, PRIMED_TNT_DESPAWN_MAX_WIRE_BYTES, PRIMED_TNT_DESPAWN_WIRE_BYTES,
    PRIMED_TNT_ID_WIRE_BYTES, PRIMED_TNT_SPAWN_MAX_WIRE_BYTES, PRIMED_TNT_SPAWN_WIRE_BYTES,
    PRIMED_TNT_STATE_MAX_WIRE_BYTES, PRIMED_TNT_STATE_WIRE_BYTES, PrimedTntDespawn, PrimedTntSpawn,
    PrimedTntSpawnRecord, PrimedTntState, PrimedTntStateRecord, ProtocolCodec, ProtocolError,
    ServerPacket,
};

use crate::support::{RoundTrip, assert_round_trip};

const SENTINEL: u8 = 0xa5;

const PRIMED_TNT_SPAWN_WIRE: [u8; 85] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x50, 0x00, 0x02,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00,
    0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x40, 0x00,
    0x00, 0x40, 0x40, 0x00, 0x00,
];

const PRIMED_TNT_STATE_WIRE: [u8; 77] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00,
    0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x4f, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00,
    0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x40, 0x40, 0xff, 0xff,
];

const PRIMED_TNT_DESPAWN_WIRE: [u8; 25] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

fn primed_tnt_id(id: u64) -> PrimedTntId {
    PrimedTntId::try_new(id).expect("nonzero primed tnt identity")
}

fn spawn_record_one() -> PrimedTntSpawnRecord {
    PrimedTntSpawnRecord {
        id: primed_tnt_id(1),
        dimension: Dimension::OVERWORLD,
        position: [-0.0, 1.0, 2.0],
        velocity: [0.5, -1.25, 0.0],
        fuse: 80,
    }
}

fn spawn_record_two() -> PrimedTntSpawnRecord {
    PrimedTntSpawnRecord {
        id: primed_tnt_id(2),
        dimension: Dimension::DEPTHS,
        position: [3.0, 4.0, 5.0],
        velocity: [-0.0, 2.0, 3.0],
        fuse: 0,
    }
}

fn canonical_spawn() -> PrimedTntSpawn {
    PrimedTntSpawn::new(0, vec![spawn_record_one(), spawn_record_two()])
        .expect("canonical primed tnt spawn")
}

fn state_record_one() -> PrimedTntStateRecord {
    PrimedTntStateRecord {
        id: primed_tnt_id(1),
        position: [-0.0, 1.0, 2.0],
        velocity: [0.5, -1.25, 0.0],
        fuse: 79,
    }
}

fn state_record_two() -> PrimedTntStateRecord {
    PrimedTntStateRecord {
        id: primed_tnt_id(2),
        position: [3.0, 4.0, 5.0],
        velocity: [-0.0, 2.0, 3.0],
        fuse: u16::MAX,
    }
}

fn canonical_state() -> PrimedTntState {
    PrimedTntState::new(0, vec![state_record_one(), state_record_two()])
        .expect("canonical primed tnt state")
}

fn canonical_despawn() -> PrimedTntDespawn {
    PrimedTntDespawn::new(0, vec![primed_tnt_id(1), primed_tnt_id(2)])
        .expect("canonical primed tnt despawn")
}

#[test]
fn primed_tnt_wire_constants_and_packet_ids_match_contract() {
    assert_eq!(PrimedTntSpawn::PACKET_ID, 35);
    assert_eq!(PrimedTntState::PACKET_ID, 36);
    assert_eq!(PrimedTntDespawn::PACKET_ID, 37);
    assert_eq!(MAX_PRIMED_TNT_RECORDS, 128);
    assert_eq!(PRIMED_TNT_ID_WIRE_BYTES, 8);
    assert_eq!(PRIMED_TNT_SPAWN_WIRE_BYTES, 38);
    assert_eq!(PRIMED_TNT_STATE_WIRE_BYTES, 34);
    assert_eq!(PRIMED_TNT_DESPAWN_WIRE_BYTES, 8);
    assert_eq!(PRIMED_TNT_SPAWN_MAX_WIRE_BYTES, 9 + 128 * 38);
    assert_eq!(PRIMED_TNT_STATE_MAX_WIRE_BYTES, 9 + 128 * 34);
    assert_eq!(PRIMED_TNT_DESPAWN_MAX_WIRE_BYTES, 9 + 128 * 8);
}

#[test]
fn primed_tnt_packets_round_trip_and_preserve_negative_zero_bits() {
    let spawn = canonical_spawn();
    let decoded_spawn = PrimedTntSpawn::decode(&PRIMED_TNT_SPAWN_WIRE).expect("decode spawn");
    assert_round_trip(RoundTrip {
        label: "primed tnt spawn",
        noun: "batch",
        payload: &PRIMED_TNT_SPAWN_WIRE,
        validate: || spawn.validate(),
        encoded_len: || spawn.encoded_len(),
        encode_into: |dst: &mut [u8]| spawn.encode_into(dst),
        encode: || spawn.encode(),
        decode: |payload: &[u8]| PrimedTntSpawn::decode(payload).map(|_| ()),
        re_encode: || decoded_spawn.encode(),
        equals: || decoded_spawn == spawn,
    });
    assert_eq!(decoded_spawn.spawns[0].dimension, Dimension::OVERWORLD);
    assert_eq!(decoded_spawn.spawns[1].dimension, Dimension::DEPTHS);
    assert_eq!(decoded_spawn.spawns[0].fuse, 80);
    assert_eq!(decoded_spawn.spawns[1].fuse, 0);
    assert_eq!(decoded_spawn.spawns[0].position[0].to_bits(), 0x8000_0000);
    assert_eq!(decoded_spawn.spawns[1].velocity[0].to_bits(), 0x8000_0000);

    let state = canonical_state();
    let decoded_state = PrimedTntState::decode(&PRIMED_TNT_STATE_WIRE).expect("decode state");
    assert_round_trip(RoundTrip {
        label: "primed tnt state",
        noun: "batch",
        payload: &PRIMED_TNT_STATE_WIRE,
        validate: || state.validate(),
        encoded_len: || state.encoded_len(),
        encode_into: |dst: &mut [u8]| state.encode_into(dst),
        encode: || state.encode(),
        decode: |payload: &[u8]| PrimedTntState::decode(payload).map(|_| ()),
        re_encode: || decoded_state.encode(),
        equals: || decoded_state == state,
    });
    assert_eq!(decoded_state.states[0].fuse, 79);
    assert_eq!(decoded_state.states[1].fuse, u16::MAX);
    assert_eq!(decoded_state.states[0].position[0].to_bits(), 0x8000_0000);
    assert_eq!(decoded_state.states[1].velocity[0].to_bits(), 0x8000_0000);

    let despawn = canonical_despawn();
    let decoded_despawn =
        PrimedTntDespawn::decode(&PRIMED_TNT_DESPAWN_WIRE).expect("decode despawn");
    assert_round_trip(RoundTrip {
        label: "primed tnt despawn",
        noun: "batch",
        payload: &PRIMED_TNT_DESPAWN_WIRE,
        validate: || despawn.validate(),
        encoded_len: || despawn.encoded_len(),
        encode_into: |dst: &mut [u8]| despawn.encode_into(dst),
        encode: || despawn.encode(),
        decode: |payload: &[u8]| PrimedTntDespawn::decode(payload).map(|_| ()),
        re_encode: || decoded_despawn.encode(),
        equals: || decoded_despawn == despawn,
    });
}

#[test]
fn primed_tnt_spawn_rejects_invalid_dimension() {
    for raw_dimension in [2i32, -1, 256, i32::MAX] {
        let mut wire = PRIMED_TNT_SPAWN_WIRE;
        wire[17..21].copy_from_slice(&raw_dimension.to_le_bytes());
        assert_eq!(
            PrimedTntSpawn::decode(&wire),
            Err(ProtocolError::InvalidEnum)
        );
    }
}

#[test]
fn primed_tnt_packets_reject_non_finite_floats() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut bad_spawn_pos = spawn_record_one();
        bad_spawn_pos.position[1] = bad;
        assert_eq!(
            PrimedTntSpawn::new(0, vec![bad_spawn_pos]),
            Err(ProtocolError::InvalidFloat)
        );
        let mut bad_spawn_vel = spawn_record_one();
        bad_spawn_vel.velocity[2] = bad;
        assert_eq!(
            PrimedTntSpawn::new(0, vec![bad_spawn_vel]),
            Err(ProtocolError::InvalidFloat)
        );

        let mut bad_state_pos = state_record_one();
        bad_state_pos.position[0] = bad;
        assert_eq!(
            PrimedTntState::new(0, vec![bad_state_pos]),
            Err(ProtocolError::InvalidFloat)
        );
        let mut bad_state_vel = state_record_one();
        bad_state_vel.velocity[1] = bad;
        assert_eq!(
            PrimedTntState::new(0, vec![bad_state_vel]),
            Err(ProtocolError::InvalidFloat)
        );

        let mut spawn_wire_pos = PRIMED_TNT_SPAWN_WIRE;
        spawn_wire_pos[21..25].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert_eq!(
            PrimedTntSpawn::decode(&spawn_wire_pos),
            Err(ProtocolError::InvalidFloat)
        );

        let mut spawn_wire_vel = PRIMED_TNT_SPAWN_WIRE;
        spawn_wire_vel[33..37].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert_eq!(
            PrimedTntSpawn::decode(&spawn_wire_vel),
            Err(ProtocolError::InvalidFloat)
        );

        let mut state_wire_pos = PRIMED_TNT_STATE_WIRE;
        state_wire_pos[17..21].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert_eq!(
            PrimedTntState::decode(&state_wire_pos),
            Err(ProtocolError::InvalidFloat)
        );

        let mut state_wire_vel = PRIMED_TNT_STATE_WIRE;
        state_wire_vel[29..33].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert_eq!(
            PrimedTntState::decode(&state_wire_vel),
            Err(ProtocolError::InvalidFloat)
        );
    }
}

#[test]
fn primed_tnt_packets_reject_zero_and_non_monotonic_ids() {
    let mut spawn_zero = PRIMED_TNT_SPAWN_WIRE;
    spawn_zero[9..17].copy_from_slice(&0u64.to_le_bytes());
    assert_eq!(
        PrimedTntSpawn::decode(&spawn_zero),
        Err(ProtocolError::InvalidIdentity)
    );

    let mut state_zero = PRIMED_TNT_STATE_WIRE;
    state_zero[9..17].copy_from_slice(&0u64.to_le_bytes());
    assert_eq!(
        PrimedTntState::decode(&state_zero),
        Err(ProtocolError::InvalidIdentity)
    );

    let mut despawn_zero = PRIMED_TNT_DESPAWN_WIRE;
    despawn_zero[9..17].copy_from_slice(&0u64.to_le_bytes());
    assert_eq!(
        PrimedTntDespawn::decode(&despawn_zero),
        Err(ProtocolError::InvalidIdentity)
    );

    assert_eq!(
        PrimedTntSpawn::new(0, vec![spawn_record_one(), spawn_record_one()]),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        PrimedTntSpawn::new(0, vec![spawn_record_two(), spawn_record_one()]),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        PrimedTntState::new(0, vec![state_record_one(), state_record_one()]),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        PrimedTntState::new(0, vec![state_record_two(), state_record_one()]),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        PrimedTntDespawn::new(0, vec![primed_tnt_id(5), primed_tnt_id(5)]),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        PrimedTntDespawn::new(0, vec![primed_tnt_id(5), primed_tnt_id(4)]),
        Err(ProtocolError::InvalidRange)
    );

    let mut spawn_dup = PRIMED_TNT_SPAWN_WIRE;
    spawn_dup[47..55].copy_from_slice(&1u64.to_le_bytes());
    assert_eq!(
        PrimedTntSpawn::decode(&spawn_dup),
        Err(ProtocolError::InvalidRange)
    );

    let mut state_rev = PRIMED_TNT_STATE_WIRE;
    state_rev[9..17].copy_from_slice(&9u64.to_le_bytes());
    state_rev[43..51].copy_from_slice(&2u64.to_le_bytes());
    assert_eq!(
        PrimedTntState::decode(&state_rev),
        Err(ProtocolError::InvalidRange)
    );

    let mut despawn_dup = PRIMED_TNT_DESPAWN_WIRE;
    despawn_dup[17..25].copy_from_slice(&1u64.to_le_bytes());
    assert_eq!(
        PrimedTntDespawn::decode(&despawn_dup),
        Err(ProtocolError::InvalidRange)
    );
}

#[test]
fn primed_tnt_batch_count_and_framing_boundaries() {
    assert_eq!(
        PrimedTntSpawn::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        PrimedTntState::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        PrimedTntDespawn::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );

    let full_spawns: Vec<_> = (1..=MAX_PRIMED_TNT_RECORDS as u64)
        .map(|id| PrimedTntSpawnRecord {
            id: primed_tnt_id(id),
            ..spawn_record_one()
        })
        .collect();
    let spawn_128 = PrimedTntSpawn::new(10, full_spawns.clone()).expect("128 spawn batch");
    let spawn_128_wire = spawn_128.encode().expect("encode 128 spawns");
    assert_eq!(spawn_128_wire.len(), PRIMED_TNT_SPAWN_MAX_WIRE_BYTES);
    assert_eq!(
        PrimedTntSpawn::decode(&spawn_128_wire).expect("decode 128 spawns"),
        spawn_128
    );

    let mut over_spawns = full_spawns;
    over_spawns.push(PrimedTntSpawnRecord {
        id: primed_tnt_id(129),
        ..spawn_record_one()
    });
    assert_eq!(
        PrimedTntSpawn::new(10, over_spawns),
        Err(ProtocolError::InvalidRange)
    );

    let full_states: Vec<_> = (1..=MAX_PRIMED_TNT_RECORDS as u64)
        .map(|id| PrimedTntStateRecord {
            id: primed_tnt_id(id),
            ..state_record_one()
        })
        .collect();
    let state_128 = PrimedTntState::new(11, full_states.clone()).expect("128 state batch");
    let state_128_wire = state_128.encode().expect("encode 128 states");
    assert_eq!(state_128_wire.len(), PRIMED_TNT_STATE_MAX_WIRE_BYTES);
    assert_eq!(
        PrimedTntState::decode(&state_128_wire).expect("decode 128 states"),
        state_128
    );

    let mut over_states = full_states;
    over_states.push(PrimedTntStateRecord {
        id: primed_tnt_id(129),
        ..state_record_one()
    });
    assert_eq!(
        PrimedTntState::new(11, over_states),
        Err(ProtocolError::InvalidRange)
    );

    let full_ids: Vec<_> = (1..=MAX_PRIMED_TNT_RECORDS as u64)
        .map(primed_tnt_id)
        .collect();
    let despawn_128 = PrimedTntDespawn::new(12, full_ids.clone()).expect("128 despawn batch");
    let despawn_128_wire = despawn_128.encode().expect("encode 128 despawns");
    assert_eq!(despawn_128_wire.len(), PRIMED_TNT_DESPAWN_MAX_WIRE_BYTES);
    assert_eq!(
        PrimedTntDespawn::decode(&despawn_128_wire).expect("decode 128 despawns"),
        despawn_128
    );

    let mut over_ids = full_ids;
    over_ids.push(primed_tnt_id(129));
    assert_eq!(
        PrimedTntDespawn::new(12, over_ids),
        Err(ProtocolError::InvalidRange)
    );

    for bad_count in [0u8, 129, u8::MAX] {
        let mut s = PRIMED_TNT_SPAWN_WIRE;
        s[8] = bad_count;
        assert_eq!(PrimedTntSpawn::decode(&s), Err(ProtocolError::InvalidRange));
        let mut st = PRIMED_TNT_STATE_WIRE;
        st[8] = bad_count;
        assert_eq!(
            PrimedTntState::decode(&st),
            Err(ProtocolError::InvalidRange)
        );
        let mut d = PRIMED_TNT_DESPAWN_WIRE;
        d[8] = bad_count;
        assert_eq!(
            PrimedTntDespawn::decode(&d),
            Err(ProtocolError::InvalidRange)
        );
    }

    assert_eq!(
        PrimedTntSpawn::decode(&vec![0u8; PRIMED_TNT_SPAWN_MAX_WIRE_BYTES + 1]),
        Err(ProtocolError::FrameTooLarge)
    );
    assert_eq!(
        PrimedTntState::decode(&vec![0u8; PRIMED_TNT_STATE_MAX_WIRE_BYTES + 1]),
        Err(ProtocolError::FrameTooLarge)
    );
    assert_eq!(
        PrimedTntDespawn::decode(&vec![0u8; PRIMED_TNT_DESPAWN_MAX_WIRE_BYTES + 1]),
        Err(ProtocolError::FrameTooLarge)
    );

    assert_eq!(
        PrimedTntSpawn::decode(&PRIMED_TNT_SPAWN_WIRE[..PRIMED_TNT_SPAWN_WIRE.len() - 1]),
        Err(ProtocolError::Truncated)
    );
    assert_eq!(
        PrimedTntState::decode(&PRIMED_TNT_STATE_WIRE[..PRIMED_TNT_STATE_WIRE.len() - 1]),
        Err(ProtocolError::Truncated)
    );
    assert_eq!(
        PrimedTntDespawn::decode(&PRIMED_TNT_DESPAWN_WIRE[..PRIMED_TNT_DESPAWN_WIRE.len() - 1]),
        Err(ProtocolError::Truncated)
    );

    let mut short = vec![SENTINEL; PRIMED_TNT_SPAWN_WIRE.len() - 1];
    assert_eq!(
        canonical_spawn().encode_into(&mut short),
        Err(ProtocolError::OutputTooSmall {
            needed: PRIMED_TNT_SPAWN_WIRE.len(),
            available: PRIMED_TNT_SPAWN_WIRE.len() - 1,
        })
    );
    assert!(short.iter().all(|byte| *byte == SENTINEL));
}

#[test]
fn primed_tnt_semantic_round_trip_and_boundary_rejection() {
    let spawn_event = Event::PrimedTntSpawn(
        DomainPrimedTntSpawn::try_new(PrimedTntSpawnParts {
            server_tick: 42,
            spawns: vec![
                DomainPrimedTntSpawnRecord::new(PrimedTntSpawnRecordParts {
                    id: primed_tnt_id(3),
                    dimension: Dimension::OVERWORLD,
                    position: FiniteVec3::try_new([1.5, 65.0, -2.5]).expect("finite pos"),
                    velocity: FiniteVec3::try_new([0.02, 0.2, -0.02]).expect("finite vel"),
                    fuse: 80,
                }),
                DomainPrimedTntSpawnRecord::new(PrimedTntSpawnRecordParts {
                    id: primed_tnt_id(9),
                    dimension: Dimension::DEPTHS,
                    position: FiniteVec3::try_new([-4.5, 70.0, 8.5]).expect("finite pos"),
                    velocity: FiniteVec3::try_new([0.0, 0.16, 0.0]).expect("finite vel"),
                    fuse: 15,
                }),
            ]
            .into_boxed_slice(),
        })
        .expect("valid domain spawn"),
    );

    let state_event = Event::PrimedTntState(
        DomainPrimedTntState::try_new(PrimedTntStateParts {
            server_tick: 43,
            states: vec![DomainPrimedTntStateRecord::new(PrimedTntStateRecordParts {
                id: primed_tnt_id(3),
                position: FiniteVec3::try_new([1.5, 64.5, -2.5]).expect("finite pos"),
                velocity: FiniteVec3::try_new([0.0, -0.08, 0.0]).expect("finite vel"),
                fuse: 79,
            })]
            .into_boxed_slice(),
        })
        .expect("valid domain state"),
    );

    let despawn_event = Event::PrimedTntDespawn(
        DomainPrimedTntDespawn::try_new(PrimedTntDespawnParts {
            server_tick: 44,
            ids: vec![primed_tnt_id(3), primed_tnt_id(9)].into_boxed_slice(),
        })
        .expect("valid domain despawn"),
    );

    let mut codec = ProtocolCodec::new().expect("protocol codec");
    let mut wire = vec![0u8; 4096];
    for event in [spawn_event, state_event, despawn_event] {
        let packet = ServerPacket::try_from(event.clone()).expect("event to server packet");
        let written = codec
            .encode_server_into(&packet, &mut wire)
            .expect("encode server packet");
        let key = packet.key();
        let decoded = codec
            .decode_server(key.state, key.id, &wire[..written])
            .expect("decode server packet");
        let round_tripped = Event::try_from(decoded).expect("server packet to event");
        assert_eq!(round_tripped, event);
    }

    let invalid_float_packet = ServerPacket::PrimedTntState(PrimedTntState {
        server_tick: 1,
        states: vec![PrimedTntStateRecord {
            velocity: [0.0, f32::NAN, 0.0],
            ..state_record_one()
        }],
    });
    assert_eq!(
        Event::try_from(invalid_float_packet),
        Err(ProtocolError::InvalidFloat)
    );

    let empty_despawn_packet = ServerPacket::PrimedTntDespawn(PrimedTntDespawn {
        server_tick: 1,
        ids: Vec::new(),
    });
    assert_eq!(
        Event::try_from(empty_despawn_packet),
        Err(ProtocolError::InvalidRange)
    );
}
