use std::fs;
use std::path::PathBuf;

use domain::{BIOME_ID_MAX, BIOMES_PER_SECTION, BiomeId, Dimension};
use protocol::{
    BLOCKS_PER_SECTION, BiomeSectionData, MAX_COMPRESSED_SNAPSHOT, MAX_DECODED_SNAPSHOT,
    ProtocolCodec, ProtocolError, SECTIONS_PER_CHUNK, SectionData, uniform_biome_sections,
};

const SENTINEL: u8 = 0xa5;

fn read_go_snapshot_fixture() -> Vec<u8> {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/testdata/chunk-snapshot-v1.bin");
    fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn read_rust_snapshot_fixture() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/rust-chunk-snapshot-v45.bin");
    fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn go_fixture_with_zstd_window(window_descriptor: u8) -> Vec<u8> {
    let mut payload = read_go_snapshot_fixture();
    assert_eq!(
        payload[12], 0xa4,
        "fixture starts with a single-segment frame"
    );
    payload[12] = 0x84;
    payload.insert(13, window_descriptor);
    let compressed_length = u32::try_from(payload.len() - 8).expect("bounded test fixture");
    payload[4..8].copy_from_slice(&compressed_length.to_le_bytes());
    payload
}

fn packed_words(bits: u8, modulus: usize, seed: usize) -> Vec<u64> {
    let per_word = 64 / bits as usize;
    let words = BLOCKS_PER_SECTION.div_ceil(per_word);
    let mut packed = vec![0u64; words];
    for index in 0..BLOCKS_PER_SECTION {
        let value = ((index + seed) % modulus) as u64;
        packed[index / per_word] |= value << ((index % per_word) * bits as usize);
    }
    packed
}

fn packed_words_uniform(bits: u8, value: u64) -> Vec<u64> {
    let per_word = 64 / bits as usize;
    let words = BLOCKS_PER_SECTION.div_ceil(per_word);
    let mask = (1u64 << bits) - 1;
    let mut packed = vec![0u64; words];
    for index in 0..BLOCKS_PER_SECTION {
        let shift = (index % per_word) * bits as usize;
        packed[index / per_word] |= (value & mask) << shift;
    }
    packed
}

fn packed_words_with_last(bits: u8, value: u64, last: u64) -> Vec<u64> {
    let mut packed = packed_words_uniform(bits, value);
    let per_word = 64 / bits as usize;
    let last_index = BLOCKS_PER_SECTION - 1;
    let shift = (last_index % per_word) * bits as usize;
    let mask = (1u64 << bits) - 1;
    packed[last_index / per_word] &= !(mask << shift);
    packed[last_index / per_word] |= (last & mask) << shift;
    packed
}

fn golden_snapshot() -> protocol::ChunkSnapshot {
    let mut sections = Vec::with_capacity(SECTIONS_PER_CHUNK);
    for y in 0..SECTIONS_PER_CHUNK {
        let section = match y % 4 {
            0 => SectionData::single(y as i32, (y % 6) as u16),
            1 => SectionData::indexed(y as i32, 4, vec![0, 2, 3], packed_words(4, 3, y)),
            2 => SectionData::indexed(
                y as i32,
                8,
                vec![0, 1, 2, 3, 4, 5, 27, 34],
                packed_words(8, 8, y),
            ),
            _ => SectionData::direct(y as i32, packed_words(15, 35, y)),
        };
        sections.push(section);
    }
    protocol::ChunkSnapshot::new(
        Dimension::OVERWORLD,
        -3,
        7,
        19,
        sections,
        uniform_biome_sections(BiomeId::PLAINS.get()),
    )
    .expect("golden snapshot")
}

fn single_sections() -> Vec<SectionData> {
    (0..SECTIONS_PER_CHUNK)
        .map(|y| SectionData::single(y as i32, y as u16))
        .collect()
}

fn mixed_sections() -> Vec<SectionData> {
    let mut sections = Vec::with_capacity(SECTIONS_PER_CHUNK);
    for y in 0..SECTIONS_PER_CHUNK {
        let section = match y {
            0..=5 => SectionData::single(y as i32, y as u16),
            6..=11 => SectionData::indexed(y as i32, 4, vec![1, 2], packed_words(4, 2, y)),
            12..=17 => {
                SectionData::indexed(y as i32, 8, (0..91u16).collect(), packed_words(8, 91, y))
            }
            23 => SectionData::direct(y as i32, packed_words_with_last(15, 1, 90)),
            _ => SectionData::direct(y as i32, packed_words_uniform(15, 1)),
        };
        sections.push(section);
    }
    sections
}

fn mixed_snapshot() -> protocol::ChunkSnapshot {
    protocol::ChunkSnapshot::new(
        Dimension::DEPTHS,
        -1,
        0,
        1,
        mixed_sections(),
        uniform_biome_sections(BiomeId::PLAINS.get()),
    )
    .expect("the canonical mixed snapshot is valid")
}

fn assert_frame_pins(frame: &[u8], logical_len: usize) {
    assert!(frame.len() >= 13, "frame is too short to carry a header");
    assert_eq!(&frame[0..4], &[0x28, 0xb5, 0x2f, 0xfd], "zstd magic");
    assert_eq!(frame[4], 0xa4, "frame header descriptor");
    assert_eq!(
        &frame[5..9],
        &(logical_len as u32).to_le_bytes(),
        "frame content size must equal the logical length"
    );
}

fn encode_with_codec(codec: &mut ProtocolCodec, packet: &protocol::ChunkSnapshot) -> Vec<u8> {
    let mut dst = vec![0u8; MAX_COMPRESSED_SNAPSHOT];
    let written = codec
        .encode_snapshot_into(packet, &mut dst)
        .expect("the canonical snapshot encodes");
    dst.truncate(written);
    dst
}

#[test]
fn snapshot_committed_fixture_decodes_to_the_golden_logical_payload() {
    let fixture = read_go_snapshot_fixture();
    let snapshot = golden_snapshot();
    let logical = snapshot
        .encode_logical_checked()
        .expect("the golden snapshot encodes logically");

    let envelope = protocol::ChunkSnapshot::decode_envelope(&fixture).expect("fixture envelope");
    assert_eq!(envelope.decoded_length(), 86_343);
    assert_eq!(envelope.compressed().len(), 451);
    assert_eq!(
        envelope.decompress().expect("fixture logical"),
        logical,
        "the Go fixture's logical payload is not reproduced byte for byte"
    );
    assert_eq!(
        protocol::ChunkSnapshot::decode(&fixture).expect("fixture decode"),
        snapshot
    );

    let mut codec = ProtocolCodec::new().expect("snapshot codec");
    let reencoded = encode_with_codec(&mut codec, &snapshot);
    assert_frame_pins(&fixture[8..], logical.len());
    assert_frame_pins(&reencoded[8..], logical.len());
    assert_eq!(
        &fixture[fixture.len() - 4..],
        &reencoded[reencoded.len() - 4..],
        "xxhash-64 content checksum must match across implementations"
    );
}

#[test]
fn snapshot_rust_fixture_matches_current_owned_codec_output() {
    let fixture = read_rust_snapshot_fixture();
    let mut codec = ProtocolCodec::new().expect("snapshot codec");
    assert_eq!(
        encode_with_codec(&mut codec, &golden_snapshot()),
        fixture,
        "the Go-decoded Rust fixture must track the current owned encoder"
    );
}

#[test]
fn snapshot_declared_zstd_window_above_go_limit_is_refused() {
    for window_descriptor in [0x59, 0x88] {
        let payload = go_fixture_with_zstd_window(window_descriptor);
        assert!(
            matches!(
                protocol::ChunkSnapshot::decode(&payload),
                Err(ProtocolError::Integrity)
            ),
            "one-shot decode accepted oversized zstd window {window_descriptor:#x}"
        );
        let mut codec = ProtocolCodec::new().expect("snapshot codec");
        assert!(
            matches!(
                codec.decode_snapshot(&payload),
                Err(ProtocolError::Integrity)
            ),
            "owned decode accepted oversized zstd window {window_descriptor:#x}"
        );
    }
}

#[test]
fn snapshot_declared_zstd_window_at_go_limit_is_accepted() {
    let payload = go_fixture_with_zstd_window(0x58);
    let expected = golden_snapshot();
    assert_eq!(
        protocol::ChunkSnapshot::decode(&payload).expect("one-shot exact-limit decode"),
        expected
    );
    let mut codec = ProtocolCodec::new().expect("snapshot codec");
    assert_eq!(
        codec
            .decode_snapshot(&payload)
            .expect("owned exact-limit decode"),
        expected
    );
}

#[test]
fn snapshot_logical_encoding_round_trips_deterministically() {
    let snapshot = mixed_snapshot();
    let logical = snapshot
        .encode_logical_checked()
        .expect("the mixed snapshot encodes logically");
    assert_eq!(logical.len(), 87_327);
    assert_eq!(
        protocol::ChunkSnapshot::decode_logical(&logical).expect("logical decode"),
        snapshot
    );
    let mut codec = ProtocolCodec::new().expect("snapshot codec");
    let payload = encode_with_codec(&mut codec, &snapshot);
    let own_logical = protocol::ChunkSnapshot::decode_envelope(&payload)
        .expect("envelope")
        .decompress()
        .expect("own logical");
    assert_eq!(
        own_logical, logical,
        "the logical payload is not deterministic"
    );
    let second = encode_with_codec(&mut codec, &snapshot);
    assert_eq!(second, payload, "the owned context is not deterministic");
}

#[test]
fn snapshot_codec_round_trips_the_mixed_vector_and_reuses_one_context() {
    let snapshot = mixed_snapshot();
    let logical = snapshot
        .encode_logical_checked()
        .expect("the mixed snapshot encodes logically");
    let mut codec = ProtocolCodec::new().expect("snapshot codec");

    let payload = encode_with_codec(&mut codec, &snapshot);
    assert_eq!(
        &payload[0..4],
        &(logical.len() as u32).to_le_bytes(),
        "declared decoded length"
    );
    assert_eq!(
        &payload[4..8],
        &((payload.len() - 8) as u32).to_le_bytes(),
        "declared compressed length"
    );
    assert_frame_pins(&payload[8..], logical.len());

    let decoded = codec
        .decode_snapshot(&payload)
        .expect("the codec decodes its own output");
    assert_eq!(decoded, snapshot);
    assert_eq!(decoded.sections.len(), SECTIONS_PER_CHUNK);
    assert_eq!(decoded.dimension, Dimension::DEPTHS);
    assert_eq!((decoded.chunk_x, decoded.chunk_z), (-1, 0));
    assert_eq!(decoded.revision, 1);
    for (index, section) in decoded.sections.iter().enumerate() {
        assert_eq!(section.y, index as i32, "section Y at index {index}");
    }
    let own_logical = protocol::ChunkSnapshot::decode_envelope(&payload)
        .expect("envelope")
        .decompress()
        .expect("own logical");
    assert_eq!(own_logical, logical);

    let all_single = protocol::ChunkSnapshot::new(
        Dimension::DEPTHS,
        -1,
        0,
        1,
        single_sections(),
        uniform_biome_sections(BiomeId::PLAINS.get()),
    )
    .expect("the all-single snapshot is valid");
    let second = encode_with_codec(&mut codec, &all_single);
    assert_eq!(
        codec
            .decode_snapshot(&second)
            .expect("decode the second payload"),
        all_single
    );
}

#[test]
fn snapshot_sections_pop_after_construction_returns_a_typed_error() {
    let mut snapshot = mixed_snapshot();
    snapshot.sections.pop();
    assert_eq!(
        snapshot.encode_logical_checked(),
        Err(ProtocolError::InvalidRange),
        "a 23-section column is the count boundary"
    );
    let mut codec = ProtocolCodec::new().expect("snapshot codec");
    let mut dst = vec![SENTINEL; 4096];
    assert_eq!(
        codec.encode_snapshot_into(&snapshot, &mut dst),
        Err(ProtocolError::InvalidRange),
        "the value error wins over any capacity question"
    );
    assert!(
        dst.iter().all(|byte| *byte == SENTINEL),
        "a value refusal modified the destination"
    );
}

#[test]
fn snapshot_invalid_value_wins_over_short_capacity() {
    struct SnapshotMutationCase<'a> {
        label: &'a str,
        mutate: Box<dyn Fn(&mut protocol::ChunkSnapshot) + 'a>,
        error: ProtocolError,
    }

    let mutations = vec![
        SnapshotMutationCase {
            label: "revision zero after construction",
            mutate: Box::new(|snapshot: &mut protocol::ChunkSnapshot| snapshot.revision = 0),
            error: ProtocolError::InvalidRange,
        },
        SnapshotMutationCase {
            label: "section removed after construction",
            mutate: Box::new(|snapshot: &mut protocol::ChunkSnapshot| {
                snapshot.sections.pop();
            }),
            error: ProtocolError::InvalidRange,
        },
        SnapshotMutationCase {
            label: "adjacent sections with swapped Y after construction",
            mutate: Box::new(|snapshot: &mut protocol::ChunkSnapshot| {
                snapshot.sections.swap(3, 4);
            }),
            error: ProtocolError::InvalidRange,
        },
        SnapshotMutationCase {
            label: "palette slot beyond the palette after construction",
            mutate: Box::new(|snapshot: &mut protocol::ChunkSnapshot| {
                snapshot.sections[6].packed[0] |= 2;
            }),
            error: ProtocolError::InvalidRange,
        },
        SnapshotMutationCase {
            label: "direct word with high bits after construction",
            mutate: Box::new(|snapshot: &mut protocol::ChunkSnapshot| {
                snapshot.sections[18].packed[0] |= 1 << 60;
            }),
            error: ProtocolError::InvalidRange,
        },
    ];
    let mut codec = ProtocolCodec::new().expect("snapshot codec");
    for SnapshotMutationCase {
        label,
        mutate,
        error,
    } in mutations
    {
        let mut snapshot = mixed_snapshot();
        mutate(&mut snapshot);
        assert_eq!(
            snapshot.validate(),
            Err(error),
            "{label}: validate disagrees with the mutation"
        );
        assert_eq!(
            snapshot.encode_logical_checked(),
            Err(error),
            "{label}: encode_logical_checked disagrees with the mutation"
        );
        for available in [0usize, 1, 64, 4096] {
            let mut dst = vec![SENTINEL; available];
            assert_eq!(
                codec.encode_snapshot_into(&snapshot, &mut dst),
                Err(error),
                "{label}: a destination of {available} bytes masks the value error"
            );
            assert!(
                dst.iter().all(|byte| *byte == SENTINEL),
                "{label}: a destination of {available} bytes was modified on a value refusal"
            );
        }
    }
}

