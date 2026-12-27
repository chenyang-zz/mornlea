use domain::{Dimension, ProjectileId};
use protocol::{
    MAX_PROJECTILE_RECORDS, PROJECTILE_DESPAWN_MAX_WIRE_BYTES, PROJECTILE_DESPAWN_WIRE_BYTES,
    PROJECTILE_KIND_ARROW, PROJECTILE_KIND_SHARD, PROJECTILE_SPAWN_MAX_WIRE_BYTES,
    PROJECTILE_SPAWN_WIRE_BYTES, PROJECTILE_STATE_MAX_WIRE_BYTES, PROJECTILE_STATE_WIRE_BYTES,
    ProjectileDespawn, ProjectileSpawn, ProjectileSpawnRecord, ProjectileState,
    ProjectileStateRecord, ProtocolError,
};

const SENTINEL: u8 = 0xa5;

const PROJECTILE_SPAWN_WIRE: [u8; 83] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00,
    0x00, 0x40, 0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00,
    0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x40, 0x00,
    0x00, 0x40, 0x40,
];

const PROJECTILE_STATE_WIRE: [u8; 49] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x02, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0,
    0x40,
];

const PROJECTILE_DESPAWN_WIRE: [u8; 25] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

fn projectile_id(id: u64) -> ProjectileId {
    ProjectileId::try_new(id).expect("reviewed nonzero projectile identity")
}

fn spawn_record_one() -> ProjectileSpawnRecord {
    ProjectileSpawnRecord {
        id: projectile_id(1),
        kind: PROJECTILE_KIND_SHARD,
        dimension: Dimension::OVERWORLD,
        position: [-0.0, 1.0, 2.0],
        velocity: [0.5, -1.25, 0.0],
    }
}

fn spawn_record_two() -> ProjectileSpawnRecord {
    ProjectileSpawnRecord {
        id: projectile_id(2),
        kind: PROJECTILE_KIND_ARROW,
        dimension: Dimension::DEPTHS,
        position: [3.0, 4.0, 5.0],
        velocity: [-0.0, 2.0, 3.0],
    }
}

fn canonical_spawn() -> ProjectileSpawn {
    ProjectileSpawn::new(0, vec![spawn_record_one(), spawn_record_two()])
        .expect("the canonical batch is valid")
}

fn state_record_one() -> ProjectileStateRecord {
    ProjectileStateRecord {
        id: projectile_id(1),
        position: [-0.0, 1.0, 2.0],
    }
}

fn state_record_two() -> ProjectileStateRecord {
    ProjectileStateRecord {
        id: projectile_id(2),
        position: [3.0, 4.0, 5.0],
    }
}

fn canonical_state() -> ProjectileState {
    ProjectileState::new(0, vec![state_record_one(), state_record_two()])
        .expect("the canonical batch is valid")
}

fn canonical_despawn() -> ProjectileDespawn {
    ProjectileDespawn::new(0, vec![projectile_id(1), projectile_id(2)])
        .expect("the canonical batch is valid")
}

fn full_spawn() -> ProjectileSpawn {
    let spawns: Vec<ProjectileSpawnRecord> = (1..=MAX_PROJECTILE_RECORDS as u64)
        .map(|id| ProjectileSpawnRecord {
            id: projectile_id(id),
            ..spawn_record_one()
        })
        .collect();
    ProjectileSpawn::new(0, spawns).expect("the full batch is valid")
}

fn full_state() -> ProjectileState {
    let states: Vec<ProjectileStateRecord> = (1..=MAX_PROJECTILE_RECORDS as u64)
        .map(|id| ProjectileStateRecord {
            id: projectile_id(id),
            ..state_record_one()
        })
        .collect();
    ProjectileState::new(0, states).expect("the full batch is valid")
}

fn full_despawn() -> ProjectileDespawn {
    let ids: Vec<ProjectileId> = (1..=MAX_PROJECTILE_RECORDS as u64)
        .map(projectile_id)
        .collect();
    ProjectileDespawn::new(0, ids).expect("the full batch is valid")
}

fn projectile_spawn_bytes(tick: u64, records: &[ProjectileSpawnRecord]) -> Vec<u8> {
    let mut wire = Vec::with_capacity(9 + records.len() * PROJECTILE_SPAWN_WIRE_BYTES);
    wire.extend_from_slice(&tick.to_le_bytes());
    wire.push(records.len() as u8);
    for record in records {
        wire.extend_from_slice(&record.id.get().to_le_bytes());
        wire.push(record.kind);
        wire.extend_from_slice(&i32::from(record.dimension.get()).to_le_bytes());
        for value in record.position {
            wire.extend_from_slice(&value.to_bits().to_le_bytes());
        }
        for value in record.velocity {
            wire.extend_from_slice(&value.to_bits().to_le_bytes());
        }
    }
    wire
}

