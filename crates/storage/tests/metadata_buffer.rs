use domain::{WorldGenSettings, WorldPreset};
use storage::{
    Metadata, MetadataChunkPos, StorageError, decode_world_metadata, encode_world_metadata,
    encode_world_metadata_into, world_metadata_encoded_len,
};

fn base_metadata() -> Metadata {
    Metadata {
        generation: WorldGenSettings::with_defaults(1),
        spawn_dimension: 0,
        spawn_anchor: MetadataChunkPos { x: 0, z: 0 },
        world_time_ticks: 0,
        day_phase_offset: 0,
        weather_kind: 0,
        weather_ticks_remaining: 0,
        depths_spawn_anchor: MetadataChunkPos { x: 0, z: 0 },
        depths_seed_salt: 0x9E37_79B9_7F4A_7C15,
        difficulty: 0,
    }
}

fn round_trip_preserves_bytes(metadata: &Metadata) {
    let encoded = encode_world_metadata(metadata).expect("encode");
    let decoded = decode_world_metadata(&encoded).expect("decode");
    assert_eq!(decoded, *metadata);
    let mut buf = vec![0u8; encoded.len()];
    let written = encode_world_metadata_into(metadata, &mut buf).expect("encode_into");
    assert_eq!(written, encoded.len());
    assert_eq!(buf, encoded);
}

#[test]
fn weather_kind_seven_and_255_are_byte_preserved() {
    for weather in [7u8, 255] {
        let mut metadata = base_metadata();
        metadata.weather_kind = weather;
        round_trip_preserves_bytes(&metadata);
        let encoded = encode_world_metadata(&metadata).expect("encode");
        assert_eq!(encoded[44], weather);
    }
}

#[test]
fn spawn_dimension_negative_three_is_preserved() {
    let mut metadata = base_metadata();
    metadata.spawn_dimension = -3;
    round_trip_preserves_bytes(&metadata);
}

#[test]
fn day_phase_offset_max_is_preserved() {
    let mut metadata = base_metadata();
    metadata.day_phase_offset = u64::MAX;
    round_trip_preserves_bytes(&metadata);
}

#[test]
fn signed_seed_boundary_is_preserved() {
    let mut metadata = base_metadata();
    metadata.generation.seed = i64::MIN;
    round_trip_preserves_bytes(&metadata);
}

#[test]
fn flat_generation_settings_round_trip_and_reject_invalid_bytes() {
    let mut metadata = base_metadata();
    metadata.generation = WorldGenSettings {
        seed: -987_654,
        preset: WorldPreset::Flat,
        generate_structures: false,
        bonus_chest: true,
    };
    round_trip_preserves_bytes(&metadata);
    let encoded = encode_world_metadata(&metadata).expect("encode");
    assert_eq!(&encoded[70..73], &[1, 0, 1]);

    for (offset, bad) in [(70, 2u8), (71, 2u8), (72, 255u8)] {
        let mut tampered = encoded.clone();
        tampered[offset] = bad;
        let end = tampered.len() - 4;
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in &tampered[..end] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ if crc & 1 != 0 { 0x82F6_3B78 } else { 0 };
            }
        }
        tampered[end..].copy_from_slice(&(!crc).to_le_bytes());
        assert!(matches!(
            decode_world_metadata(&tampered),
            Err(StorageError::Corrupt { .. })
        ));
    }
}

#[test]
fn weather_ticks_remaining_max_is_preserved() {
    let mut metadata = base_metadata();
    metadata.weather_ticks_remaining = u32::MAX;
    round_trip_preserves_bytes(&metadata);
}

#[test]
fn difficulty_zero_one_two_accepted_and_preserved() {
    for difficulty in [0u8, 1, 2] {
        let mut metadata = base_metadata();
        metadata.difficulty = difficulty;
        round_trip_preserves_bytes(&metadata);
        let encoded = encode_world_metadata(&metadata).expect("encode");
        assert_eq!(encoded[69], difficulty);
    }
}

#[test]
fn difficulty_three_is_rejected_on_encode() {
    let mut metadata = base_metadata();
    metadata.difficulty = 3;
    assert!(matches!(
        encode_world_metadata(&metadata),
        Err(StorageError::Corrupt { .. })
    ));
    assert!(matches!(
        world_metadata_encoded_len(&metadata),
        Err(StorageError::Corrupt { .. })
    ));
}

#[test]
fn buffer_canaries_at_exact_record_length() {
    let metadata = base_metadata();
    let n = world_metadata_encoded_len(&metadata).expect("length");
    assert_eq!(n, 77);
    let expected = encode_world_metadata(&metadata).expect("encode");

    let mut short = vec![0xA5; n - 1];
    assert_eq!(
        encode_world_metadata_into(&metadata, &mut short),
        Err(StorageError::OutputTooSmall {
            needed: n,
            available: n - 1,
        })
    );
    assert!(short.iter().all(|&b| b == 0xA5));

    let mut exact = vec![0xA5; n];
    assert_eq!(
        encode_world_metadata_into(&metadata, &mut exact).expect("exact"),
        n
    );
    assert_eq!(&exact, expected.as_slice());

    let mut larger = vec![0xA5; n + 7];
    assert_eq!(
        encode_world_metadata_into(&metadata, &mut larger).expect("larger"),
        n
    );
    assert_eq!(&larger[..n], expected.as_slice());
    assert!(larger[n..].iter().all(|&b| b == 0xA5));
}

#[test]
fn difficulty_three_with_short_buffer_returns_corruption_and_preserves_canaries() {
    let mut metadata = base_metadata();
    metadata.difficulty = 3;
    let n = world_metadata_encoded_len(&base_metadata()).expect("valid length");
    let mut buf = vec![0xA5; n - 1];
    assert!(matches!(
        encode_world_metadata_into(&metadata, &mut buf),
        Err(StorageError::Corrupt { .. })
    ));
    assert!(buf.iter().all(|&b| b == 0xA5));
}

#[test]
fn malformed_records_are_rejected() {
    let valid = encode_world_metadata(&base_metadata()).expect("encode");

    assert!(decode_world_metadata(&valid[..valid.len() - 1]).is_err());
    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(decode_world_metadata(&trailing).is_err());

    let mut bad_magic = valid.clone();
    bad_magic[0] ^= 0xff;
    assert!(decode_world_metadata(&bad_magic).is_err());

    let mut bad_crc = valid.clone();
    bad_crc[12] ^= 0xff;
    assert!(decode_world_metadata(&bad_crc).is_err());
}
