use protocol::{
    COMPANION_SPAWN_MAX_WIRE_BYTES, COMPANION_STATE_WIRE_BYTES, COMPANION_STATES_MAX_WIRE_BYTES,
    CompanionDespawn, CompanionId, CompanionSpawn, CompanionState, CompanionStates,
    MAX_COMPANION_STATES, ProtocolError,
};

const SENTINEL: u8 = 0xa5;

const COMPANION_SPAWN_WIRE: [u8; 53] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
    0x04, 0x4d, 0x69, 0x72, 0x61, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00,
    0x00, 0xdb, 0x0f, 0xc9, 0x3f,
];

const COMPANION_DESPAWN_WIRE: [u8; 16] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
];

const COMPANION_STATES_WIRE: [u8; 50] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46,
    0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0xdb, 0x0f, 0xc9,
    0x3f, 0x00,
];

const COMPANION_STATES_FOUR_WIRE: [u8; 173] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40,
    0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80,
    0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x00, 0x00, 0xdb, 0x0f, 0xc9,
    0x3f, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x41, 0x00, 0x81, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00,
    0x40, 0x40, 0x00, 0x00, 0x00, 0x00, 0xdb, 0x0f, 0xc9, 0x3f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x42, 0x00, 0x82, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x00, 0x00, 0xdb,
    0x0f, 0xc9, 0x3f, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x43, 0x00, 0x83, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40,
    0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x00, 0x00, 0xdb, 0x0f, 0xc9, 0x3f, 0x00,
];

fn control_companion() -> CompanionId {
    CompanionId::try_from_bytes([
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
        0x0f,
    ])
    .expect("uuid v4")
}

fn ascending_companion(index: u8) -> CompanionId {
    CompanionId::try_from_bytes([
        0,
        0,
        0,
        0,
        0,
        0,
        0x40 + index,
        0,
        0x80 + index,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ])
    .expect("uuid v4")
}

fn canonical_spawn() -> CompanionSpawn {
    CompanionSpawn::new(
        control_companion(),
        "Mira".to_owned(),
        0,
        domain::Dimension::OVERWORLD,
        [-0.0, 1.0, 2.0],
        0.0,
        std::f32::consts::FRAC_PI_2,
    )
    .expect("the canonical spawn is valid")
}

fn canonical_despawn() -> CompanionDespawn {
    CompanionDespawn::new(control_companion())
}

fn canonical_record() -> CompanionState {
    CompanionState {
        companion_id: control_companion(),
        dimension: domain::Dimension::OVERWORLD,
        position: [-0.0, 1.0, 2.0],
        yaw: 0.0,
        pitch: std::f32::consts::FRAC_PI_2,
        reset: false,
    }
}

fn canonical_states() -> CompanionStates {
    CompanionStates::new(0, vec![canonical_record()]).expect("the canonical batch is valid")
}

fn full_states() -> CompanionStates {
    let states: Vec<CompanionState> = (0..MAX_COMPANION_STATES as u8)
        .map(|index| CompanionState {
            companion_id: ascending_companion(index),
            dimension: domain::Dimension::OVERWORLD,
            position: [1.0, 2.0, 3.0],
            yaw: 0.0,
            pitch: std::f32::consts::FRAC_PI_2,
            reset: index % 2 == 0,
        })
        .collect();
    CompanionStates::new(0, states).expect("the full batch is valid")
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
    validate().unwrap_or_else(|err| panic!("{label}: valid record fails validation: {err:?}"));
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
        "{label}: decoded record differs from the encoded one"
    );
    let reencoded = re_encode().unwrap_or_else(|err| panic!("{label}: re-encode fails: {err:?}"));
    assert_eq!(
        reencoded, payload,
        "{label}: re-encoded payload differs from the reviewed bytes"
    );
}