fn projectile_state_bytes(tick: u64, records: &[ProjectileStateRecord]) -> Vec<u8> {
    let mut wire = Vec::with_capacity(9 + records.len() * PROJECTILE_STATE_WIRE_BYTES);
    wire.extend_from_slice(&tick.to_le_bytes());
    wire.push(records.len() as u8);
    for record in records {
        wire.extend_from_slice(&record.id.get().to_le_bytes());
        for value in record.position {
            wire.extend_from_slice(&value.to_bits().to_le_bytes());
        }
    }
    wire
}

fn projectile_despawn_bytes(tick: u64, ids: &[ProjectileId]) -> Vec<u8> {
    let mut wire = Vec::with_capacity(9 + ids.len() * PROJECTILE_DESPAWN_WIRE_BYTES);
    wire.extend_from_slice(&tick.to_le_bytes());
    wire.push(ids.len() as u8);
    for id in ids {
        wire.extend_from_slice(&id.get().to_le_bytes());
    }
    wire
}

fn assert_round_trip(
    label: &str,
    payload: &[u8],
    validate: impl FnOnce() -> Result<(), ProtocolError>,
    encoded_len: impl FnOnce() -> Result<usize, ProtocolError>,
    encode_into: impl Fn(&mut [u8]) -> Result<usize, ProtocolError>,
    encode: impl FnOnce() -> Result<Vec<u8>, ProtocolError>,
    decode: impl Fn(&[u8]) -> Result<(), ProtocolError>,
    re_encode: impl FnOnce() -> Result<Vec<u8>, ProtocolError>,
    equals: impl FnOnce() -> bool,
) {
    validate().unwrap_or_else(|err| panic!("{label}: valid batch fails validation: {err:?}"));
    let length = encoded_len().unwrap_or_else(|err| panic!("{label}: encoded_len fails: {err:?}"));
    assert_eq!(
        length,
        payload.len(),
        "{label}: encoded_len disagrees with the reviewed payload"
    );

    let mut exact = vec![0u8; length];
    let written =
        encode_into(&mut exact).unwrap_or_else(|err| panic!("{label}: encode_into fails: {err:?}"));
    assert_eq!(
        written, length,
        "{label}: encode_into reports a short write"
    );
    assert_eq!(
        exact, payload,
        "{label}: encode_into published unexpected bytes"
    );

    let mut padded = vec![SENTINEL; length + 3];
    let written = encode_into(&mut padded)
        .unwrap_or_else(|err| panic!("{label}: padded encode_into fails: {err:?}"));
    assert_eq!(
        written, length,
        "{label}: padded write reports a short length"
    );
    assert_eq!(
        &padded[..length],
        payload,
        "{label}: padded prefix differs from the reviewed payload"
    );
    assert!(
        padded[length..].iter().all(|byte| *byte == SENTINEL),
        "{label}: padded write touched bytes beyond the record"
    );

    let allocated = encode().unwrap_or_else(|err| panic!("{label}: encode fails: {err:?}"));
    assert_eq!(
        allocated, payload,
        "{label}: encode disagrees with encode_into"
    );

    decode(payload).unwrap_or_else(|err| panic!("{label}: decode fails: {err:?}"));
    assert!(
        equals(),
        "{label}: decoded batch differs from the encoded one"
    );
    let reencoded = re_encode().unwrap_or_else(|err| panic!("{label}: re-encode fails: {err:?}"));
    assert_eq!(
        reencoded, payload,
        "{label}: re-encoded payload differs from the reviewed bytes"
    );
}

#[test]
fn projectile_spawn_round_trips_through_the_fallible_surface() {
    let spawn = canonical_spawn();
    let decoded = ProjectileSpawn::decode(&PROJECTILE_SPAWN_WIRE).expect("decode");
    assert_round_trip(
        "projectile spawn",
        &PROJECTILE_SPAWN_WIRE,
        || spawn.validate(),
        || spawn.encoded_len(),
        |dst| spawn.encode_into(dst),
        || spawn.encode(),
        |payload| ProjectileSpawn::decode(payload).map(|_| ()),
        || decoded.encode(),
        || decoded == spawn,
    );
    assert_eq!(
        PROJECTILE_SPAWN_WIRE.len(),
        8 + 1 + 2 * PROJECTILE_SPAWN_WIRE_BYTES
    );
    assert_eq!(decoded.server_tick, 0);
    assert_eq!(decoded.spawns.len(), 2);
    assert_eq!(decoded.spawns[0].id.get(), 1);
    assert_eq!(decoded.spawns[1].id.get(), 2);
    assert_eq!(decoded.spawns[0].kind, PROJECTILE_KIND_SHARD);
    assert_eq!(decoded.spawns[0].dimension, Dimension::OVERWORLD);
    assert_eq!(decoded.spawns[1].kind, PROJECTILE_KIND_ARROW);
    assert_eq!(decoded.spawns[1].dimension, Dimension::DEPTHS);
}