#[test]
fn snapshot_short_destination_is_refused_with_every_byte_unchanged() {
    let snapshot = mixed_snapshot();
    let logical = snapshot
        .encode_logical_checked()
        .expect("the mixed snapshot encodes logically");
    let mut codec = ProtocolCodec::new().expect("snapshot codec");

    let payload = encode_with_codec(&mut codec, &snapshot);
    let needed = payload.len();
    for available in [0usize, needed - 1, needed - 8, 8] {
        let mut dst = vec![SENTINEL; available];
        assert_eq!(
            codec.encode_snapshot_into(&snapshot, &mut dst),
            Err(ProtocolError::OutputTooSmall { needed, available }),
            "short destination of {available} bytes reports the wrong error"
        );
        assert!(
            dst.iter().all(|byte| *byte == SENTINEL),
            "short destination of {available} bytes was modified"
        );
    }

    let mut exact = vec![SENTINEL; needed];
    let written = codec
        .encode_snapshot_into(&snapshot, &mut exact)
        .expect("the exact destination accepts the record");
    assert_eq!(written, needed);
    assert_eq!(exact, payload);
    let mut padded = vec![SENTINEL; needed + 3];
    let written = codec
        .encode_snapshot_into(&snapshot, &mut padded)
        .expect("the padded destination accepts the record");
    assert_eq!(written, needed);
    assert_eq!(&padded[..needed], payload.as_slice());
    assert!(
        padded[needed..].iter().all(|byte| *byte == SENTINEL),
        "the padded write touched bytes beyond the record"
    );
    assert_eq!(logical.len(), 87_327);
}

