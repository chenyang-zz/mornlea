use domain::blocks::{ANVIL, BLOCK_ID_MAX, SAND};
use domain::{
    Dimension, Event, FallingBlockDespawn as DomainFallingBlockDespawn, FallingBlockDespawnParts,
    FallingBlockId, FallingBlockSpawn as DomainFallingBlockSpawn, FallingBlockSpawnParts,
    FallingBlockSpawnRecord as DomainFallingBlockSpawnRecord, FallingBlockSpawnRecordParts,
    FallingBlockState as DomainFallingBlockState, FallingBlockStateParts,
    FallingBlockStateRecord as DomainFallingBlockStateRecord, FallingBlockStateRecordParts,
    FiniteVec3,
};
use protocol::{
    FALLING_BLOCK_DESPAWN_MAX_WIRE_BYTES, FALLING_BLOCK_DESPAWN_WIRE_BYTES,
    FALLING_BLOCK_ID_WIRE_BYTES, FALLING_BLOCK_SPAWN_MAX_WIRE_BYTES,
    FALLING_BLOCK_SPAWN_WIRE_BYTES, FALLING_BLOCK_STATE_MAX_WIRE_BYTES,
    FALLING_BLOCK_STATE_WIRE_BYTES, FallingBlockDespawn, FallingBlockSpawn,
    FallingBlockSpawnRecord, FallingBlockState, FallingBlockStateRecord, MAX_FALLING_BLOCK_RECORDS,
    ProtocolCodec, ProtocolError, ServerPacket,
};

use crate::support::{RoundTrip, assert_round_trip};

const SENTINEL: u8 = 0xa5;

// 2 records: (id=1, SAND=15, OVERWORLD, pos=[-0.0, 1.0, 2.0], vel=[0.5, -1.25, 0.0]),
// (id=2, ANVIL=1032=0x0408, DEPTHS, pos=[3.0, 4.0, 5.0], vel=[-0.0, 2.0, 3.0]).
const FALLING_BLOCK_SPAWN_WIRE: [u8; 85] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00,
    0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x02,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40,
    0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x40, 0x40,
];

// 2 records: (id=1, pos=[-0.0, 1.0, 2.0], vel=[0.5, -1.25, 0.0]),
// (id=2, pos=[3.0, 4.0, 5.0], vel=[-0.0, 2.0, 3.0]).
const FALLING_BLOCK_STATE_WIRE: [u8; 73] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00,
    0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00, 0x00, 0x00,
    0x80, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x40, 0x40,
];

const FALLING_BLOCK_DESPAWN_WIRE: [u8; 25] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

fn falling_block_id(id: u64) -> FallingBlockId {
    FallingBlockId::try_new(id).expect("nonzero falling block identity")
}

fn spawn_record_one() -> FallingBlockSpawnRecord {
    FallingBlockSpawnRecord {
        id: falling_block_id(1),
        block_state: SAND,
        dimension: Dimension::OVERWORLD,
        position: [-0.0, 1.0, 2.0],
        velocity: [0.5, -1.25, 0.0],
    }
}

fn spawn_record_two() -> FallingBlockSpawnRecord {
    FallingBlockSpawnRecord {
        id: falling_block_id(2),
        block_state: ANVIL,
        dimension: Dimension::DEPTHS,
        position: [3.0, 4.0, 5.0],
        velocity: [-0.0, 2.0, 3.0],
    }
}

fn canonical_spawn() -> FallingBlockSpawn {
    FallingBlockSpawn::new(0, vec![spawn_record_one(), spawn_record_two()])
        .expect("canonical falling block spawn")
}

fn state_record_one() -> FallingBlockStateRecord {
    FallingBlockStateRecord {
        id: falling_block_id(1),
        position: [-0.0, 1.0, 2.0],
        velocity: [0.5, -1.25, 0.0],
    }
}

fn state_record_two() -> FallingBlockStateRecord {
    FallingBlockStateRecord {
        id: falling_block_id(2),
        position: [3.0, 4.0, 5.0],
        velocity: [-0.0, 2.0, 3.0],
    }
}