#[test]
fn projectile_state_round_trips_through_the_fallible_surface() {
    let state = canonical_state();
    let decoded = ProjectileState::decode(&PROJECTILE_STATE_WIRE).expect("decode");
    assert_round_trip(
        "projectile state",
        &PROJECTILE_STATE_WIRE,
        || state.validate(),
        || state.encoded_len(),
        |dst| state.encode_into(dst),
        || state.encode(),
        |payload| ProjectileState::decode(payload).map(|_| ()),
        || decoded.encode(),
        || decoded == state,
    );
    assert_eq!(
        PROJECTILE_STATE_WIRE.len(),
        8 + 1 + 2 * PROJECTILE_STATE_WIRE_BYTES
    );
    assert_eq!(decoded.server_tick, 0);
    assert_eq!(decoded.states.len(), 2);
    assert_eq!(decoded.states[0].id.get(), 1);
    assert_eq!(decoded.states[1].id.get(), 2);
}

#[test]
fn projectile_despawn_round_trips_through_the_fallible_surface() {
    let despawn = canonical_despawn();
    let decoded = ProjectileDespawn::decode(&PROJECTILE_DESPAWN_WIRE).expect("decode");
    assert_round_trip(
        "projectile despawn",
        &PROJECTILE_DESPAWN_WIRE,
        || despawn.validate(),
        || despawn.encoded_len(),
        |dst| despawn.encode_into(dst),
        || despawn.encode(),
        |payload| ProjectileDespawn::decode(payload).map(|_| ()),
        || decoded.encode(),
        || decoded == despawn,
    );
    assert_eq!(
        PROJECTILE_DESPAWN_WIRE.len(),
        8 + 1 + 2 * PROJECTILE_DESPAWN_WIRE_BYTES
    );
    assert_eq!(decoded.server_tick, 0);
    assert_eq!(decoded.ids, vec![projectile_id(1), projectile_id(2)]);
}

#[test]
fn projectile_kind_and_dimension_are_independent_on_the_wire() {
    for kind in [PROJECTILE_KIND_SHARD, PROJECTILE_KIND_ARROW] {
        for dimension in [Dimension::OVERWORLD, Dimension::DEPTHS] {
            let record = ProjectileSpawnRecord {
                kind,
                dimension,
                ..spawn_record_one()
            };
            assert!(
                ProjectileSpawn::new(0, vec![record]).is_ok(),
                "kind {kind} in dimension {dimension:?} is refused"
            );
            let wire = projectile_spawn_bytes(0, &[record]);
            assert!(
                ProjectileSpawn::decode(&wire).is_ok(),
                "kind {kind} in dimension {dimension:?} does not decode"
            );
        }
    }
}

#[test]
fn projectile_state_carries_only_identity_and_position() {
    assert_eq!(PROJECTILE_STATE_WIRE_BYTES, 8 + 12);
    assert_eq!(
        PROJECTILE_SPAWN_WIRE_BYTES - PROJECTILE_STATE_WIRE_BYTES,
        1 + 4 + 12,
        "the state record is the spawn record minus kind, dimension and velocity"
    );
    assert_eq!(PROJECTILE_DESPAWN_WIRE_BYTES, 8);
    assert_eq!(PROJECTILE_STATE_WIRE.len(), 9 + 2 * 20);

    assert_eq!(&PROJECTILE_STATE_WIRE[17..21], &[0x00, 0x00, 0x00, 0x80]);
    assert_eq!(&PROJECTILE_SPAWN_WIRE[22..26], &[0x00, 0x00, 0x00, 0x80]);
    assert_eq!(&PROJECTILE_STATE_WIRE[45..49], &[0x00, 0x00, 0xa0, 0x40]);
}

#[test]
fn projectile_kind_is_a_closed_match() {
    for kind in [PROJECTILE_KIND_SHARD, PROJECTILE_KIND_ARROW] {
        let mut record = spawn_record_one();
        record.kind = kind;
        assert!(ProjectileSpawn::new(0, vec![record]).is_ok());
    }
    for kind in [2u8, 3, 0xff] {
        let mut record = spawn_record_one();
        record.kind = kind;
        assert_eq!(
            ProjectileSpawn::new(0, vec![record]),
            Err(ProtocolError::InvalidEnum),
            "kind {kind} is refused at the enum boundary"
        );
    }

    let mut kind_two = PROJECTILE_SPAWN_WIRE;
    kind_two[9 + 8] = 2;
    assert_eq!(
        ProjectileSpawn::decode(&kind_two),
        Err(ProtocolError::InvalidEnum)
    );
}

