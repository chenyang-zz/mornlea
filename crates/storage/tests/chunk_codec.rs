mod support;

use storage::{
    BiomeSnapshot, CHUNK_ENVELOPE_LENGTH, CHUNK_MAX_DECODED_CHUNK, Chunk, ChunkCodec, ChunkKey,
    ChunkSave, ContainerSnapshot, DropSlot, ItemStack, StorageError, StorageKind,
    chunk_logical_len, chunk_logical_wire_len_for_test, decode_chunk, decode_chunk_logical,
    encode_chunk, encode_chunk_logical, uniform_biome_sections,
};
use support::chunk_safety::{activate_chest, activate_furnace, empty_save, set_section_block};

const SECTION_CELLS: usize = 4096;

fn packed_words(bits: u8, slots: &[(usize, u64)]) -> Vec<u64> {
    let per_word = 64 / bits as usize;
    let mut words = vec![0u64; SECTION_CELLS.div_ceil(per_word)];
    for &(index, slot) in slots {
        words[index / per_word] |= slot << ((index % per_word) * bits as usize);
    }
    words
}

fn all_air_save() -> storage::ChunkSave {
    empty_save()
}

fn worst_indexed_palette_save() -> storage::ChunkSave {
    let mut save = empty_save();
    let palette8_len = usize::from(domain::blocks::BLOCK_ID_MAX).min(256);
    let palette8: Vec<u16> = (0..palette8_len as u16).collect();
    let packed8 = packed_words(
        8,
        &[
            (0, (palette8_len - 1) as u64),
            (100, 18),
            (SECTION_CELLS - 1, 0),
        ],
    );
    save.chunk.sections[0] = ContainerSnapshot {
        kind: StorageKind::Indexed,
        bits: 8,
        single: 0,
        palette: palette8,
        packed: packed8,
    };
    save
}

fn assert_len_matches_encode(save: &ChunkSave) {
    let len = chunk_logical_len(save).expect("preflight");
    let bytes = encode_chunk_logical(save.key, save.revision, &save.chunk).expect("encode logical");
    assert_eq!(len, bytes.len());
}

fn assert_preflight_corrupt(save: &ChunkSave) {
    match chunk_logical_len(save) {
        Err(StorageError::Corrupt(_)) => {}
        other => panic!("expected corrupt preflight, got {other:?}"),
    }
}

#[test]
fn logical_air_chunk_length_matches_encode() {
    assert_len_matches_encode(&all_air_save());
}

#[test]
fn logical_worst_indexed_palette_length_matches_encode() {
    assert_len_matches_encode(&worst_indexed_palette_save());
}

#[test]
fn logical_rejects_revision_zero() {
    let zero = ChunkSave {
        revision: 0,
        ..all_air_save()
    };
    assert_preflight_corrupt(&zero);
}

#[test]
fn logical_rejects_invalid_dimension() {
    let mut save = all_air_save();
    save.key.dimension = 2;
    assert_preflight_corrupt(&save);
}

#[test]
fn logical_rejects_wrong_section_count() {
    for len in [23usize, 25] {
        let mut save = all_air_save();
        save.chunk.sections.truncate(len.min(24));
        while save.chunk.sections.len() < len {
            save.chunk.sections.push(ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: Vec::new(),
                packed: Vec::new(),
            });
        }
        assert_preflight_corrupt(&save);
    }
}

#[test]
fn logical_rejects_invalid_palette() {
    let mut save = all_air_save();
    save.chunk.sections[0] = ContainerSnapshot {
        kind: StorageKind::Indexed,
        bits: 4,
        single: 0,
        palette: vec![0],
        packed: vec![1; 256],
    };
    assert_preflight_corrupt(&save);
}

#[test]
fn logical_rejects_active_furnace_on_air() {
    let mut save = all_air_save();
    activate_furnace(&mut save, 0, 0);
    assert_preflight_corrupt(&save);
}