#[test]
fn companions_spawn_round_trips_through_the_fallible_surface() {
    let spawn = canonical_spawn();
    let decoded = CompanionSpawn::decode(&COMPANION_SPAWN_WIRE).expect("decode");
    assert_round_trip(
        "companion spawn",
        &COMPANION_SPAWN_WIRE,
        || spawn.validate(),
        || spawn.encoded_len(),
        |dst| spawn.encode_into(dst),
        || spawn.encode(),
        |payload| CompanionSpawn::decode(payload).map(|_| ()),
        || decoded.encode(),
        || decoded == spawn,
    );
    assert_eq!(COMPANION_SPAWN_WIRE.len(), 16 + 1 + 4 + 8 + 4 + 12 + 4 + 4);
    assert_eq!(decoded.companion_id(), control_companion());
    assert_eq!(decoded.name, "Mira");
    assert_eq!(decoded.tick, 0);
    assert_eq!(decoded.dimension, domain::Dimension::OVERWORLD);
    assert_eq!(decoded.position[0].to_bits(), (-0.0f32).to_bits());
    assert_eq!(
        decoded.pitch.to_bits(),
        std::f32::consts::FRAC_PI_2.to_bits()
    );
}

#[test]
fn companions_despawn_round_trips_through_the_fallible_surface() {
    let despawn = canonical_despawn();
    let decoded = CompanionDespawn::decode(&COMPANION_DESPAWN_WIRE).expect("decode");
    assert_round_trip(
        "companion despawn",
        &COMPANION_DESPAWN_WIRE,
        || despawn.validate(),
        || despawn.encoded_len(),
        |dst| despawn.encode_into(dst),
        || despawn.encode(),
        |payload| CompanionDespawn::decode(payload).map(|_| ()),
        || decoded.encode(),
        || decoded == despawn,
    );
    assert_eq!(COMPANION_DESPAWN_WIRE.len(), 16);
    assert_eq!(decoded.companion, control_companion());
}

#[test]
fn companions_states_round_trips_through_the_fallible_surface() {
    let states = canonical_states();
    let decoded = CompanionStates::decode(&COMPANION_STATES_WIRE).expect("decode");
    assert_round_trip(
        "companion states",
        &COMPANION_STATES_WIRE,
        || states.validate(),
        || states.encoded_len(),
        |dst| states.encode_into(dst),
        || states.encode(),
        |payload| CompanionStates::decode(payload).map(|_| ()),
        || decoded.encode(),
        || decoded == states,
    );
    assert_eq!(
        COMPANION_STATES_WIRE.len(),
        8 + 1 + COMPANION_STATE_WIRE_BYTES
    );
    assert_eq!(decoded.tick, 0);
    assert_eq!(decoded.states.len(), 1);
    assert_eq!(decoded.states[0].dimension, domain::Dimension::OVERWORLD);
    assert!(!decoded.states[0].reset);
    assert_eq!(decoded.states[0].position[0].to_bits(), (-0.0f32).to_bits());
    assert_eq!(
        decoded.states[0].pitch.to_bits(),
        std::f32::consts::FRAC_PI_2.to_bits()
    );
}

#[test]
fn companions_states_admit_the_full_batch_at_the_fixed_wire_ceiling() {
    let states = full_states();
    assert_eq!(states.states.len(), MAX_COMPANION_STATES as usize);
    assert_eq!(
        states.encoded_len().expect("encoded_len"),
        COMPANION_STATES_MAX_WIRE_BYTES
    );
    let wire = states.encode().expect("encode the full batch");
    assert_eq!(wire.len(), 173);
    assert_eq!(wire, COMPANION_STATES_FOUR_WIRE);
    let mut exact = vec![0u8; COMPANION_STATES_MAX_WIRE_BYTES];
    let written = states.encode_into(&mut exact).expect("encode_into");
    assert_eq!(written, COMPANION_STATES_MAX_WIRE_BYTES);
    assert_eq!(exact, COMPANION_STATES_FOUR_WIRE);
    let decoded = CompanionStates::decode(&COMPANION_STATES_FOUR_WIRE).expect("decode");
    assert_eq!(decoded, states);
    assert_eq!(
        COMPANION_STATES_MAX_WIRE_BYTES,
        8 + 1 + MAX_COMPANION_STATES as usize * COMPANION_STATE_WIRE_BYTES
    );
}