#[test]
fn projectile_records_preserve_negative_zero_pose_bits() {
    let spawn = canonical_spawn();
    assert_eq!(spawn.spawns[0].position[0].to_bits(), 0x8000_0000);
    assert_eq!(spawn.spawns[1].velocity[0].to_bits(), 0x8000_0000);
    let decoded = ProjectileSpawn::decode(&spawn.encode().expect("encode")).expect("decode");
    assert_eq!(decoded.spawns[0].position[0].to_bits(), 0x8000_0000);
    assert_eq!(decoded.spawns[1].velocity[0].to_bits(), 0x8000_0000);

    let state = canonical_state();
    assert_eq!(state.states[0].position[0].to_bits(), 0x8000_0000);
    let decoded = ProjectileState::decode(&state.encode().expect("encode")).expect("decode");
    assert_eq!(decoded.states[0].position[0].to_bits(), 0x8000_0000);

    let mut spawn_pose = projectile_spawn_bytes(0, &[spawn_record_one()]);
    spawn_pose[22..26].copy_from_slice(&f32::NAN.to_bits().to_le_bytes());
    assert_eq!(
        ProjectileSpawn::decode(&spawn_pose),
        Err(ProtocolError::InvalidFloat)
    );
    let mut spawn_velocity = projectile_spawn_bytes(0, &[spawn_record_one()]);
    spawn_velocity[34..38].copy_from_slice(&f32::INFINITY.to_bits().to_le_bytes());
    assert_eq!(
        ProjectileSpawn::decode(&spawn_velocity),
        Err(ProtocolError::InvalidFloat)
    );
    let mut state_pose = projectile_state_bytes(0, &[state_record_one()]);
    state_pose[17..21].copy_from_slice(&f32::NAN.to_bits().to_le_bytes());
    assert_eq!(
        ProjectileState::decode(&state_pose),
        Err(ProtocolError::InvalidFloat)
    );
    let mut non_finite = canonical_spawn();
    non_finite.spawns[0].velocity = [f32::NAN, 0.0, 0.0];
    assert_eq!(non_finite.encode(), Err(ProtocolError::InvalidFloat));
    let mut non_finite_state = canonical_state();
    non_finite_state.states[0].position = [f32::NAN, 1.0, 2.0];
    assert_eq!(non_finite_state.encode(), Err(ProtocolError::InvalidFloat));
}

#[test]
fn projectile_count_bound_fires_before_the_record_rule() {
    for count in [0u8, 129, 0xff] {
        let mut short = PROJECTILE_SPAWN_WIRE.to_vec();
        short[8] = count;
        short.truncate(20);
        assert_eq!(
            ProjectileSpawn::decode(&short),
            Err(ProtocolError::InvalidRange),
            "spawn count {count} is refused at the count bound"
        );
        let mut short_state = PROJECTILE_STATE_WIRE.to_vec();
        short_state[8] = count;
        short_state.truncate(20);
        assert_eq!(
            ProjectileState::decode(&short_state),
            Err(ProtocolError::InvalidRange),
            "state count {count} is refused at the count bound"
        );
        let mut short_despawn = PROJECTILE_DESPAWN_WIRE.to_vec();
        short_despawn[8] = count;
        short_despawn.truncate(20);
        assert_eq!(
            ProjectileDespawn::decode(&short_despawn),
            Err(ProtocolError::InvalidRange),
            "despawn count {count} is refused at the count bound"
        );
        let mut full = PROJECTILE_SPAWN_WIRE;
        full[8] = count;
        assert_eq!(
            ProjectileSpawn::decode(&full),
            Err(ProtocolError::InvalidRange)
        );
    }

    let mut mismatched = PROJECTILE_DESPAWN_WIRE;
    mismatched[8] = 3;
    assert_eq!(
        ProjectileDespawn::decode(&mismatched),
        Err(ProtocolError::Truncated)
    );
    let mut mismatched_state = PROJECTILE_STATE_WIRE;
    mismatched_state[8] = 3;
    assert_eq!(
        ProjectileState::decode(&mismatched_state),
        Err(ProtocolError::Truncated)
    );
    let mut mismatched_spawn = PROJECTILE_SPAWN_WIRE;
    mismatched_spawn[8] = 3;
    assert_eq!(
        ProjectileSpawn::decode(&mismatched_spawn),
        Err(ProtocolError::Truncated)
    );

    assert_eq!(
        ProjectileSpawn::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        ProjectileState::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        ProjectileDespawn::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );
    let over: Vec<ProjectileId> = (1..=MAX_PROJECTILE_RECORDS as u64 + 1)
        .map(projectile_id)
        .collect();
    assert_eq!(
        ProjectileDespawn::new(0, over),
        Err(ProtocolError::InvalidRange)
    );
}