#[test]
fn logical_current_container_slots_round_trip() {
    let mut save = all_air_save();
    set_section_block(&mut save, 0, 9);
    set_section_block(&mut save, 4096, 11);
    activate_furnace(&mut save, 0, 0);
    activate_chest(&mut save, 0, 4096);
    save.chunk.drops[0] = DropSlot {
        generation: 1,
        active: true,
        stack: ItemStack {
            item: 1,
            count: 1,
            durability: 0,
            components: None,
        },
        block_index: 2,
        ..DropSlot::default()
    };
    let bytes = encode_chunk(&save).expect("encode current slots");
    let decoded = decode_chunk(save.key, save.revision, &bytes).expect("decode current slots");
    assert_eq!(decoded.chunk, save.chunk);
}

#[test]
fn logical_extended_container_states_round_trip_and_reject_non_containers() {
    use domain::blocks::{Axis, BlockState, ChestType, HorizontalFacing};

    for facing in HorizontalFacing::ALL {
        for lit in [false, true] {
            let mut save = all_air_save();
            set_section_block(&mut save, 0, BlockState::furnace(facing, lit).id());
            activate_furnace(&mut save, 0, 0);
            let bytes = encode_chunk(&save).expect("encode extended furnace state");
            let decoded =
                decode_chunk(save.key, save.revision, &bytes).expect("decode extended furnace");
            assert_eq!(decoded.chunk, save.chunk);
        }
        for chest_type in ChestType::ALL {
            let mut save = all_air_save();
            set_section_block(&mut save, 4096, BlockState::chest(facing, chest_type).id());
            activate_chest(&mut save, 0, 4096);
            let bytes = encode_chunk(&save).expect("encode extended chest state");
            let decoded =
                decode_chunk(save.key, save.revision, &bytes).expect("decode extended chest");
            assert_eq!(decoded.chunk, save.chunk);
        }
    }

    let mut bad_furnace = all_air_save();
    set_section_block(&mut bad_furnace, 0, BlockState::oak_log(Axis::X).id());
    activate_furnace(&mut bad_furnace, 0, 0);
    assert_preflight_corrupt(&bad_furnace);

    let mut bad_chest = all_air_save();
    set_section_block(&mut bad_chest, 4096, BlockState::oak_log(Axis::X).id());
    activate_chest(&mut bad_chest, 0, 4096);
    assert_preflight_corrupt(&bad_chest);
}

#[test]
fn logical_worst_legal_payload_stays_below_decoded_cap() {
    let save = worst_indexed_palette_save();
    let len = chunk_logical_len(&save).expect("worst legal representable");
    assert!(len < CHUNK_MAX_DECODED_CHUNK);
}

#[test]
fn logical_preflight_rejects_wire_length_above_decoded_cap() {
    let huge_palette = vec![0u16; (CHUNK_MAX_DECODED_CHUNK / 2).max(1)];
    let chunk = Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: huge_palette,
                packed: Vec::new(),
            };
            24
        ],
        biomes: uniform_biome_sections(0),
        drops: vec![DropSlot::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    };
    match chunk_logical_wire_len_for_test(&chunk) {
        Err(StorageError::Corrupt(detail)) => {
            assert!(detail.contains("exceeds limit") || detail.contains("overflow"));
        }
        other => panic!("expected corrupt cap or overflow, got {other:?}"),
    }
}

#[test]
fn logical_air_length_matches_current_slot_layout() {
    let save = all_air_save();
    let section_bytes = 16 * 24;
    let biome_bytes = 2 * 24;
    let expected = 28 + section_bytes + biome_bytes + 32 * 19 + 32 * 29 + 16 * 144;
    let len = chunk_logical_len(&save).expect("air chunk");
    assert_eq!(len, expected);
    assert_len_matches_encode(&save);
}