#[test]
fn companions_the_fixed_ceilings_refuse_before_any_field_is_read() {
    let above_spawn_ceiling = vec![0u8; COMPANION_SPAWN_MAX_WIRE_BYTES + 1];
    let far_above_spawn_ceiling = vec![0u8; COMPANION_SPAWN_MAX_WIRE_BYTES + 64];
    assert_eq!(
        CompanionSpawn::decode(&above_spawn_ceiling),
        Err(ProtocolError::FrameTooLarge)
    );
    assert_eq!(
        CompanionSpawn::decode(&far_above_spawn_ceiling),
        Err(ProtocolError::FrameTooLarge)
    );
    let mut states_overshoot = COMPANION_STATES_FOUR_WIRE.to_vec();
    states_overshoot.push(0x00);
    assert_eq!(
        CompanionStates::decode(&states_overshoot),
        Err(ProtocolError::FrameTooLarge)
    );
    assert_eq!(
        CompanionStates::decode(&vec![0u8; COMPANION_STATES_MAX_WIRE_BYTES + 64]),
        Err(ProtocolError::FrameTooLarge)
    );
    assert_eq!(
        CompanionDespawn::decode(&COMPANION_DESPAWN_WIRE).map(|_| ()),
        Ok(())
    );
    assert_eq!(
        CompanionDespawn::decode(&vec![0u8; COMPANION_DESPAWN_WIRE.len() + 1]),
        Err(ProtocolError::FrameTooLarge)
    );
}

#[test]
fn companions_count_bound_fires_before_the_record_scan() {
    let mut count_five = COMPANION_STATES_WIRE.to_vec();
    count_five[8] = 5;
    assert_eq!(
        CompanionStates::decode(&count_five),
        Err(ProtocolError::InvalidRange)
    );
    let mut count_zero = COMPANION_STATES_WIRE.to_vec();
    count_zero[8] = 0;
    assert_eq!(
        CompanionStates::decode(&count_zero),
        Err(ProtocolError::InvalidRange)
    );
    let mut mismatched = COMPANION_STATES_WIRE.to_vec();
    mismatched[8] = 2;
    assert_eq!(
        CompanionStates::decode(&mismatched),
        Err(ProtocolError::Truncated)
    );
}