fn canonical_state() -> FallingBlockState {
    FallingBlockState::new(0, vec![state_record_one(), state_record_two()])
        .expect("canonical falling block state")
}

fn canonical_despawn() -> FallingBlockDespawn {
    FallingBlockDespawn::new(0, vec![falling_block_id(1), falling_block_id(2)])
        .expect("canonical falling block despawn")
}

#[test]
fn falling_block_wire_constants_and_packet_ids_match_contract() {
    assert_eq!(FallingBlockSpawn::PACKET_ID, 32);
    assert_eq!(FallingBlockState::PACKET_ID, 33);
    assert_eq!(FallingBlockDespawn::PACKET_ID, 34);
    assert_eq!(MAX_FALLING_BLOCK_RECORDS, 128);
    assert_eq!(FALLING_BLOCK_ID_WIRE_BYTES, 8);
    assert_eq!(FALLING_BLOCK_SPAWN_WIRE_BYTES, 38);
    assert_eq!(FALLING_BLOCK_STATE_WIRE_BYTES, 32);
    assert_eq!(FALLING_BLOCK_DESPAWN_WIRE_BYTES, 8);
    assert_eq!(FALLING_BLOCK_SPAWN_MAX_WIRE_BYTES, 9 + 128 * 38);
    assert_eq!(FALLING_BLOCK_STATE_MAX_WIRE_BYTES, 9 + 128 * 32);
    assert_eq!(FALLING_BLOCK_DESPAWN_MAX_WIRE_BYTES, 9 + 128 * 8);
}

#[test]
fn falling_block_packets_round_trip_and_preserve_negative_zero_bits() {
    let spawn = canonical_spawn();
    let decoded_spawn = FallingBlockSpawn::decode(&FALLING_BLOCK_SPAWN_WIRE).expect("decode spawn");
    assert_round_trip(RoundTrip {
        label: "falling block spawn",
        noun: "batch",
        payload: &FALLING_BLOCK_SPAWN_WIRE,
        validate: || spawn.validate(),
        encoded_len: || spawn.encoded_len(),
        encode_into: |dst: &mut [u8]| spawn.encode_into(dst),
        encode: || spawn.encode(),
        decode: |payload: &[u8]| FallingBlockSpawn::decode(payload).map(|_| ()),
        re_encode: || decoded_spawn.encode(),
        equals: || decoded_spawn == spawn,
    });
    assert_eq!(decoded_spawn.spawns[0].block_state, SAND);
    assert_eq!(decoded_spawn.spawns[1].block_state, ANVIL);
    assert_eq!(decoded_spawn.spawns[0].dimension, Dimension::OVERWORLD);
    assert_eq!(decoded_spawn.spawns[1].dimension, Dimension::DEPTHS);
    assert_eq!(decoded_spawn.spawns[0].position[0].to_bits(), 0x8000_0000);
    assert_eq!(decoded_spawn.spawns[1].velocity[0].to_bits(), 0x8000_0000);

    let state = canonical_state();
    let decoded_state = FallingBlockState::decode(&FALLING_BLOCK_STATE_WIRE).expect("decode state");
    assert_round_trip(RoundTrip {
        label: "falling block state",
        noun: "batch",
        payload: &FALLING_BLOCK_STATE_WIRE,
        validate: || state.validate(),
        encoded_len: || state.encoded_len(),
        encode_into: |dst: &mut [u8]| state.encode_into(dst),
        encode: || state.encode(),
        decode: |payload: &[u8]| FallingBlockState::decode(payload).map(|_| ()),
        re_encode: || decoded_state.encode(),
        equals: || decoded_state == state,
    });
    assert_eq!(decoded_state.states[0].position[0].to_bits(), 0x8000_0000);
    assert_eq!(decoded_state.states[1].velocity[0].to_bits(), 0x8000_0000);

    let despawn = canonical_despawn();
    let decoded_despawn =
        FallingBlockDespawn::decode(&FALLING_BLOCK_DESPAWN_WIRE).expect("decode despawn");
    assert_round_trip(RoundTrip {
        label: "falling block despawn",
        noun: "batch",
        payload: &FALLING_BLOCK_DESPAWN_WIRE,
        validate: || despawn.validate(),
        encoded_len: || despawn.encoded_len(),
        encode_into: |dst: &mut [u8]| despawn.encode_into(dst),
        encode: || despawn.encode(),
        decode: |payload: &[u8]| FallingBlockDespawn::decode(payload).map(|_| ()),
        re_encode: || decoded_despawn.encode(),
        equals: || decoded_despawn == despawn,
    });
}