#[test]
fn projectile_batches_admit_the_full_record_ceiling() {
    let spawn = full_spawn();
    assert_eq!(spawn.spawns.len(), MAX_PROJECTILE_RECORDS as usize);
    assert_eq!(
        spawn.encoded_len().expect("encoded_len"),
        8 + 1 + MAX_PROJECTILE_RECORDS as usize * PROJECTILE_SPAWN_WIRE_BYTES
    );
    let spawn_wire = spawn.encode().expect("encode the full spawn batch");
    assert_eq!(spawn_wire.len(), 9 + 128 * 37);
    assert_eq!(
        ProjectileSpawn::decode(&spawn_wire).expect("decode the full spawn batch"),
        spawn
    );
    let mut over = spawn.clone();
    over.spawns.push(ProjectileSpawnRecord {
        id: projectile_id(129),
        ..spawn_record_one()
    });
    assert_eq!(over.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(over.encoded_len(), Err(ProtocolError::InvalidRange));
    assert_eq!(over.encode(), Err(ProtocolError::InvalidRange));

    let state = full_state();
    assert_eq!(state.states.len(), MAX_PROJECTILE_RECORDS as usize);
    assert_eq!(
        state.encoded_len().expect("encoded_len"),
        8 + 1 + MAX_PROJECTILE_RECORDS as usize * PROJECTILE_STATE_WIRE_BYTES
    );
    let state_wire = state.encode().expect("encode the full state batch");
    assert_eq!(state_wire.len(), 9 + 128 * 20);
    assert_eq!(
        ProjectileState::decode(&state_wire).expect("decode the full state batch"),
        state
    );
    let mut over_state = state.clone();
    over_state.states.push(ProjectileStateRecord {
        id: projectile_id(129),
        ..state_record_one()
    });
    assert_eq!(over_state.validate(), Err(ProtocolError::InvalidRange));

    let despawn = full_despawn();
    assert_eq!(despawn.ids.len(), MAX_PROJECTILE_RECORDS as usize);
    assert_eq!(
        despawn.encoded_len().expect("encoded_len"),
        8 + 1 + MAX_PROJECTILE_RECORDS as usize * PROJECTILE_DESPAWN_WIRE_BYTES
    );
    let despawn_wire = despawn.encode().expect("encode the full despawn batch");
    assert_eq!(despawn_wire.len(), 9 + 128 * 8);
    assert_eq!(
        ProjectileDespawn::decode(&despawn_wire).expect("decode the full despawn batch"),
        despawn
    );
    let mut over_despawn = despawn.clone();
    over_despawn.ids.push(projectile_id(129));
    assert_eq!(over_despawn.validate(), Err(ProtocolError::InvalidRange));

    assert_eq!(PROJECTILE_SPAWN_MAX_WIRE_BYTES, 9 + 128 * 37);
    assert_eq!(PROJECTILE_STATE_MAX_WIRE_BYTES, 9 + 128 * 20);
    assert_eq!(PROJECTILE_DESPAWN_MAX_WIRE_BYTES, 9 + 128 * 8);
}

#[test]
fn projectile_records_are_strictly_ordered_by_identity() {
    let duplicate_spawn = ProjectileSpawn::new(0, vec![spawn_record_one(), spawn_record_one()]);
    assert_eq!(
        duplicate_spawn,
        Err(ProtocolError::InvalidRange),
        "a duplicate identity is refused"
    );
    let reversed_spawn = ProjectileSpawn::new(0, vec![spawn_record_two(), spawn_record_one()]);
    assert_eq!(reversed_spawn, Err(ProtocolError::InvalidRange));

    let duplicate_state = ProjectileState::new(0, vec![state_record_one(), state_record_one()]);
    assert_eq!(duplicate_state, Err(ProtocolError::InvalidRange));
    let reversed_state = ProjectileState::new(0, vec![state_record_two(), state_record_one()]);
    assert_eq!(reversed_state, Err(ProtocolError::InvalidRange));

    let duplicate_despawn = ProjectileDespawn::new(0, vec![projectile_id(1), projectile_id(1)]);
    assert_eq!(duplicate_despawn, Err(ProtocolError::InvalidRange));
    let reversed_despawn = ProjectileDespawn::new(0, vec![projectile_id(2), projectile_id(1)]);
    assert_eq!(reversed_despawn, Err(ProtocolError::InvalidRange));

    let mut duplicate_wire = PROJECTILE_DESPAWN_WIRE;
    duplicate_wire[17..25].copy_from_slice(&1u64.to_le_bytes());
    assert_eq!(
        ProjectileDespawn::decode(&duplicate_wire),
        Err(ProtocolError::InvalidRange)
    );
    let reversed_wire = projectile_despawn_bytes(0, &[projectile_id(2), projectile_id(1)]);
    assert_eq!(
        ProjectileDespawn::decode(&reversed_wire),
        Err(ProtocolError::InvalidRange)
    );
    let wide = projectile_despawn_bytes(0, &[projectile_id(u64::MAX - 1), projectile_id(u64::MAX)]);
    assert_eq!(
        ProjectileDespawn::decode(&wide).map(|batch| batch.ids.len()),
        Ok(2)
    );
}

#[test]
fn projectile_spawn_dimension_is_matched_against_the_known_ids() {
    for (raw, expect_ok) in [
        (0i32, true),
        (1, true),
        (2, false),
        (256, false),
        (-1, false),
    ] {
        let mut wire = PROJECTILE_SPAWN_WIRE;
        wire[18..22].copy_from_slice(&raw.to_le_bytes());
        let decoded = ProjectileSpawn::decode(&wire);
        if expect_ok {
            assert!(decoded.is_ok(), "dimension {raw} is admitted");
        } else {
            assert_eq!(
                decoded,
                Err(ProtocolError::InvalidEnum),
                "dimension {raw} is refused at the enum boundary"
            );
        }
    }
}

#[test]
fn projectile_spawn_invalid_value_wins_over_short_capacity() {
    let mut over_kind = spawn_record_one();
    over_kind.kind = 2;
    let mut reversed = canonical_spawn();
    reversed.spawns.reverse();
    let mut duplicate = canonical_spawn();
    duplicate.spawns.push(spawn_record_one());
    let mut empty = canonical_spawn();
    empty.spawns.clear();

    let cases: Vec<(
        &str,
        ProtocolError,
        usize,
        Vec<Box<dyn Fn(&mut [u8]) -> Result<usize, ProtocolError>>>,
    )> = vec![
        (
            "spawn kind is outside the closed set",
            ProtocolError::InvalidEnum,
            PROJECTILE_SPAWN_WIRE.len(),
            vec![Box::new(move |dst: &mut [u8]| {
                ProjectileSpawn {
                    server_tick: 0,
                    spawns: vec![over_kind],
                }
                .encode_into(dst)
            })],
        ),
        (
            "spawn records are descending",
            ProtocolError::InvalidRange,
            PROJECTILE_SPAWN_WIRE.len(),
            vec![Box::new(move |dst: &mut [u8]| reversed.encode_into(dst))],
        ),
        (
            "spawn batch carries a duplicate",
            ProtocolError::InvalidRange,
            8 + 1 + 3 * PROJECTILE_SPAWN_WIRE_BYTES,
            vec![Box::new(move |dst: &mut [u8]| duplicate.encode_into(dst))],
        ),
        (
            "spawn batch is empty",
            ProtocolError::InvalidRange,
            8 + 1,
            vec![Box::new(move |dst: &mut [u8]| empty.encode_into(dst))],
        ),
    ];

    for (label, error, needed, encoders) in cases {
        for encode_into in &encoders {
            for available in [0usize, needed - 1, needed] {
                let mut dst = vec![SENTINEL; available];
                assert_eq!(
                    encode_into(&mut dst),
                    Err(error),
                    "{label}: a destination of {available} bytes masks the value error"
                );
                assert!(
                    dst.iter().all(|byte| *byte == SENTINEL),
                    "{label}: a destination of {available} bytes was modified on a value refusal"
                );
            }
            let mut exact = vec![0u8; needed];
            assert_eq!(
                encode_into(&mut exact),
                Err(error),
                "{label}: the exact destination still refuses the value error"
            );
        }
    }
}

#[test]
fn projectile_state_invalid_value_wins_over_short_capacity() {
    let mut non_finite = state_record_one();
    non_finite.position = [f32::NAN, 1.0, 2.0];
    let mut duplicate = canonical_state();
    duplicate.states.push(state_record_one());
    let mut reversed = canonical_state();
    reversed.states.reverse();
    let mut empty = canonical_state();
    empty.states.clear();

    let cases: Vec<(
        &str,
        ProtocolError,
        usize,
        Box<dyn Fn(&mut [u8]) -> Result<usize, ProtocolError>>,
    )> = vec![
        (
            "state position is not finite",
            ProtocolError::InvalidFloat,
            PROJECTILE_STATE_WIRE.len(),
            Box::new(move |dst: &mut [u8]| {
                let mut batch = canonical_state();
                batch.states[0] = non_finite;
                batch.encode_into(dst)
            }),
        ),
        (
            "state batch carries a duplicate",
            ProtocolError::InvalidRange,
            8 + 1 + 3 * PROJECTILE_STATE_WIRE_BYTES,
            Box::new(move |dst: &mut [u8]| duplicate.encode_into(dst)),
        ),
        (
            "state batch is descending",
            ProtocolError::InvalidRange,
            8 + 1 + 2 * PROJECTILE_STATE_WIRE_BYTES,
            Box::new(move |dst: &mut [u8]| reversed.encode_into(dst)),
        ),
        (
            "state batch is empty",
            ProtocolError::InvalidRange,
            8 + 1,
            Box::new(move |dst: &mut [u8]| empty.encode_into(dst)),
        ),
    ];

    for (label, error, needed, encode_into) in cases {
        for available in [0usize, needed - 1, needed] {
            let mut dst = vec![SENTINEL; available];
            assert_eq!(
                encode_into(&mut dst),
                Err(error),
                "{label}: a destination of {available} bytes masks the value error"
            );
            assert!(
                dst.iter().all(|byte| *byte == SENTINEL),
                "{label}: a destination of {available} bytes was modified on a value refusal"
            );
        }
        let mut exact = vec![0u8; needed];
        assert_eq!(
            encode_into(&mut exact),
            Err(error),
            "{label}: the exact destination still refuses the value error"
        );
    }
}

#[test]
fn projectile_despawn_invalid_value_wins_over_short_capacity() {
    let mut duplicate = canonical_despawn();
    duplicate.ids.push(projectile_id(2));
    let mut reversed = canonical_despawn();
    reversed.ids.reverse();
    let mut empty = canonical_despawn();
    empty.ids.clear();

    let cases: Vec<(
        &str,
        ProtocolError,
        usize,
        Box<dyn Fn(&mut [u8]) -> Result<usize, ProtocolError>>,
    )> = vec![
        (
            "despawn batch carries a duplicate",
            ProtocolError::InvalidRange,
            8 + 1 + 3 * PROJECTILE_DESPAWN_WIRE_BYTES,
            Box::new(move |dst: &mut [u8]| duplicate.encode_into(dst)),
        ),
        (
            "despawn batch is descending",
            ProtocolError::InvalidRange,
            8 + 1 + 2 * PROJECTILE_DESPAWN_WIRE_BYTES,
            Box::new(move |dst: &mut [u8]| reversed.encode_into(dst)),
        ),
        (
            "despawn batch is empty",
            ProtocolError::InvalidRange,
            8 + 1,
            Box::new(move |dst: &mut [u8]| empty.encode_into(dst)),
        ),
    ];

    for (label, error, needed, encode_into) in cases {
        for available in [0usize, needed - 1, needed] {
            let mut dst = vec![SENTINEL; available];
            assert_eq!(
                encode_into(&mut dst),
                Err(error),
                "{label}: a destination of {available} bytes masks the value error"
            );
            assert!(
                dst.iter().all(|byte| *byte == SENTINEL),
                "{label}: a destination of {available} bytes was modified on a value refusal"
            );
        }
        let mut exact = vec![0u8; needed];
        assert_eq!(
            encode_into(&mut exact),
            Err(error),
            "{label}: the exact destination still refuses the value error"
        );
    }
}

#[test]
fn projectile_mutated_public_fields_are_never_published() {
    let mut kind_two = canonical_spawn();
    kind_two.spawns[0].kind = 2;
    assert_eq!(kind_two.validate(), Err(ProtocolError::InvalidEnum));
    assert_eq!(kind_two.encoded_len(), Err(ProtocolError::InvalidEnum));
    assert_eq!(kind_two.encode(), Err(ProtocolError::InvalidEnum));

    let mut non_finite = canonical_spawn();
    non_finite.spawns[0].velocity = [f32::NAN, 0.0, 0.0];
    assert_eq!(non_finite.validate(), Err(ProtocolError::InvalidFloat));
    assert_eq!(non_finite.encoded_len(), Err(ProtocolError::InvalidFloat));
    assert_eq!(non_finite.encode(), Err(ProtocolError::InvalidFloat));

    let mut reversed = canonical_spawn();
    reversed.spawns.reverse();
    assert_eq!(reversed.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(reversed.encoded_len(), Err(ProtocolError::InvalidRange));
    assert_eq!(reversed.encode(), Err(ProtocolError::InvalidRange));

    let mut duplicate = canonical_state();
    duplicate.states.push(state_record_one());
    assert_eq!(duplicate.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(duplicate.encoded_len(), Err(ProtocolError::InvalidRange));
    assert_eq!(duplicate.encode(), Err(ProtocolError::InvalidRange));

    let mut non_finite_state = canonical_state();
    non_finite_state.states[0].position = [f32::NAN, 1.0, 2.0];
    assert_eq!(non_finite_state.encode(), Err(ProtocolError::InvalidFloat));

    let mut over = full_despawn();
    over.ids.push(projectile_id(129));
    assert_eq!(over.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(over.encode(), Err(ProtocolError::InvalidRange));

    let mut empty = canonical_despawn();
    empty.ids.clear();
    assert_eq!(empty.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(empty.encoded_len(), Err(ProtocolError::InvalidRange));
    assert_eq!(empty.encode(), Err(ProtocolError::InvalidRange));
}

#[test]
fn projectile_decode_rejects_every_proper_truncation() {
    for cut in 0..PROJECTILE_SPAWN_WIRE.len() {
        let error = ProjectileSpawn::decode(&PROJECTILE_SPAWN_WIRE[..cut])
            .err()
            .unwrap_or_else(|| panic!("spawn: truncation at {cut} bytes decoded"));
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "spawn: truncation at {cut} bytes reports {error:?}"
        );
    }
    for cut in 0..PROJECTILE_STATE_WIRE.len() {
        let error = ProjectileState::decode(&PROJECTILE_STATE_WIRE[..cut])
            .err()
            .unwrap_or_else(|| panic!("state: truncation at {cut} bytes decoded"));
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "state: truncation at {cut} bytes reports {error:?}"
        );
    }
    for cut in 0..PROJECTILE_DESPAWN_WIRE.len() {
        let error = ProjectileDespawn::decode(&PROJECTILE_DESPAWN_WIRE[..cut])
            .err()
            .unwrap_or_else(|| panic!("despawn: truncation at {cut} bytes decoded"));
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "despawn: truncation at {cut} bytes reports {error:?}"
        );
    }

    let spawn = full_spawn().encode().expect("encode the full spawn batch");
    for cut in [10usize, 9 + 37, 9 + 2 * 37 - 1, 9 + 128 * 37 - 1] {
        let error = ProjectileSpawn::decode(&spawn[..cut])
            .err()
            .unwrap_or_else(|| panic!("full spawn: truncation at {cut} bytes decoded"));
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "full spawn: truncation at {cut} bytes reports {error:?}"
        );
    }
    let state = full_state().encode().expect("encode the full state batch");
    for cut in [10usize, 9 + 20, 9 + 2 * 20 - 1, 9 + 128 * 20 - 1] {
        let error = ProjectileState::decode(&state[..cut])
            .err()
            .unwrap_or_else(|| panic!("full state: truncation at {cut} bytes decoded"));
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "full state: truncation at {cut} bytes reports {error:?}"
        );
    }
}

