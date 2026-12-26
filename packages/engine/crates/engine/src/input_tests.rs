use super::{InputError, MAX_REGISTRY_ENTRIES, MeshInput};

const BLOCKS_OFFSET: usize = 16;
const HEIGHTS_PRESENT_OFFSET: usize = BLOCKS_OFFSET + 27 * 4096 * 2;
const HEIGHTS_OFFSET: usize = HEIGHTS_PRESENT_OFFSET + 9;
const REGISTRY_OFFSET: usize = HEIGHTS_OFFSET + 9 * 256 * 2;
/// Reuse the production entry size constant so fixtures stay aligned with layout changes.
pub(crate) const ENTRY_BYTES: usize = super::REGISTRY_ENTRY_BYTES;

pub(crate) fn valid_input() -> Vec<u8> {
    let mut input = vec![0; REGISTRY_OFFSET + 3 * ENTRY_BYTES + 3 * 8];
    input[0..4].copy_from_slice(b"MGM1");
    input[4..8].copy_from_slice(&(-32_i32).to_le_bytes());
    input[8..10].copy_from_slice(&3_u16.to_le_bytes());
    input[10..12].copy_from_slice(&1_u16.to_le_bytes());
    input[12..14].copy_from_slice(&0_u16.to_le_bytes());
    input[14..16].copy_from_slice(&1_u16.to_le_bytes());

    let center_cell = BLOCKS_OFFSET + (13 * 4096 + ((2 << 8) | (3 << 4) | 1)) * 2;
    input[center_cell..center_cell + 2].copy_from_slice(&0x1234_u16.to_le_bytes());
    input[HEIGHTS_PRESENT_OFFSET + 4] = 1;
    let height = HEIGHTS_OFFSET + (4 * 256 + (5 << 4) + 3) * 2;
    input[height..height + 2].copy_from_slice(&(-33_i16).to_le_bytes());

    for (index, id) in [0_u16, 1, 40000].into_iter().enumerate() {
        let entry = REGISTRY_OFFSET + index * ENTRY_BYTES;
        input[entry..entry + 2].copy_from_slice(&id.to_le_bytes());
        input[entry + 2] = u8::from(id == 1);
        input[entry + 3] = if id == 40000 { 7 } else { 0 };
        for face in 0..6 {
            let material = id.wrapping_add(face as u16);
            input[entry + 4 + face * 2..entry + 6 + face * 2]
                .copy_from_slice(&material.to_le_bytes());
        }
        // A sparse water ID exercises both bytes on the unaligned input path.
        input[entry + 16] = if id == 40000 { 9 } else { 0 };
        input[entry + 17] = u8::from(id == 40000);
    }
    for (index, word) in [2_u64, 5, 1].into_iter().enumerate() {
        let offset = REGISTRY_OFFSET + 3 * ENTRY_BYTES + index * 8;
        input[offset..offset + 8].copy_from_slice(&word.to_le_bytes());
    }
    input
}

/// Builds a valid input with `count` registry entries to test the
/// `MAX_REGISTRY_ENTRIES` boundary directly.
fn input_with_registry_entries(count: usize) -> Vec<u8> {
    let words_per_row = count.div_ceil(64);
    let mut input = vec![0; REGISTRY_OFFSET + count * ENTRY_BYTES + count * words_per_row * 8];
    input[0..4].copy_from_slice(b"MGM1");
    input[8..10].copy_from_slice(&(count as u16).to_le_bytes());
    input[10..12].copy_from_slice(&(words_per_row as u16).to_le_bytes());
    // air=0, barrier=1; entry IDs 0..count are strictly increasing.
    input[12..14].copy_from_slice(&0_u16.to_le_bytes());
    input[14..16].copy_from_slice(&1_u16.to_le_bytes());
    for index in 0..count {
        let entry = REGISTRY_OFFSET + index * ENTRY_BYTES;
        input[entry..entry + 2].copy_from_slice(&(index as u16).to_le_bytes());
    }
    input
}