#[test]
fn falling_block_spawn_rejects_unregistered_block_state_and_invalid_dimension() {
    for valid_block in [0u16, SAND, ANVIL, BLOCK_ID_MAX - 1] {
        let mut record = spawn_record_one();
        record.block_state = valid_block;
        let encoded = FallingBlockSpawn::new(7, vec![record])
            .expect("registered block")
            .encode()
            .expect("encode registered block");
        let decoded = FallingBlockSpawn::decode(&encoded).expect("decode registered block");
        assert_eq!(decoded.spawns[0].block_state, valid_block);
    }

    for invalid_block in [BLOCK_ID_MAX, BLOCK_ID_MAX + 1, u16::MAX] {
        let mut record = spawn_record_one();
        record.block_state = invalid_block;
        assert_eq!(
            FallingBlockSpawn::new(7, vec![record]),
            Err(ProtocolError::InvalidEnum)
        );
        let raw = FallingBlockSpawn {
            server_tick: 7,
            spawns: vec![record],
        };
        assert_eq!(raw.encode(), Err(ProtocolError::InvalidEnum));

        let mut wire = FALLING_BLOCK_SPAWN_WIRE;
        wire[17..19].copy_from_slice(&invalid_block.to_le_bytes());
        assert_eq!(
            FallingBlockSpawn::decode(&wire),
            Err(ProtocolError::InvalidEnum)
        );
    }

    for raw_dimension in [2i32, -1, 256, i32::MAX] {
        let mut wire = FALLING_BLOCK_SPAWN_WIRE;
        wire[19..23].copy_from_slice(&raw_dimension.to_le_bytes());
        assert_eq!(
            FallingBlockSpawn::decode(&wire),
            Err(ProtocolError::InvalidEnum)
        );
    }
}

#[test]
fn falling_block_packets_reject_non_finite_floats() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut bad_spawn_pos = spawn_record_one();
        bad_spawn_pos.position[1] = bad;
        assert_eq!(
            FallingBlockSpawn::new(0, vec![bad_spawn_pos]),
            Err(ProtocolError::InvalidFloat)
        );
        let mut bad_spawn_vel = spawn_record_one();
        bad_spawn_vel.velocity[2] = bad;
        assert_eq!(
            FallingBlockSpawn::new(0, vec![bad_spawn_vel]),
            Err(ProtocolError::InvalidFloat)
        );

        let mut bad_state_pos = state_record_one();
        bad_state_pos.position[0] = bad;
        assert_eq!(
            FallingBlockState::new(0, vec![bad_state_pos]),
            Err(ProtocolError::InvalidFloat)
        );
        let mut bad_state_vel = state_record_one();
        bad_state_vel.velocity[1] = bad;
        assert_eq!(
            FallingBlockState::new(0, vec![bad_state_vel]),
            Err(ProtocolError::InvalidFloat)
        );

        let mut spawn_wire_pos = FALLING_BLOCK_SPAWN_WIRE;
        spawn_wire_pos[23..27].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert_eq!(
            FallingBlockSpawn::decode(&spawn_wire_pos),
            Err(ProtocolError::InvalidFloat)
        );

        let mut spawn_wire_vel = FALLING_BLOCK_SPAWN_WIRE;
        spawn_wire_vel[35..39].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert_eq!(
            FallingBlockSpawn::decode(&spawn_wire_vel),
            Err(ProtocolError::InvalidFloat)
        );

        let mut state_wire_pos = FALLING_BLOCK_STATE_WIRE;
        state_wire_pos[17..21].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert_eq!(
            FallingBlockState::decode(&state_wire_pos),
            Err(ProtocolError::InvalidFloat)
        );

        let mut state_wire_vel = FALLING_BLOCK_STATE_WIRE;
        state_wire_vel[29..33].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert_eq!(
            FallingBlockState::decode(&state_wire_vel),
            Err(ProtocolError::InvalidFloat)
        );
    }
}