#[test]
fn snapshot_single_and_dense_biomes_round_trip_and_reject_invalid_payloads() {
    let mut dense_cells = vec![BiomeId::PLAINS.get(); BIOMES_PER_SECTION];
    dense_cells[0] = BiomeId::BIRCH_FOREST.get();
    dense_cells[27] = BiomeId::TAIGA.get();
    dense_cells[BIOMES_PER_SECTION - 1] = BiomeId::MOUNTAINS.get();

    let mut biomes = uniform_biome_sections(BiomeId::FOREST.get());
    biomes[0] = BiomeSectionData::single(BiomeId::OCEAN.get());
    biomes[5] = BiomeSectionData::dense(dense_cells.clone());
    biomes[SECTIONS_PER_CHUNK - 1] = BiomeSectionData::single(BiomeId::DEPTHS.get());

    let snapshot =
        protocol::ChunkSnapshot::new(Dimension::OVERWORLD, 4, -9, 12, single_sections(), biomes)
            .expect("mixed single and dense biomes are valid");
    let logical = snapshot
        .encode_logical_checked()
        .expect("logical payload encodes");
    assert_eq!(logical.len(), snapshot.logical_size());

    let mut codec = ProtocolCodec::new().expect("snapshot codec");
    let wire = encode_with_codec(&mut codec, &snapshot);
    let decoded = codec
        .decode_snapshot(&wire)
        .expect("mixed biome snapshot decodes");
    assert_eq!(decoded, snapshot);

    // Reject wrong biome section count (23).
    assert_eq!(
        protocol::ChunkSnapshot::new(
            Dimension::OVERWORLD,
            0,
            0,
            1,
            single_sections(),
            vec![BiomeSectionData::single(0); SECTIONS_PER_CHUNK - 1],
        ),
        Err(ProtocolError::InvalidRange)
    );

    // Reject unregistered single biome ID.
    let mut bad_single = uniform_biome_sections(0);
    bad_single[3] = BiomeSectionData::single(BIOME_ID_MAX);
    assert_eq!(
        protocol::ChunkSnapshot::new(Dimension::OVERWORLD, 0, 0, 1, single_sections(), bad_single,),
        Err(ProtocolError::InvalidEnum)
    );

    // Reject wrong dense length (63).
    let mut short_dense = uniform_biome_sections(0);
    short_dense[2] = BiomeSectionData::dense(vec![0; BIOMES_PER_SECTION - 1]);
    assert_eq!(
        protocol::ChunkSnapshot::new(
            Dimension::OVERWORLD,
            0,
            0,
            1,
            single_sections(),
            short_dense,
        ),
        Err(ProtocolError::InvalidRange)
    );

    // Reject unregistered biome ID inside dense section.
    let mut bad_dense_cells = vec![0; BIOMES_PER_SECTION];
    bad_dense_cells[63] = BIOME_ID_MAX;
    let mut bad_dense = uniform_biome_sections(0);
    bad_dense[4] = BiomeSectionData::dense(bad_dense_cells);
    assert_eq!(
        protocol::ChunkSnapshot::new(Dimension::OVERWORLD, 0, 0, 1, single_sections(), bad_dense,),
        Err(ProtocolError::InvalidEnum)
    );

    // Reject unknown biome storage tag (2) and unregistered ID on the wire.
    let all_single = protocol::ChunkSnapshot::new(
        Dimension::OVERWORLD,
        0,
        0,
        1,
        single_sections(),
        uniform_biome_sections(BiomeId::PLAINS.get()),
    )
    .expect("all single");
    let single_logical = all_single.encode_logical_checked().expect("logical");
    let biome_offset = single_logical.len() - SECTIONS_PER_CHUNK * 2;

    let mut unknown_storage = single_logical.clone();
    unknown_storage[biome_offset] = 2;
    assert_eq!(
        protocol::ChunkSnapshot::decode_logical(&unknown_storage),
        Err(ProtocolError::InvalidEnum)
    );

    let mut wire_bad_id = single_logical.clone();
    wire_bad_id[biome_offset + 1] = BIOME_ID_MAX;
    assert_eq!(
        protocol::ChunkSnapshot::decode_logical(&wire_bad_id),
        Err(ProtocolError::InvalidEnum)
    );

    assert_eq!(
        protocol::ChunkSnapshot::decode_logical(&single_logical[..single_logical.len() - 1]),
        Err(ProtocolError::Truncated)
    );
}