/// The registry entry cap must accept exactly `MAX_REGISTRY_ENTRIES` entries
/// and reject `MAX_REGISTRY_ENTRIES + 1`.
#[test]
fn accepts_exactly_max_registry_entries() {
    assert!(MeshInput::parse(&input_with_registry_entries(MAX_REGISTRY_ENTRIES)).is_ok());
    assert_eq!(
        MeshInput::parse(&input_with_registry_entries(MAX_REGISTRY_ENTRIES + 1)).unwrap_err(),
        InputError::Registry
    );
}

#[test]
fn parses_unaligned_little_endian_input_without_typed_casts() {
    let input = valid_input();
    let mut unaligned = vec![0xff];
    unaligned.extend_from_slice(&input);
    let parsed = MeshInput::parse(&unaligned[1..]).unwrap();

    assert_eq!(parsed.section_origin_y, -32);
    assert_eq!(parsed.air_id, 0);
    assert_eq!(parsed.barrier_id, 1);
    assert_eq!(parsed.block(1, 2, 3), 0x1234);
    assert_eq!(parsed.block(-17, 0, 0), 1);
    assert_eq!(parsed.column_height(3, 5), Some(-33));
    assert_eq!(parsed.column_height(3, -17), None);
    assert!(parsed.registry.opaque(1));
    assert!(!parsed.registry.opaque(30000));
    let entry = parsed.registry.entries().find(|e| e.id == 40000).unwrap();
    assert_eq!(entry.emission, 7);
    assert_eq!(entry.light_attenuation, 1);
    assert_eq!(entry.material[5], 40005);
    assert_eq!(parsed.registry.material(40000, 5), Some(40005));
    assert_eq!(parsed.registry.material(40000, 6), None);
    assert_eq!(parsed.registry.fluid_height(40000), Some(9));
    assert_eq!(parsed.registry.fluid_height(1), None);
    assert_eq!(parsed.registry.fluid_height(30000), None);
    assert!(parsed.registry.face_visible(1, 40000));
    assert!(!parsed.registry.face_visible(30000, 0));
}

/// Verifies model tag readback from byte offset 19 without mutating the
/// shared `valid_input` fixture used by other test suites.
#[test]
fn model_byte_is_parsed_from_offset_nineteen() {
    let mut tagged = valid_input();
    tagged[REGISTRY_OFFSET + ENTRY_BYTES + 19] = 3;
    let parsed = MeshInput::parse(&tagged).unwrap();
    assert_eq!(parsed.registry.model(1), 3);
    assert_eq!(parsed.registry.model(0), 0, "空气条目保持默认 model 0");
    assert_eq!(parsed.registry.model(30000), 0, "未登记编号缺省为默认 0");

    // All six non-default model tags (1..=5 torch forms, 6 bed) must be accepted.
    for tag in 1_u8..=6 {
        let mut bytes = valid_input();
        bytes[REGISTRY_OFFSET + ENTRY_BYTES + 19] = tag;
        assert!(
            MeshInput::parse(&bytes).is_ok(),
            "火把/床 model tag={tag} 必须合法"
        );
    }
}

/// Closed model tag set: values >= 7 must be rejected during entry validation
/// with `InputError::Registry` rather than silently falling back to default geometry.
#[test]
fn unknown_model_tags_are_rejected() {
    for tag in [7_u8, 8, 255] {
        let mut bytes = valid_input();
        bytes[REGISTRY_OFFSET + ENTRY_BYTES + 19] = tag;
        assert_eq!(
            MeshInput::parse(&bytes).unwrap_err(),
            InputError::Registry,
            "model tag={tag} 未被拒绝"
        );
    }
}

