use protocol::{BoneMeal, CollectWater, OpenContainer, PlaceWater, ProtocolError, TillSoil};

const SENTINEL: u8 = 0xa5;

const RAY_WIRE_BYTES: usize = 16;

#[derive(Debug, PartialEq)]
enum ClientRayRecord {
    OpenContainer(OpenContainer),
    TillSoil(TillSoil),
    BoneMeal(BoneMeal),
    CollectWater(CollectWater),
    PlaceWater(PlaceWater),
}

impl ClientRayRecord {
    fn validate(&self) -> Result<(), ProtocolError> {
        match self {
            ClientRayRecord::OpenContainer(record) => record.validate(),
            ClientRayRecord::TillSoil(record) => record.validate(),
            ClientRayRecord::BoneMeal(record) => record.validate(),
            ClientRayRecord::CollectWater(record) => record.validate(),
            ClientRayRecord::PlaceWater(record) => record.validate(),
        }
    }

    fn encoded_len(&self) -> Result<usize, ProtocolError> {
        match self {
            ClientRayRecord::OpenContainer(record) => record.encoded_len(),
            ClientRayRecord::TillSoil(record) => record.encoded_len(),
            ClientRayRecord::BoneMeal(record) => record.encoded_len(),
            ClientRayRecord::CollectWater(record) => record.encoded_len(),
            ClientRayRecord::PlaceWater(record) => record.encoded_len(),
        }
    }

    fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        match self {
            ClientRayRecord::OpenContainer(record) => record.encode_into(dst),
            ClientRayRecord::TillSoil(record) => record.encode_into(dst),
            ClientRayRecord::BoneMeal(record) => record.encode_into(dst),
            ClientRayRecord::CollectWater(record) => record.encode_into(dst),
            ClientRayRecord::PlaceWater(record) => record.encode_into(dst),
        }
    }

    fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        match self {
            ClientRayRecord::OpenContainer(record) => record.encode(),
            ClientRayRecord::TillSoil(record) => record.encode(),
            ClientRayRecord::BoneMeal(record) => record.encode(),
            ClientRayRecord::CollectWater(record) => record.encode(),
            ClientRayRecord::PlaceWater(record) => record.encode(),
        }
    }

    fn yaw_bits(&self) -> u32 {
        match self {
            ClientRayRecord::OpenContainer(record) => record.yaw.to_bits(),
            ClientRayRecord::TillSoil(record) => record.yaw.to_bits(),
            ClientRayRecord::BoneMeal(record) => record.yaw.to_bits(),
            ClientRayRecord::CollectWater(record) => record.yaw.to_bits(),
            ClientRayRecord::PlaceWater(record) => record.yaw.to_bits(),
        }
    }
}

struct ClientRayVector {
    label: &'static str,
    payload: Vec<u8>,
    build: fn() -> ClientRayRecord,
}

fn client_ray_vectors() -> Vec<ClientRayVector> {
    vec![
        ClientRayVector {
            label: "open container",
            payload: vec![
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00,
                0xc0, 0x3f,
            ],
            build: || {
                ClientRayRecord::OpenContainer(
                    OpenContainer::new(0, -0.0, 1.5).expect("valid open container"),
                )
            },
        },
        ClientRayVector {
            label: "till soil",
            payload: vec![
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00,
                0xc0, 0x3f,
            ],
            build: || ClientRayRecord::TillSoil(TillSoil::new(0, -0.0, 1.5).expect("valid till")),
        },
        ClientRayVector {
            label: "bone meal",
            payload: vec![
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00,
                0xc0, 0x3f,
            ],
            build: || {
                ClientRayRecord::BoneMeal(BoneMeal::new(0, -0.0, 1.5).expect("valid bone meal"))
            },
        },
        ClientRayVector {
            label: "collect water",
            payload: vec![
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00,
                0xc0, 0x3f,
            ],
            build: || {
                ClientRayRecord::CollectWater(
                    CollectWater::new(0, -0.0, 1.5).expect("valid collect water"),
                )
            },
        },
        ClientRayVector {
            label: "place water",
            payload: vec![
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00,
                0xc0, 0x3f,
            ],
            build: || {
                ClientRayRecord::PlaceWater(
                    PlaceWater::new(0, -0.0, 1.5).expect("valid place water"),
                )
            },
        },
    ]
}

fn decode_of(label: &str, payload: &[u8]) -> Result<ClientRayRecord, ProtocolError> {
    let decoded = match label {
        "open container" => ClientRayRecord::OpenContainer(OpenContainer::decode(payload)?),
        "till soil" => ClientRayRecord::TillSoil(TillSoil::decode(payload)?),
        "bone meal" => ClientRayRecord::BoneMeal(BoneMeal::decode(payload)?),
        "collect water" => ClientRayRecord::CollectWater(CollectWater::decode(payload)?),
        "place water" => ClientRayRecord::PlaceWater(PlaceWater::decode(payload)?),
        other => panic!("no decoder is registered for {other}"),
    };
    Ok(decoded)
}