#[test]
fn projectile_decode_rejects_one_trailing_byte() {
    let mut spawn = PROJECTILE_SPAWN_WIRE.to_vec();
    spawn.push(0x00);
    assert_eq!(
        ProjectileSpawn::decode(&spawn),
        Err(ProtocolError::Truncated),
        "a padded spawn payload reports the truncation boundary"
    );
    let mut state = PROJECTILE_STATE_WIRE.to_vec();
    state.push(0x00);
    assert_eq!(
        ProjectileState::decode(&state),
        Err(ProtocolError::Truncated),
        "a padded state payload reports the truncation boundary"
    );
    let mut despawn = PROJECTILE_DESPAWN_WIRE.to_vec();
    despawn.push(0x00);
    assert_eq!(
        ProjectileDespawn::decode(&despawn),
        Err(ProtocolError::Truncated),
        "a padded despawn payload reports the truncation boundary"
    );
}

#[test]
fn projectile_decode_refuses_an_over_ceiling_payload_before_any_read() {
    let mut spawn = full_spawn().encode().expect("encode the full spawn batch");
    assert_eq!(spawn.len(), PROJECTILE_SPAWN_MAX_WIRE_BYTES);
    spawn.push(0x00);
    assert_eq!(
        ProjectileSpawn::decode(&spawn),
        Err(ProtocolError::FrameTooLarge),
        "an over-ceiling spawn payload is refused at the capacity boundary"
    );

    let mut state = full_state().encode().expect("encode the full state batch");
    assert_eq!(state.len(), PROJECTILE_STATE_MAX_WIRE_BYTES);
    state.push(0x00);
    assert_eq!(
        ProjectileState::decode(&state),
        Err(ProtocolError::FrameTooLarge),
        "an over-ceiling state payload is refused at the capacity boundary"
    );

    let mut despawn = full_despawn()
        .encode()
        .expect("encode the full despawn batch");
    assert_eq!(despawn.len(), PROJECTILE_DESPAWN_MAX_WIRE_BYTES);
    despawn.push(0x00);
    assert_eq!(
        ProjectileDespawn::decode(&despawn),
        Err(ProtocolError::FrameTooLarge),
        "an over-ceiling despawn payload is refused at the capacity boundary"
    );

    let mut mutilated = spawn.clone();
    mutilated[8] = 0;
    assert_eq!(
        ProjectileSpawn::decode(&mutilated),
        Err(ProtocolError::FrameTooLarge)
    );
}