#[test]
fn biome_single_and_dense_sections_round_trip_and_validate() {
    let mut save = all_air_save();
    save.chunk.biomes[0] = BiomeSnapshot::Single(domain::BiomeId::DEPTHS.get());
    let dense_a: [u8; domain::BIOMES_PER_SECTION] =
        std::array::from_fn(|i| (i as u8) % domain::BIOME_ID_MAX);
    let dense_b: [u8; domain::BIOMES_PER_SECTION] =
        std::array::from_fn(|i| ((i * 3 + 1) as u8) % domain::BIOME_ID_MAX);
    save.chunk.biomes[5] = BiomeSnapshot::Dense(Box::new(dense_a));
    save.chunk.biomes[23] = BiomeSnapshot::Dense(Box::new(dense_b));

    let air_len = chunk_logical_len(&all_air_save()).expect("air logical len");
    assert_eq!(
        chunk_logical_len(&save).expect("mixed biomes len"),
        air_len + 2 * 63
    );
    assert_len_matches_encode(&save);

    let encoded = encode_chunk(&save).expect("encode mixed biomes");
    let decoded = decode_chunk(save.key, save.revision, &encoded).expect("decode mixed biomes");
    assert_eq!(decoded, save);

    let mut codec = ChunkCodec::try_new().expect("codec");
    let mut buf = vec![0u8; encoded.len()];
    let written = codec.encode_into(&save, &mut buf).expect("codec encode");
    assert_eq!(&buf[..written], encoded.as_slice());
    let decoded_codec = codec
        .decode(save.key, save.revision, &buf[..written])
        .expect("codec decode");
    assert_eq!(decoded_codec, save);

    for len in [23usize, 25] {
        let mut wrong_count = all_air_save();
        wrong_count.chunk.biomes.truncate(len.min(24));
        while wrong_count.chunk.biomes.len() < len {
            wrong_count.chunk.biomes.push(BiomeSnapshot::Single(0));
        }
        assert_preflight_corrupt(&wrong_count);
        assert!(matches!(
            encode_chunk(&wrong_count),
            Err(StorageError::Corrupt(_))
        ));
    }

    let mut bad_single = all_air_save();
    bad_single.chunk.biomes[4] = BiomeSnapshot::Single(domain::BIOME_ID_MAX);
    assert_preflight_corrupt(&bad_single);
    assert!(matches!(
        encode_chunk(&bad_single),
        Err(StorageError::Corrupt(_))
    ));

    let mut bad_dense = all_air_save();
    let mut cells = [0u8; domain::BIOMES_PER_SECTION];
    cells[domain::BIOMES_PER_SECTION - 1] = domain::BIOME_ID_MAX;
    bad_dense.chunk.biomes[11] = BiomeSnapshot::Dense(Box::new(cells));
    assert_preflight_corrupt(&bad_dense);
    assert!(matches!(
        encode_chunk(&bad_dense),
        Err(StorageError::Corrupt(_))
    ));

    let logical = encode_chunk_logical(save.key, save.revision, &save.chunk).expect("logical");
    let biome_offset = 28 + 24 * 16;

    let mut unknown_kind = logical.clone();
    unknown_kind[biome_offset] = 2;
    assert!(matches!(
        decode_chunk_logical(save.key, save.revision, &unknown_kind),
        Err(StorageError::Corrupt(_))
    ));

    let mut wire_bad_single = logical.clone();
    wire_bad_single[biome_offset + 1] = domain::BIOME_ID_MAX;
    assert!(matches!(
        decode_chunk_logical(save.key, save.revision, &wire_bad_single),
        Err(StorageError::Corrupt(_))
    ));

    let mut wire_bad_dense = logical.clone();
    let dense5_offset = biome_offset + 5 * 2;
    assert_eq!(wire_bad_dense[dense5_offset], 1);
    wire_bad_dense[dense5_offset + 1 + 17] = domain::BIOME_ID_MAX;
    assert!(matches!(
        decode_chunk_logical(save.key, save.revision, &wire_bad_dense),
        Err(StorageError::Corrupt(_))
    ));

    let truncated_biomes = &logical[..dense5_offset + 10];
    assert!(matches!(
        decode_chunk_logical(save.key, save.revision, truncated_biomes),
        Err(StorageError::Corrupt(_))
    ));
}