const YAW_OFFSET: usize = 8;

#[test]
fn client_ray_records_round_trip_through_the_fallible_surface() {
    for vector in client_ray_vectors() {
        let record = (vector.build)();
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
        assert_eq!(
            length, RAY_WIRE_BYTES,
            "{}: a ray payload is exactly the sequence and the two angles",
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

        let decoded = decode_of(vector.label, &vector.payload)
            .unwrap_or_else(|err| panic!("{}: decode fails: {err:?}", vector.label));
        assert_eq!(
            decoded, record,
            "{}: decoded record differs from the encoded one",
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
fn client_ray_negative_zero_yaw_survives_the_round_trip() {
    for vector in client_ray_vectors() {
        let record = (vector.build)();
        assert_eq!(
            record.yaw_bits(),
            0x8000_0000,
            "{}: the canonical yaw is negative zero",
            vector.label
        );
        let decoded = decode_of(vector.label, &vector.payload)
            .unwrap_or_else(|err| panic!("{}: decode fails: {err:?}", vector.label));
        assert_eq!(
            decoded.yaw_bits(),
            0x8000_0000,
            "{}: negative zero yaw lost its bit pattern",
            vector.label
        );
        assert_eq!(
            vector.payload.len(),
            RAY_WIRE_BYTES,
            "{}: the payload carries only the sequence and the two angles",
            vector.label
        );
    }
}

#[test]
fn client_ray_encode_into_leaves_a_short_destination_unchanged() {
    for vector in client_ray_vectors() {
        let record = (vector.build)();
        let needed = vector.payload.len();

        for available in [0usize, 15, 13] {
            let mut dst = vec![SENTINEL; available];
            let error = record
                .encode_into(&mut dst)
                .expect_err("a short destination must be refused");
            assert_eq!(
                error,
                ProtocolError::OutputTooSmall { needed, available },
                "{}: short destination of {available} bytes reports the wrong error",
                vector.label
            );
            assert!(
                dst.iter().all(|byte| *byte == SENTINEL),
                "{}: short destination of {available} bytes was modified",
                vector.label
            );
        }
    }
}

struct ClientRayMutation {
    label: &'static str,
    build: fn() -> ClientRayRecord,
    mutate: fn(&mut ClientRayRecord),
    error: ProtocolError,
}

fn client_ray_mutations() -> Vec<ClientRayMutation> {
    vec![
        ClientRayMutation {
            label: "open container yaw",
            build: || {
                ClientRayRecord::OpenContainer(OpenContainer::new(0, 0.0, 0.0).expect("open"))
            },
            mutate: |record| {
                if let ClientRayRecord::OpenContainer(open) = record {
                    open.yaw = f32::NAN;
                }
            },
            error: ProtocolError::InvalidFloat,
        },
        ClientRayMutation {
            label: "open container pitch",
            build: || {
                ClientRayRecord::OpenContainer(OpenContainer::new(0, 0.0, 0.0).expect("open"))
            },
            mutate: |record| {
                if let ClientRayRecord::OpenContainer(open) = record {
                    open.pitch = f32::INFINITY;
                }
            },
            error: ProtocolError::InvalidFloat,
        },
        ClientRayMutation {
            label: "till soil yaw",
            build: || ClientRayRecord::TillSoil(TillSoil::new(0, 0.0, 0.0).expect("till")),
            mutate: |record| {
                if let ClientRayRecord::TillSoil(till) = record {
                    till.yaw = f32::NAN;
                }
            },
            error: ProtocolError::InvalidFloat,
        },
        ClientRayMutation {
            label: "till soil pitch",
            build: || ClientRayRecord::TillSoil(TillSoil::new(0, 0.0, 0.0).expect("till")),
            mutate: |record| {
                if let ClientRayRecord::TillSoil(till) = record {
                    till.pitch = f32::INFINITY;
                }
            },
            error: ProtocolError::InvalidFloat,
        },
        ClientRayMutation {
            label: "bone meal yaw",
            build: || ClientRayRecord::BoneMeal(BoneMeal::new(0, 0.0, 0.0).expect("meal")),
            mutate: |record| {
                if let ClientRayRecord::BoneMeal(meal) = record {
                    meal.yaw = f32::NAN;
                }
            },
            error: ProtocolError::InvalidFloat,
        },
        ClientRayMutation {
            label: "bone meal pitch",
            build: || ClientRayRecord::BoneMeal(BoneMeal::new(0, 0.0, 0.0).expect("meal")),
            mutate: |record| {
                if let ClientRayRecord::BoneMeal(meal) = record {
                    meal.pitch = f32::INFINITY;
                }
            },
            error: ProtocolError::InvalidFloat,
        },
        ClientRayMutation {
            label: "collect water yaw",
            build: || {
                ClientRayRecord::CollectWater(CollectWater::new(0, 0.0, 0.0).expect("collect"))
            },
            mutate: |record| {
                if let ClientRayRecord::CollectWater(collect) = record {
                    collect.yaw = f32::NAN;
                }
            },
            error: ProtocolError::InvalidFloat,
        },
        ClientRayMutation {
            label: "collect water pitch",
            build: || {
                ClientRayRecord::CollectWater(CollectWater::new(0, 0.0, 0.0).expect("collect"))
            },
            mutate: |record| {
                if let ClientRayRecord::CollectWater(collect) = record {
                    collect.pitch = f32::INFINITY;
                }
            },
            error: ProtocolError::InvalidFloat,
        },
        ClientRayMutation {
            label: "place water yaw",
            build: || ClientRayRecord::PlaceWater(PlaceWater::new(0, 0.0, 0.0).expect("place")),
            mutate: |record| {
                if let ClientRayRecord::PlaceWater(place) = record {
                    place.yaw = f32::NAN;
                }
            },
            error: ProtocolError::InvalidFloat,
        },
        ClientRayMutation {
            label: "place water pitch",
            build: || ClientRayRecord::PlaceWater(PlaceWater::new(0, 0.0, 0.0).expect("place")),
            mutate: |record| {
                if let ClientRayRecord::PlaceWater(place) = record {
                    place.pitch = f32::INFINITY;
                }
            },
            error: ProtocolError::InvalidFloat,
        },
    ]
}

#[test]
fn client_ray_invalid_value_wins_over_short_capacity() {
    for mutation in client_ray_mutations() {
        let mut record = (mutation.build)();
        let needed = record.encoded_len().unwrap_or_else(|err| {
            panic!(
                "{}: the valid record fails to size: {err:?}",
                mutation.label
            )
        });
        (mutation.mutate)(&mut record);

        assert_eq!(
            record.validate(),
            Err(mutation.error),
            "{}: validate disagrees with the mutation",
            mutation.label
        );
        assert_eq!(
            record.encoded_len(),
            Err(mutation.error),
            "{}: encoded_len disagrees with the mutation",
            mutation.label
        );
        assert_eq!(
            record.encode(),
            Err(mutation.error),
            "{}: encode disagrees with the mutation",
            mutation.label
        );

        let mut short = vec![SENTINEL; needed - 1];
        assert_eq!(
            record.encode_into(&mut short),
            Err(mutation.error),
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
            Err(mutation.error),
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
fn client_ray_decode_rejects_every_proper_truncation() {
    for vector in client_ray_vectors() {
        for cut in 0..vector.payload.len() {
            let truncated = &vector.payload[..cut];
            let error = decode_of(vector.label, truncated)
                .expect_err("a proper truncation must never decode");
            assert_eq!(
                error,
                ProtocolError::Truncated,
                "{}: truncation at {cut} bytes reports {error:?}",
                vector.label
            );
        }
    }
}

#[test]
fn client_ray_decode_rejects_one_trailing_byte() {
    for vector in client_ray_vectors() {
        let mut trailing = vector.payload.clone();
        trailing.push(0x00);
        let error =
            decode_of(vector.label, &trailing).expect_err("one trailing byte must never decode");
        assert_eq!(
            error,
            ProtocolError::TrailingBytes,
            "{}: one trailing byte reports {error:?}",
            vector.label
        );
    }
}

#[test]
fn client_ray_decode_rejects_the_pinned_invalid_values() {
    let mut nan_yaw = vec![0u8; YAW_OFFSET];
    nan_yaw.extend_from_slice(&0x7fc0_0000u32.to_le_bytes());
    nan_yaw.extend_from_slice(&1.5f32.to_le_bytes());
    let mut inf_pitch = vec![0u8; YAW_OFFSET];
    inf_pitch.extend_from_slice(&(-0.0f32).to_le_bytes());
    inf_pitch.extend_from_slice(&0x7f80_0000u32.to_le_bytes());

    for vector in client_ray_vectors() {
        let error = decode_of(vector.label, &nan_yaw).expect_err("a NaN yaw must never decode");
        assert_eq!(
            error,
            ProtocolError::InvalidFloat,
            "{}: NaN yaw reports {error:?}",
            vector.label
        );
        let error =
            decode_of(vector.label, &inf_pitch).expect_err("an infinite pitch must never decode");
        assert_eq!(
            error,
            ProtocolError::InvalidFloat,
            "{}: infinite pitch reports {error:?}",
            vector.label
        );
    }
}

#[test]
fn client_ray_packet_ids_are_pinned() {
    assert_eq!(OpenContainer::PACKET_ID, 8);
    assert_eq!(TillSoil::PACKET_ID, 13);
    assert_eq!(BoneMeal::PACKET_ID, 14);
    assert_eq!(CollectWater::PACKET_ID, 16);
    assert_eq!(PlaceWater::PACKET_ID, 17);
}