#[test]
fn snapshot_compressed_layer_negatives_are_refused_at_their_boundary() {
    let snapshot = mixed_snapshot();
    let mut codec = ProtocolCodec::new().expect("snapshot codec");
    let valid = encode_with_codec(&mut codec, &snapshot);

    let mut compressed_cap = valid.clone();
    compressed_cap[4..8].copy_from_slice(&1_048_577u32.to_le_bytes());
    let mut decoded_cap = valid.clone();
    decoded_cap[0..4].copy_from_slice(&2_097_153u32.to_le_bytes());
    let mut truncated = valid.clone();
    truncated.truncate(truncated.len() - 5);
    let mut bad_checksum = valid.clone();
    let last = bad_checksum.len() - 1;
    bad_checksum[last] ^= 0xff;

    let cases: Vec<(&str, Vec<u8>, ProtocolError)> = vec![
        (
            "compressed length above the cap",
            compressed_cap,
            ProtocolError::FrameTooLarge,
        ),
        (
            "decoded length above the cap",
            decoded_cap,
            ProtocolError::FrameTooLarge,
        ),
        ("truncated zstd frame", truncated, ProtocolError::Truncated),
        ("checksum failure", bad_checksum, ProtocolError::Integrity),
    ];
    for (label, payload, error) in cases {
        assert_eq!(
            codec.decode_snapshot(&payload),
            Err(error),
            "{label}: the owned decoder context reports the wrong variant"
        );
        assert_eq!(
            protocol::ChunkSnapshot::decode(&payload),
            Err(error),
            "{label}: the one-shot decode path disagrees with the owned context"
        );
    }

    let mut cap_with_garbage = valid.clone();
    cap_with_garbage[4..8].copy_from_slice(&1_048_577u32.to_le_bytes());
    cap_with_garbage[9] ^= 0xff;
    assert_eq!(
        codec.decode_snapshot(&cap_with_garbage),
        Err(ProtocolError::FrameTooLarge),
        "a ceiling violation must not reach the decompressor"
    );

    let mut over_declared = valid.clone();
    let declared = u32::from_le_bytes(over_declared[0..4].try_into().unwrap());
    over_declared[0..4].copy_from_slice(&(declared + 64).to_le_bytes());
    assert_eq!(
        codec.decode_snapshot(&over_declared),
        Err(ProtocolError::Truncated),
        "a declared decoded length the frame cannot back is truncated, not integrity"
    );

    for length in 0..8 {
        assert_eq!(
            codec.decode_snapshot(&valid[..length]),
            Err(ProtocolError::Truncated),
            "accepted a truncated envelope at {length} bytes"
        );
    }
    let mut trailing = valid.clone();
    trailing.push(0);
    assert_eq!(
        codec.decode_snapshot(&trailing),
        Err(ProtocolError::Truncated),
        "one trailing byte is the envelope's remaining-length boundary"
    );
}