#[test]
fn companions_pitch_limit_is_inclusive_on_both_ends() {
    let limit = std::f32::consts::FRAC_PI_2;
    let next_above = f32::from_bits(limit.to_bits() + 1);
    let next_below = f32::from_bits((-limit).to_bits() + 1);
    assert_eq!(limit.to_bits(), 0x3fc9_0fdb);
    assert_eq!((-limit).to_bits(), 0xbfc9_0fdb);
    assert_eq!(next_above.to_bits(), 0x3fc9_0fdc);
    assert_eq!(next_below.to_bits(), 0xbfc9_0fdc);

    for pitch in [limit, -limit, 0.0, -0.0, 1.0, -1.0] {
        let spawn = CompanionSpawn::new(
            control_companion(),
            "Mira".to_owned(),
            0,
            domain::Dimension::OVERWORLD,
            [-0.0, 1.0, 2.0],
            0.0,
            pitch,
        )
        .expect("a pitch inside the inclusive limit is wire-valid");
        let decoded = CompanionSpawn::decode(&spawn.encode().expect("encode")).expect("decode");
        assert_eq!(decoded.pitch.to_bits(), pitch.to_bits());
        let states = CompanionStates::new(
            0,
            vec![CompanionState {
                pitch,
                ..canonical_record()
            }],
        )
        .expect("a pitch inside the inclusive limit is wire-valid");
        let decoded = CompanionStates::decode(&states.encode().expect("encode")).expect("decode");
        assert_eq!(decoded.states[0].pitch.to_bits(), pitch.to_bits());
    }

    for pitch in [next_above, next_below, 2.0, -2.0, f32::NAN, f32::INFINITY] {
        let spawn = CompanionSpawn::new(
            control_companion(),
            "Mira".to_owned(),
            0,
            domain::Dimension::OVERWORLD,
            [-0.0, 1.0, 2.0],
            0.0,
            pitch,
        );
        assert!(
            spawn.is_err(),
            "pitch {pitch} was admitted by the spawn constructor"
        );
        assert!(
            CompanionStates::new(
                0,
                vec![CompanionState {
                    pitch,
                    ..canonical_record()
                }]
            )
            .is_err()
        );
    }

    let wide = CompanionSpawn::new(
        control_companion(),
        "Mira".to_owned(),
        u64::MAX,
        domain::Dimension::OVERWORLD,
        [f32::MIN, f32::MAX, -0.0],
        -0.0,
        -std::f32::consts::FRAC_PI_2,
    )
    .expect("wide finite values are wire-valid");
    let wire = wide.encode().expect("encode");
    assert_eq!(&wire[21..29], &u64::MAX.to_le_bytes());
    let decoded = CompanionSpawn::decode(&wire).expect("decode");
    assert_eq!(decoded.tick, u64::MAX);
    assert_eq!(decoded.position[0].to_bits(), f32::MIN.to_bits());
    assert_eq!(decoded.position[1].to_bits(), f32::MAX.to_bits());
    assert_eq!(decoded.position[2].to_bits(), (-0.0f32).to_bits());
    assert_eq!(decoded.yaw.to_bits(), (-0.0f32).to_bits());
    let states = CompanionStates::new(
        u64::MAX,
        vec![CompanionState {
            yaw: -0.0,
            ..canonical_record()
        }],
    )
    .expect("wide finite values are wire-valid");
    let wire = states.encode().expect("encode");
    assert_eq!(&wire[..8], &u64::MAX.to_le_bytes());
    let decoded = CompanionStates::decode(&wire).expect("decode");
    assert_eq!(decoded.states[0].yaw.to_bits(), (-0.0f32).to_bits());
}