#[test]
fn falling_block_packets_reject_zero_and_non_monotonic_ids() {
    let mut spawn_zero = FALLING_BLOCK_SPAWN_WIRE;
    spawn_zero[9..17].copy_from_slice(&0u64.to_le_bytes());
    assert_eq!(
        FallingBlockSpawn::decode(&spawn_zero),
        Err(ProtocolError::InvalidIdentity)
    );

    let mut state_zero = FALLING_BLOCK_STATE_WIRE;
    state_zero[9..17].copy_from_slice(&0u64.to_le_bytes());
    assert_eq!(
        FallingBlockState::decode(&state_zero),
        Err(ProtocolError::InvalidIdentity)
    );

    let mut despawn_zero = FALLING_BLOCK_DESPAWN_WIRE;
    despawn_zero[9..17].copy_from_slice(&0u64.to_le_bytes());
    assert_eq!(
        FallingBlockDespawn::decode(&despawn_zero),
        Err(ProtocolError::InvalidIdentity)
    );

    assert_eq!(
        FallingBlockSpawn::new(0, vec![spawn_record_one(), spawn_record_one()]),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        FallingBlockSpawn::new(0, vec![spawn_record_two(), spawn_record_one()]),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        FallingBlockState::new(0, vec![state_record_one(), state_record_one()]),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        FallingBlockState::new(0, vec![state_record_two(), state_record_one()]),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        FallingBlockDespawn::new(0, vec![falling_block_id(5), falling_block_id(5)]),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        FallingBlockDespawn::new(0, vec![falling_block_id(5), falling_block_id(4)]),
        Err(ProtocolError::InvalidRange)
    );

    let mut spawn_dup = FALLING_BLOCK_SPAWN_WIRE;
    spawn_dup[47..55].copy_from_slice(&1u64.to_le_bytes());
    assert_eq!(
        FallingBlockSpawn::decode(&spawn_dup),
        Err(ProtocolError::InvalidRange)
    );

    let mut state_rev = FALLING_BLOCK_STATE_WIRE;
    state_rev[9..17].copy_from_slice(&9u64.to_le_bytes());
    state_rev[41..49].copy_from_slice(&2u64.to_le_bytes());
    assert_eq!(
        FallingBlockState::decode(&state_rev),
        Err(ProtocolError::InvalidRange)
    );

    let mut despawn_dup = FALLING_BLOCK_DESPAWN_WIRE;
    despawn_dup[17..25].copy_from_slice(&1u64.to_le_bytes());
    assert_eq!(
        FallingBlockDespawn::decode(&despawn_dup),
        Err(ProtocolError::InvalidRange)
    );
}