/// Verifies `block_top_raw` readback, fluid mutual exclusion, and sentinel
/// semantics on a local copy of `valid_input`.
#[test]
fn block_top_raw_readback_mutex_and_sentinel() {
    // A non-fluid entry (id=1) carrying 14 is valid and reads back as Some(14);
    // sentinel 0 and unregistered IDs read back as None.
    let mut sinkable = valid_input();
    sinkable[REGISTRY_OFFSET + ENTRY_BYTES + 18] = 14;
    let parsed = MeshInput::parse(&sinkable).unwrap();
    assert_eq!(parsed.registry.block_top_raw(1), Some(14));
    assert_eq!(parsed.registry.block_top_raw(0), None);
    assert_eq!(parsed.registry.block_top_raw(40000), None);
    assert_eq!(parsed.registry.block_top_raw(30000), None);

    // Mutually exclusive with `fluid_height`: id=40000 has fluid_height=9, so
    // setting a non-zero block_top_raw must fail registry validation.
    let mut conflict = valid_input();
    conflict[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 18] = 1;
    assert_eq!(
        MeshInput::parse(&conflict).unwrap_err(),
        InputError::Registry
    );

    // Control case: resetting block_top_raw to sentinel 0 restores validity.
    let mut fluid_plain = valid_input();
    fluid_plain[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 18] = 0;
    assert!(MeshInput::parse(&fluid_plain).is_ok());
}

#[test]
fn rejects_wrong_length_and_magic_as_input_errors() {
    let input = valid_input();
    assert_eq!(
        MeshInput::parse(&input[..input.len() - 1]).unwrap_err(),
        InputError::Input
    );
    let mut long = input.clone();
    long.push(0);
    assert_eq!(MeshInput::parse(&long).unwrap_err(), InputError::Input);
    let mut magic = input;
    magic[0] = b'X';
    assert_eq!(MeshInput::parse(&magic).unwrap_err(), InputError::Input);
}

#[test]
fn rejects_malformed_registry_and_overbright_emission() {
    let mut unsorted = valid_input();
    unsorted[REGISTRY_OFFSET..REGISTRY_OFFSET + 2].copy_from_slice(&1_u16.to_le_bytes());
    assert_eq!(
        MeshInput::parse(&unsorted).unwrap_err(),
        InputError::Registry
    );

    let mut duplicate = valid_input();
    duplicate[REGISTRY_OFFSET + ENTRY_BYTES..REGISTRY_OFFSET + ENTRY_BYTES + 2]
        .copy_from_slice(&0_u16.to_le_bytes());
    assert_eq!(
        MeshInput::parse(&duplicate).unwrap_err(),
        InputError::Registry
    );

    let mut bad_opaque = valid_input();
    bad_opaque[REGISTRY_OFFSET + 2] = 2;
    assert_eq!(
        MeshInput::parse(&bad_opaque).unwrap_err(),
        InputError::Registry
    );

    let mut emission = valid_input();
    emission[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 3] = 16;
    assert_eq!(
        MeshInput::parse(&emission).unwrap_err(),
        InputError::Emission
    );

    // Valid `fluid_height` domain is 0..=14; 15 is reserved for the mesher's
    // "fluid above" full-cell case and must never appear in an input entry.
    let mut fluid_height = valid_input();
    fluid_height[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 16] = 15;
    assert_eq!(
        MeshInput::parse(&fluid_height).unwrap_err(),
        InputError::Registry
    );

    // The light input supports only zero and unit dampening.
    let mut attenuation = valid_input();
    attenuation[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 17] = 2;
    assert_eq!(
        MeshInput::parse(&attenuation).unwrap_err(),
        InputError::Registry
    );
    // Value 1 remains valid (the rejection above is strictly for > 1).
    let mut attenuation_one = valid_input();
    attenuation_one[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 17] = 1;
    assert!(MeshInput::parse(&attenuation_one).is_ok());

    // Valid `block_top_raw` domain is 0..=14; 0 is the full-cube sentinel and
    // 15 is invalid so non-zero uniquely identifies short blocks.
    let mut block_top_raw = valid_input();
    block_top_raw[REGISTRY_OFFSET + ENTRY_BYTES + 18] = 15;
    assert_eq!(
        MeshInput::parse(&block_top_raw).unwrap_err(),
        InputError::Registry
    );

    let mut same_air_and_barrier = valid_input();
    same_air_and_barrier[14..16].copy_from_slice(&0_u16.to_le_bytes());
    assert_eq!(
        MeshInput::parse(&same_air_and_barrier).unwrap_err(),
        InputError::Registry
    );
}