#[test]
fn projectile_encode_into_leaves_a_short_destination_unchanged() {
    let cases: Vec<(
        &str,
        usize,
        Box<dyn Fn(&mut [u8]) -> Result<usize, ProtocolError>>,
    )> = vec![
        (
            "projectile spawn",
            PROJECTILE_SPAWN_WIRE.len(),
            Box::new(|dst: &mut [u8]| canonical_spawn().encode_into(dst)),
        ),
        (
            "projectile spawn at the ceiling",
            PROJECTILE_SPAWN_MAX_WIRE_BYTES,
            Box::new(|dst: &mut [u8]| full_spawn().encode_into(dst)),
        ),
        (
            "projectile state",
            PROJECTILE_STATE_WIRE.len(),
            Box::new(|dst: &mut [u8]| canonical_state().encode_into(dst)),
        ),
        (
            "projectile state at the ceiling",
            PROJECTILE_STATE_MAX_WIRE_BYTES,
            Box::new(|dst: &mut [u8]| full_state().encode_into(dst)),
        ),
        (
            "projectile despawn",
            PROJECTILE_DESPAWN_WIRE.len(),
            Box::new(|dst: &mut [u8]| canonical_despawn().encode_into(dst)),
        ),
        (
            "projectile despawn at the ceiling",
            PROJECTILE_DESPAWN_MAX_WIRE_BYTES,
            Box::new(|dst: &mut [u8]| full_despawn().encode_into(dst)),
        ),
    ];
    for (label, length, encode_into) in cases {
        for available in [0usize, length - 1, length - 3] {
            let mut dst = vec![SENTINEL; available];
            let error = encode_into(&mut dst).expect_err("a short destination must be refused");
            assert_eq!(
                error,
                ProtocolError::OutputTooSmall {
                    needed: length,
                    available
                },
                "{label}: short destination of {available} bytes reports the wrong error"
            );
            assert!(
                dst.iter().all(|byte| *byte == SENTINEL),
                "{label}: short destination of {available} bytes was modified"
            );
        }
    }
}

#[test]
fn projectile_packet_ids_are_pinned() {
    assert_eq!(ProjectileSpawn::PACKET_ID, 29);
    assert_eq!(ProjectileState::PACKET_ID, 30);
    assert_eq!(ProjectileDespawn::PACKET_ID, 31);
}