#[test]
fn falling_block_batch_count_and_framing_boundaries() {
    assert_eq!(
        FallingBlockSpawn::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        FallingBlockState::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        FallingBlockDespawn::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );

    let full_spawns: Vec<_> = (1..=MAX_FALLING_BLOCK_RECORDS as u64)
        .map(|id| FallingBlockSpawnRecord {
            id: falling_block_id(id),
            ..spawn_record_one()
        })
        .collect();
    let spawn_128 = FallingBlockSpawn::new(10, full_spawns.clone()).expect("128 spawn batch");
    let spawn_128_wire = spawn_128.encode().expect("encode 128 spawns");
    assert_eq!(spawn_128_wire.len(), FALLING_BLOCK_SPAWN_MAX_WIRE_BYTES);
    assert_eq!(
        FallingBlockSpawn::decode(&spawn_128_wire).expect("decode 128 spawns"),
        spawn_128
    );

    let mut over_spawns = full_spawns;
    over_spawns.push(FallingBlockSpawnRecord {
        id: falling_block_id(129),
        ..spawn_record_one()
    });
    assert_eq!(
        FallingBlockSpawn::new(10, over_spawns),
        Err(ProtocolError::InvalidRange)
    );

    let full_states: Vec<_> = (1..=MAX_FALLING_BLOCK_RECORDS as u64)
        .map(|id| FallingBlockStateRecord {
            id: falling_block_id(id),
            ..state_record_one()
        })
        .collect();
    let state_128 = FallingBlockState::new(11, full_states.clone()).expect("128 state batch");
    let state_128_wire = state_128.encode().expect("encode 128 states");
    assert_eq!(state_128_wire.len(), FALLING_BLOCK_STATE_MAX_WIRE_BYTES);
    assert_eq!(
        FallingBlockState::decode(&state_128_wire).expect("decode 128 states"),
        state_128
    );

    let mut over_states = full_states;
    over_states.push(FallingBlockStateRecord {
        id: falling_block_id(129),
        ..state_record_one()
    });
    assert_eq!(
        FallingBlockState::new(11, over_states),
        Err(ProtocolError::InvalidRange)
    );

    let full_ids: Vec<_> = (1..=MAX_FALLING_BLOCK_RECORDS as u64)
        .map(falling_block_id)
        .collect();
    let despawn_128 = FallingBlockDespawn::new(12, full_ids.clone()).expect("128 despawn batch");
    let despawn_128_wire = despawn_128.encode().expect("encode 128 despawns");
    assert_eq!(despawn_128_wire.len(), FALLING_BLOCK_DESPAWN_MAX_WIRE_BYTES);
    assert_eq!(
        FallingBlockDespawn::decode(&despawn_128_wire).expect("decode 128 despawns"),
        despawn_128
    );

    let mut over_ids = full_ids;
    over_ids.push(falling_block_id(129));
    assert_eq!(
        FallingBlockDespawn::new(12, over_ids),
        Err(ProtocolError::InvalidRange)
    );

    for bad_count in [0u8, 129, u8::MAX] {
        let mut s = FALLING_BLOCK_SPAWN_WIRE;
        s[8] = bad_count;
        assert_eq!(
            FallingBlockSpawn::decode(&s),
            Err(ProtocolError::InvalidRange)
        );
        let mut st = FALLING_BLOCK_STATE_WIRE;
        st[8] = bad_count;
        assert_eq!(
            FallingBlockState::decode(&st),
            Err(ProtocolError::InvalidRange)
        );
        let mut d = FALLING_BLOCK_DESPAWN_WIRE;
        d[8] = bad_count;
        assert_eq!(
            FallingBlockDespawn::decode(&d),
            Err(ProtocolError::InvalidRange)
        );
    }

    assert_eq!(
        FallingBlockSpawn::decode(&vec![0u8; FALLING_BLOCK_SPAWN_MAX_WIRE_BYTES + 1]),
        Err(ProtocolError::FrameTooLarge)
    );
    assert_eq!(
        FallingBlockState::decode(&vec![0u8; FALLING_BLOCK_STATE_MAX_WIRE_BYTES + 1]),
        Err(ProtocolError::FrameTooLarge)
    );
    assert_eq!(
        FallingBlockDespawn::decode(&vec![0u8; FALLING_BLOCK_DESPAWN_MAX_WIRE_BYTES + 1]),
        Err(ProtocolError::FrameTooLarge)
    );

    assert_eq!(
        FallingBlockSpawn::decode(&FALLING_BLOCK_SPAWN_WIRE[..FALLING_BLOCK_SPAWN_WIRE.len() - 1]),
        Err(ProtocolError::Truncated)
    );
    assert_eq!(
        FallingBlockState::decode(&FALLING_BLOCK_STATE_WIRE[..FALLING_BLOCK_STATE_WIRE.len() - 1]),
        Err(ProtocolError::Truncated)
    );
    assert_eq!(
        FallingBlockDespawn::decode(
            &FALLING_BLOCK_DESPAWN_WIRE[..FALLING_BLOCK_DESPAWN_WIRE.len() - 1]
        ),
        Err(ProtocolError::Truncated)
    );

    let mut short = vec![SENTINEL; FALLING_BLOCK_SPAWN_WIRE.len() - 1];
    assert_eq!(
        canonical_spawn().encode_into(&mut short),
        Err(ProtocolError::OutputTooSmall {
            needed: FALLING_BLOCK_SPAWN_WIRE.len(),
            available: FALLING_BLOCK_SPAWN_WIRE.len() - 1,
        })
    );
    assert!(short.iter().all(|byte| *byte == SENTINEL));
}