#[test]
fn snapshot_expansion_beyond_the_decoded_ceiling_is_refused() {
    let mut codec = ProtocolCodec::new().expect("snapshot codec");
    let bomb = vec![0u8; MAX_DECODED_SNAPSHOT + 1];
    let frame = zstd::bulk::compress(&bomb, 3).expect("compress test-only bomb");
    assert!(frame.len() <= MAX_COMPRESSED_SNAPSHOT);
    let mut payload = Vec::with_capacity(8 + frame.len());
    payload.extend_from_slice(&(MAX_DECODED_SNAPSHOT as u32).to_le_bytes());
    payload.extend_from_slice(&(frame.len() as u32).to_le_bytes());
    payload.extend_from_slice(&frame);
    assert_eq!(
        codec.decode_snapshot(&payload),
        Err(ProtocolError::Integrity),
        "the expansion bomb must be refused by the bounded decompression"
    );

    let snapshot = mixed_snapshot();
    let payload = encode_with_codec(&mut codec, &snapshot);
    assert!(
        payload.len() - 8 <= MAX_COMPRESSED_SNAPSHOT,
        "the canonical frame must stay under the compressed ceiling"
    );
}

#[test]
fn snapshot_packet_id_is_pinned() {
    assert_eq!(protocol::ChunkSnapshot::PACKET_ID, 0);
    assert_eq!(MAX_COMPRESSED_SNAPSHOT, 1 << 20);
    assert_eq!(MAX_DECODED_SNAPSHOT, 2 << 20);
}