fn assert_frame_header(frame: &[u8], declared_decoded_length: &[u8]) {
    assert_eq!(&frame[..4], &[0x28, 0xB5, 0x2F, 0xFD], "zstd frame magic");
    assert_eq!(frame[4], 0x64, "frame header descriptor");
    let declared = u32::from_le_bytes(declared_decoded_length.try_into().expect("four bytes"));
    let content = u32::from(u16::from_le_bytes([frame[5], frame[6]])) + 256;
    assert_eq!(content, declared, "frame content size");
}

fn encode_reference(save: &ChunkSave) -> Vec<u8> {
    encode_chunk(save).expect("free encode")
}

#[test]
fn context_fresh_and_reused_matches_free_api() {
    let save = empty_save();
    let expected = encode_reference(&save);
    let decoded_free = decode_chunk(save.key, save.revision, &expected).expect("free decode");
    assert_eq!(decoded_free, save);

    let mut fresh = ChunkCodec::try_new().expect("context");
    let mut buf = vec![0u8; expected.len() + 16];
    let written = fresh.encode_into(&save, &mut buf).expect("encode fresh");
    assert_eq!(written, expected.len());
    assert_eq!(&buf[..written], expected.as_slice());
    assert_frame_header(&buf[CHUNK_ENVELOPE_LENGTH..], &buf[28..32]);

    let decoded_fresh = fresh
        .decode(save.key, save.revision, &buf[..written])
        .expect("decode fresh");
    assert_eq!(decoded_fresh, decoded_free);

    let written_reuse = fresh
        .encode_into(&save, &mut buf[..written + 8])
        .expect("encode reuse");
    assert_eq!(written_reuse, expected.len());
    assert_eq!(&buf[..written_reuse], expected.as_slice());
    let decoded_reuse = fresh
        .decode(save.key, save.revision, &buf[..written_reuse])
        .expect("decode reuse");
    assert_eq!(decoded_reuse, decoded_free);
}

#[test]
fn context_buffer_canaries_respect_capacity() {
    let save = empty_save();
    let expected = encode_reference(&save);
    let n = expected.len();
    let mut codec = ChunkCodec::try_new().expect("context");

    let mut short = vec![0xA5; n - 1];
    assert_eq!(
        codec.encode_into(&save, &mut short),
        Err(StorageError::OutputTooSmall {
            needed: n,
            available: n - 1,
        })
    );
    assert!(short.iter().all(|&b| b == 0xA5));

    let mut exact = vec![0xA5; n];
    assert_eq!(codec.encode_into(&save, &mut exact).expect("exact"), n);
    assert_eq!(&exact[..n], expected.as_slice());

    let mut larger = vec![0xA5; n + 7];
    assert_eq!(codec.encode_into(&save, &mut larger).expect("larger"), n);
    assert_eq!(&larger[..n], expected.as_slice());
    assert!(larger[n..].iter().all(|&b| b == 0xA5));
}

#[test]
fn context_invalid_aggregate_and_short_buffer_reports_corruption_first() {
    let mut invalid = empty_save();
    activate_furnace(&mut invalid, 0, 0);
    let n = encode_reference(&empty_save()).len();
    let mut codec = ChunkCodec::try_new().expect("context");
    let mut buf = vec![0xA5; n - 1];
    assert!(matches!(
        codec.encode_into(&invalid, &mut buf),
        Err(StorageError::Corrupt(_))
    ));
    assert!(buf.iter().all(|&b| b == 0xA5));
}