#[test]
fn falling_block_semantic_round_trip_and_boundary_rejection() {
    let spawn_event = Event::FallingBlockSpawn(
        DomainFallingBlockSpawn::try_new(FallingBlockSpawnParts {
            server_tick: 42,
            spawns: vec![
                DomainFallingBlockSpawnRecord::try_new(FallingBlockSpawnRecordParts {
                    id: falling_block_id(3),
                    block_state: SAND,
                    dimension: Dimension::OVERWORLD,
                    position: FiniteVec3::try_new([1.5, 65.0, -2.5]).expect("finite pos"),
                    velocity: FiniteVec3::try_new([0.0, -0.04, 0.0]).expect("finite vel"),
                })
                .expect("valid spawn record"),
                DomainFallingBlockSpawnRecord::try_new(FallingBlockSpawnRecordParts {
                    id: falling_block_id(9),
                    block_state: ANVIL,
                    dimension: Dimension::DEPTHS,
                    position: FiniteVec3::try_new([-4.5, 70.0, 8.5]).expect("finite pos"),
                    velocity: FiniteVec3::try_new([0.0, -0.12, 0.0]).expect("finite vel"),
                })
                .expect("valid spawn record"),
            ]
            .into_boxed_slice(),
        })
        .expect("valid domain spawn"),
    );

    let state_event = Event::FallingBlockState(
        DomainFallingBlockState::try_new(FallingBlockStateParts {
            server_tick: 43,
            states: vec![DomainFallingBlockStateRecord::new(
                FallingBlockStateRecordParts {
                    id: falling_block_id(3),
                    position: FiniteVec3::try_new([1.5, 64.5, -2.5]).expect("finite pos"),
                    velocity: FiniteVec3::try_new([0.0, -0.08, 0.0]).expect("finite vel"),
                },
            )]
            .into_boxed_slice(),
        })
        .expect("valid domain state"),
    );

    let despawn_event = Event::FallingBlockDespawn(
        DomainFallingBlockDespawn::try_new(FallingBlockDespawnParts {
            server_tick: 44,
            ids: vec![falling_block_id(3), falling_block_id(9)].into_boxed_slice(),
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

    let invalid_block_packet = ServerPacket::FallingBlockSpawn(FallingBlockSpawn {
        server_tick: 1,
        spawns: vec![FallingBlockSpawnRecord {
            block_state: BLOCK_ID_MAX,
            ..spawn_record_one()
        }],
    });
    assert_eq!(
        Event::try_from(invalid_block_packet),
        Err(ProtocolError::InvalidEnum)
    );

    let invalid_float_packet = ServerPacket::FallingBlockState(FallingBlockState {
        server_tick: 1,
        states: vec![FallingBlockStateRecord {
            velocity: [0.0, f32::NAN, 0.0],
            ..state_record_one()
        }],
    });
    assert_eq!(
        Event::try_from(invalid_float_packet),
        Err(ProtocolError::InvalidFloat)
    );

    let empty_despawn_packet = ServerPacket::FallingBlockDespawn(FallingBlockDespawn {
        server_tick: 1,
        ids: Vec::new(),
    });
    assert_eq!(
        Event::try_from(empty_despawn_packet),
        Err(ProtocolError::InvalidRange)
    );
}