#[test]
fn companions_identity_order_is_unsigned_byte_order() {
    let low = CompanionId::try_from_bytes([
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
        0x09,
    ])
    .expect("uuid v4");
    let high = CompanionId::try_from_bytes([
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
        0x10,
    ])
    .expect("uuid v4");
    let low_record = CompanionState {
        companion_id: low,
        ..canonical_record()
    };
    let high_record = CompanionState {
        companion_id: high,
        ..canonical_record()
    };
    let ascending = CompanionStates::new(0, vec![low_record, high_record])
        .expect("byte-ascending identities are admitted");
    let decoded = CompanionStates::decode(&ascending.encode().expect("encode")).expect("decode");
    assert_eq!(decoded, ascending);
    assert!(
        CompanionStates::new(0, vec![high_record, low_record]).is_err(),
        "byte-descending identities must be refused"
    );
    let mut descending = CompanionStates {
        tick: 0,
        states: vec![high_record, low_record],
    };
    assert_eq!(descending.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(descending.encoded_len(), Err(ProtocolError::InvalidRange));
    assert_eq!(descending.encode(), Err(ProtocolError::InvalidRange));
    descending.states.reverse();
    assert!(descending.validate().is_ok());
}

#[test]
fn companions_invalid_value_wins_over_short_capacity() {
    let mut spaced_name = canonical_spawn();
    spaced_name.name = "Mira Bell".to_owned();
    let mut padded_name = canonical_spawn();
    padded_name.name = " padded".to_owned();
    let mut empty_name = canonical_spawn();
    empty_name.name = String::new();
    let mut long_name = canonical_spawn();
    long_name.name = "x".repeat(33);
    let mut control_name = canonical_spawn();
    control_name.name = "a\u{0}b".to_owned();
    let mut foreign = canonical_spawn();
    foreign.dimension = domain::Dimension::DEPTHS;
    let mut bad_pitch = canonical_spawn();
    bad_pitch.pitch = f32::from_bits(std::f32::consts::FRAC_PI_2.to_bits() + 1);
    let mut nan_yaw = canonical_spawn();
    nan_yaw.yaw = f32::NAN;
    let mut bad_position = canonical_spawn();
    bad_position.position = [f32::INFINITY, 0.0, 0.0];

    let mut record_foreign = canonical_states();
    record_foreign.states[0].dimension = domain::Dimension::DEPTHS;
    let mut record_pitch = canonical_states();
    record_pitch.states[0].pitch = f32::from_bits(std::f32::consts::FRAC_PI_2.to_bits() + 1);
    let mut record_position = canonical_states();
    record_position.states[0].position = [f32::NAN, 0.0, 0.0];
    let mut duplicate = full_states();
    duplicate.states[1].companion_id = duplicate.states[0].companion_id;
    let mut reversed = full_states();
    reversed.states.reverse();
    let mut empty_batch = canonical_states();
    empty_batch.states.clear();

    let cases: Vec<(
        &str,
        ProtocolError,
        usize,
        Vec<Box<dyn Fn(&mut [u8]) -> Result<usize, ProtocolError>>>,
    )> = vec![
        (
            "spawn name carries an embedded space",
            ProtocolError::InvalidString,
            COMPANION_SPAWN_WIRE.len(),
            {
                let record = spaced_name.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "spawn name is padded",
            ProtocolError::InvalidString,
            COMPANION_SPAWN_WIRE.len(),
            {
                let record = padded_name.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "spawn name is empty",
            ProtocolError::InvalidString,
            COMPANION_SPAWN_WIRE.len(),
            {
                let record = empty_name.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "spawn name exceeds the rune bound",
            ProtocolError::InvalidString,
            COMPANION_SPAWN_WIRE.len(),
            {
                let record = long_name;
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "spawn name carries a control character",
            ProtocolError::InvalidString,
            COMPANION_SPAWN_WIRE.len(),
            {
                let record = control_name;
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "spawn names a foreign dimension",
            ProtocolError::InvalidEnum,
            COMPANION_SPAWN_WIRE.len(),
            {
                let record = foreign.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "spawn pitch is above the inclusive limit",
            ProtocolError::InvalidFloat,
            COMPANION_SPAWN_WIRE.len(),
            {
                let record = bad_pitch.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "spawn yaw is NaN",
            ProtocolError::InvalidFloat,
            COMPANION_SPAWN_WIRE.len(),
            {
                let record = nan_yaw.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "spawn position is infinite",
            ProtocolError::InvalidFloat,
            COMPANION_SPAWN_WIRE.len(),
            {
                let record = bad_position.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "state names a foreign dimension",
            ProtocolError::InvalidEnum,
            COMPANION_STATES_WIRE.len(),
            {
                let record = record_foreign.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "state pitch is above the inclusive limit",
            ProtocolError::InvalidFloat,
            COMPANION_STATES_WIRE.len(),
            {
                let record = record_pitch.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "state position is NaN",
            ProtocolError::InvalidFloat,
            COMPANION_STATES_WIRE.len(),
            {
                let record = record_position.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "states carry a duplicate identity",
            ProtocolError::InvalidRange,
            COMPANION_STATES_FOUR_WIRE.len(),
            {
                let record = duplicate.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "states are descending",
            ProtocolError::InvalidRange,
            COMPANION_STATES_FOUR_WIRE.len(),
            {
                let record = reversed.clone();
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
        ),
        (
            "states batch is empty",
            ProtocolError::InvalidRange,
            COMPANION_STATES_WIRE.len(),
            {
                let record = empty_batch;
                vec![Box::new(move |dst: &mut [u8]| record.encode_into(dst))]
            },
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
            assert!(
                exact.iter().all(|byte| *byte == 0),
                "{label}: the exact destination was modified on a value refusal"
            );
        }
    }

    assert_eq!(spaced_name.encode(), Err(ProtocolError::InvalidString));
    assert_eq!(padded_name.encode(), Err(ProtocolError::InvalidString));
    assert_eq!(foreign.encode(), Err(ProtocolError::InvalidEnum));
    assert_eq!(bad_pitch.encode(), Err(ProtocolError::InvalidFloat));
    assert_eq!(nan_yaw.encode(), Err(ProtocolError::InvalidFloat));
    assert_eq!(bad_position.encode(), Err(ProtocolError::InvalidFloat));
    assert_eq!(record_foreign.encode(), Err(ProtocolError::InvalidEnum));
    assert_eq!(record_pitch.encode(), Err(ProtocolError::InvalidFloat));
    assert_eq!(record_position.encode(), Err(ProtocolError::InvalidFloat));
    assert_eq!(duplicate.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(reversed.encode(), Err(ProtocolError::InvalidRange));
}

#[test]
fn companions_mutated_public_fields_are_never_published() {
    let mut spaced = canonical_spawn();
    spaced.name = "Mira Bell".to_owned();
    assert_eq!(spaced.validate(), Err(ProtocolError::InvalidString));
    assert_eq!(spaced.encoded_len(), Err(ProtocolError::InvalidString));
    assert_eq!(spaced.encode(), Err(ProtocolError::InvalidString));

    let mut bad_pitch = canonical_spawn();
    bad_pitch.pitch = f32::from_bits(std::f32::consts::FRAC_PI_2.to_bits() + 1);
    assert_eq!(bad_pitch.validate(), Err(ProtocolError::InvalidFloat));
    assert_eq!(bad_pitch.encoded_len(), Err(ProtocolError::InvalidFloat));
    assert_eq!(bad_pitch.encode(), Err(ProtocolError::InvalidFloat));
}

#[test]
fn companions_absent_identity_is_unconstructible_and_decode_refuses_it() {
    let mut zero_spawn = COMPANION_SPAWN_WIRE;
    for byte in &mut zero_spawn[..16] {
        *byte = 0;
    }
    assert_eq!(
        CompanionSpawn::decode(&zero_spawn),
        Err(ProtocolError::InvalidIdentity)
    );
    let mut zero_despawn = COMPANION_DESPAWN_WIRE;
    for byte in &mut zero_despawn[..16] {
        *byte = 0;
    }
    assert_eq!(
        CompanionDespawn::decode(&zero_despawn),
        Err(ProtocolError::InvalidIdentity)
    );
    let mut zero_states = COMPANION_STATES_WIRE;
    for byte in &mut zero_states[9..25] {
        *byte = 0;
    }
    assert_eq!(
        CompanionStates::decode(&zero_states),
        Err(ProtocolError::InvalidIdentity)
    );

    assert!(CompanionId::try_from_bytes([0; 16]).is_err());
    let mut not_v4: [u8; 16] = COMPANION_DESPAWN_WIRE;
    not_v4[6] &= 0x0f;
    assert!(CompanionId::try_from_bytes(not_v4).is_err());
}

#[test]
fn companions_spawn_latent_boundaries_are_pinned_here_not_in_the_corpus() {
    let mut dimension_one = COMPANION_SPAWN_WIRE;
    dimension_one[29] = 1;
    assert_eq!(
        CompanionSpawn::decode(&dimension_one),
        Err(ProtocolError::InvalidEnum),
        "a companion in the depths is the enum boundary"
    );
    let mut record_dimension_one = COMPANION_STATES_WIRE;
    record_dimension_one[25] = 1;
    assert_eq!(
        CompanionStates::decode(&record_dimension_one),
        Err(ProtocolError::InvalidEnum),
        "a companion state in the depths is the enum boundary"
    );
    let depths = domain::Dimension::new(1).expect("the depths is a real dimension");
    let mut foreign = canonical_spawn();
    foreign.dimension = depths;
    assert_eq!(foreign.encode(), Err(ProtocolError::InvalidEnum));
    let mut foreign_record = canonical_states();
    foreign_record.states[0].dimension = depths;
    assert_eq!(foreign_record.encode(), Err(ProtocolError::InvalidEnum));
    assert!(domain::Dimension::new(2).is_err());
}

#[test]
fn companions_decode_rejects_every_proper_truncation() {
    for cut in 0..COMPANION_SPAWN_WIRE.len() {
        let error = CompanionSpawn::decode(&COMPANION_SPAWN_WIRE[..cut])
            .err()
            .unwrap_or_else(|| panic!("spawn: truncation at {cut} bytes decoded"));
        let want = if (17..=20).contains(&cut) {
            ProtocolError::InvalidString
        } else {
            ProtocolError::Truncated
        };
        assert_eq!(
            error, want,
            "spawn: truncation at {cut} bytes reports {error:?}"
        );
    }
    for cut in 0..COMPANION_DESPAWN_WIRE.len() {
        let error = CompanionDespawn::decode(&COMPANION_DESPAWN_WIRE[..cut])
            .err()
            .unwrap_or_else(|| panic!("despawn: truncation at {cut} bytes decoded"));
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "despawn: truncation at {cut} bytes reports {error:?}"
        );
    }
    for cut in 0..COMPANION_STATES_WIRE.len() {
        let error = CompanionStates::decode(&COMPANION_STATES_WIRE[..cut])
            .err()
            .unwrap_or_else(|| panic!("states: truncation at {cut} bytes decoded"));
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "states: truncation at {cut} bytes reports {error:?}"
        );
    }
}

#[test]
fn companions_decode_rejects_one_trailing_byte() {
    let mut spawn = COMPANION_SPAWN_WIRE.to_vec();
    spawn.push(0x00);
    assert_eq!(
        CompanionSpawn::decode(&spawn),
        Err(ProtocolError::TrailingBytes)
    );
    let mut despawn = COMPANION_DESPAWN_WIRE.to_vec();
    despawn.push(0x00);
    assert_eq!(
        CompanionDespawn::decode(&despawn),
        Err(ProtocolError::FrameTooLarge)
    );
    let mut states = COMPANION_STATES_WIRE.to_vec();
    states.push(0x00);
    assert_eq!(
        CompanionStates::decode(&states),
        Err(ProtocolError::Truncated)
    );
}

#[test]
fn companions_encode_into_leaves_a_short_destination_unchanged() {
    let cases: Vec<(
        &str,
        usize,
        Box<dyn Fn(&mut [u8]) -> Result<usize, ProtocolError>>,
    )> = vec![
        (
            "companion spawn",
            COMPANION_SPAWN_WIRE.len(),
            Box::new(|dst: &mut [u8]| canonical_spawn().encode_into(dst)),
        ),
        (
            "companion despawn",
            COMPANION_DESPAWN_WIRE.len(),
            Box::new(|dst: &mut [u8]| canonical_despawn().encode_into(dst)),
        ),
        (
            "companion states",
            COMPANION_STATES_WIRE.len(),
            Box::new(|dst: &mut [u8]| canonical_states().encode_into(dst)),
        ),
        (
            "companion states at the ceiling",
            COMPANION_STATES_FOUR_WIRE.len(),
            Box::new(|dst: &mut [u8]| full_states().encode_into(dst)),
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
fn companions_packet_ids_are_pinned() {
    assert_eq!(CompanionSpawn::PACKET_ID, 17);
    assert_eq!(CompanionStates::PACKET_ID, 18);
    assert_eq!(CompanionDespawn::PACKET_ID, 19);
}