#[test]
fn context_decode_rejects_malformed_envelopes_without_value() {
    let save = empty_save();
    let valid = encode_reference(&save);
    let mut codec = ChunkCodec::try_new().expect("context");

    let wrong_key = ChunkKey {
        dimension: 1,
        ..save.key
    };
    assert!(codec.decode(wrong_key, save.revision, &valid).is_err());

    assert!(codec.decode(save.key, save.revision + 1, &valid).is_err());

    let mut huge_compressed = valid.clone();
    huge_compressed[32..36].copy_from_slice(&(((1 << 20) + 1) as u32).to_le_bytes());
    assert!(
        codec
            .decode(save.key, save.revision, &huge_compressed)
            .is_err()
    );

    let mut huge_decoded = valid.clone();
    huge_decoded[28..32].copy_from_slice(&((CHUNK_MAX_DECODED_CHUNK + 1) as u32).to_le_bytes());
    assert!(
        codec
            .decode(save.key, save.revision, &huge_decoded)
            .is_err()
    );

    let truncated = valid[..valid.len().saturating_sub(3)].to_vec();
    assert!(codec.decode(save.key, save.revision, &truncated).is_err());

    let mut bad_checksum = valid.clone();
    *bad_checksum.last_mut().expect("frame tail") ^= 0xff;
    assert!(
        codec
            .decode(save.key, save.revision, &bad_checksum)
            .is_err()
    );

    let bomb_payload = vec![0u8; CHUNK_MAX_DECODED_CHUNK + 1];
    let bomb_frame = zstd::bulk::compress(&bomb_payload, 3).expect("test bomb frame");
    let mut bomb_envelope = valid.clone();
    bomb_envelope[28..32].copy_from_slice(&(bomb_payload.len() as u32).to_le_bytes());
    bomb_envelope[32..36].copy_from_slice(&(bomb_frame.len() as u32).to_le_bytes());
    bomb_envelope.truncate(CHUNK_ENVELOPE_LENGTH);
    bomb_envelope.extend_from_slice(&bomb_frame);
    assert!(
        codec
            .decode(save.key, save.revision, &bomb_envelope)
            .is_err()
    );
}

#[test]
fn context_recovers_after_failures_like_a_fresh_context() {
    let save = empty_save();
    let valid = encode_reference(&save);
    let mut codec = ChunkCodec::try_new().expect("context");

    let mut bad_checksum = valid.clone();
    *bad_checksum.last_mut().expect("tail") ^= 0xff;
    assert!(
        codec
            .decode(save.key, save.revision, &bad_checksum)
            .is_err()
    );

    let recovered = codec
        .decode(save.key, save.revision, &valid)
        .expect("decode after single failure");
    let mut fresh = ChunkCodec::try_new().expect("fresh");
    let expected = fresh
        .decode(save.key, save.revision, &valid)
        .expect("fresh decode");
    assert_eq!(recovered, expected);
}

#[test]
fn context_two_independent_codecs_interleaved_share_no_state() {
    let save_a = empty_save();
    let mut save_b = empty_save();
    save_b.key.x = 4;
    save_b.revision = 2;
    save_b.chunk.sections[0].single = 3;

    let mut a = ChunkCodec::try_new().expect("a");
    let mut b = ChunkCodec::try_new().expect("b");
    let len_a = encode_reference(&save_a).len();
    let len_b = encode_reference(&save_b).len();
    let mut buf_a = vec![0u8; len_a];
    let mut buf_b = vec![0u8; len_b];

    a.encode_into(&save_a, &mut buf_a).expect("a encode");
    b.encode_into(&save_b, &mut buf_b).expect("b encode");
    let decoded_b = b
        .decode(save_b.key, save_b.revision, &buf_b)
        .expect("b decode");
    let decoded_a = a
        .decode(save_a.key, save_a.revision, &buf_a)
        .expect("a decode");

    assert_eq!(
        decoded_a,
        decode_chunk(save_a.key, save_a.revision, &buf_a).expect("free a")
    );
    assert_eq!(
        decoded_b,
        decode_chunk(save_b.key, save_b.revision, &buf_b).expect("free b")
    );
}
