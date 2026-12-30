use super::validation::split_block_index;
use super::*;
use crate::StorageError;
use crate::items::{ITEM_STONE, ITEM_STONE_PICKAXE};

fn empty_slot_arrays() -> (Vec<DropSlot>, Vec<FurnaceSlot>, Vec<ChestSlot>) {
    (
        vec![DropSlot::default(); DROPS_PER_CHUNK],
        vec![FurnaceSlot::default(); FURNACES_PER_CHUNK],
        vec![ChestSlot::default(); CHESTS_PER_CHUNK],
    )
}

fn air_chunk() -> Chunk {
    let (drops, furnaces, chests) = empty_slot_arrays();
    Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: Vec::new(),
                packed: Vec::new(),
            };
            SECTIONS_PER_CHUNK
        ],
        biomes: uniform_biome_sections(0),
        drops,
        furnaces,
        chests,
    }
}

#[test]
fn envelope_layout_is_thirty_six_bytes() {
    let save = ChunkSave {
        key: ChunkKey {
            dimension: OVERWORLD,
            x: -3,
            z: 7,
        },
        revision: 19,
        chunk: air_chunk(),
    };
    let encoded = encode(&save).expect("encode air chunk");
    assert_eq!(&encoded[..4], b"CHNK");
    assert_eq!(u32::from_le_bytes(encoded[4..8].try_into().unwrap()), 0);
    assert_eq!(
        u32::from_le_bytes(encoded[8..12].try_into().unwrap()),
        (-3i32) as u32
    );
    assert_eq!(u32::from_le_bytes(encoded[12..16].try_into().unwrap()), 7);
    assert_eq!(u64::from_le_bytes(encoded[16..24].try_into().unwrap()), 19);
    assert_eq!(
        u32::from_le_bytes(encoded[24..28].try_into().unwrap()),
        COMPRESSION_ZSTD
    );
    let logical_length = 28
        + SECTIONS_PER_CHUNK * 16
        + SECTIONS_PER_CHUNK * 2
        + DROPS_PER_CHUNK * 19
        + FURNACES_PER_CHUNK * 29
        + CHESTS_PER_CHUNK * (9 + CHEST_SLOTS * 5);
    assert_eq!(
        u32::from_le_bytes(encoded[28..32].try_into().unwrap()) as usize,
        logical_length
    );
    assert_eq!(
        u32::from_le_bytes(encoded[32..36].try_into().unwrap()) as usize,
        encoded.len() - ENVELOPE_LENGTH
    );
}

#[test]
fn air_chunk_round_trips() {
    let save = ChunkSave {
        key: ChunkKey {
            dimension: DEPTHS,
            x: 12,
            z: -40,
        },
        revision: 3,
        chunk: air_chunk(),
    };
    let encoded = encode(&save).expect("encode");
    let decoded = decode(save.key, save.revision, &encoded).expect("decode");
    assert_eq!(decoded.chunk, save.chunk);
    assert_eq!(decoded.key, save.key);
    assert_eq!(decoded.revision, save.revision);
}

#[test]
fn reusable_codec_keeps_logical_scratch_allocation() {
    let save = ChunkSave {
        key: ChunkKey {
            dimension: OVERWORLD,
            x: 1,
            z: 2,
        },
        revision: 1,
        chunk: air_chunk(),
    };
    let mut codec = ChunkCodec::try_new().expect("create codec");
    let mut output = [0u8; 4096];
    codec.encode_into(&save, &mut output).expect("first encode");
    let original = codec.logical_scratch.as_ptr();
    let capacity = codec.logical_scratch.capacity();
    assert!(capacity > 0);
    codec
        .encode_into(&save, &mut output)
        .expect("second encode");
    assert_eq!(codec.logical_scratch.as_ptr(), original);
    assert_eq!(codec.logical_scratch.capacity(), capacity);
}

#[test]
fn packed_word_layout_never_crosses_a_word_boundary() {
    let mut packed = vec![0; 256];
    packed[0] = 1u64 << 60;
    packed[1] = 2;
    let section = SectionView::indexed(4, &[0, 18, 89], &packed).unwrap();
    assert_eq!(section.block_at(15), Some(18));
    assert_eq!(section.block_at(16), Some(89));
    assert_eq!(section.block_at(4096), None);
}

#[test]
fn split_block_index_covers_the_whole_chunk() {
    assert_eq!(split_block_index(0), Some((0, 0)));
    assert_eq!(split_block_index(4095), Some((0, 4095)));
    assert_eq!(split_block_index(4096), Some((1, 0)));
    assert_eq!(
        split_block_index((SECTIONS_PER_CHUNK * BLOCKS_PER_SECTION - 1) as u32),
        Some((SECTIONS_PER_CHUNK - 1, BLOCKS_PER_SECTION - 1))
    );
    assert_eq!(
        split_block_index((SECTIONS_PER_CHUNK * BLOCKS_PER_SECTION) as u32),
        None
    );
}

#[test]
fn inactive_slots_keep_only_their_generation() {
    let furnace = FurnaceSlot {
        generation: 4,
        ..FurnaceSlot::default()
    };
    assert!(furnace.is_valid());
    assert!(
        !FurnaceSlot {
            block_index: 9,
            ..furnace
        }
        .is_valid()
    );
    let chest = ChestSlot {
        generation: 4,
        ..ChestSlot::default()
    };
    assert!(chest.is_valid());
    assert!(
        !ChestSlot {
            block_index: 9,
            ..chest
        }
        .is_valid()
    );
}

#[test]
fn furnace_fuel_and_output_whitelists_are_enforced() {
    let base = FurnaceSlot {
        generation: 1,
        active: true,
        block_index: 0,
        input: ItemStack {
            item: ITEM_NONE,
            count: 0,
            durability: 0,
        },
        fuel: ItemStack {
            item: domain::items::ITEM_COAL,
            count: 1,
            durability: 0,
        },
        output: ItemStack::default(),
        progress_ticks: 0,
        burn_ticks: 0,
        burn_total: 0,
    };
    assert!(base.is_valid());
    assert!(
        !FurnaceSlot {
            fuel: ItemStack {
                item: ITEM_STONE_PICKAXE,
                count: 1,
                durability: 131,
            },
            ..base
        }
        .is_valid()
    );
    assert!(
        !FurnaceSlot {
            output: ItemStack {
                item: domain::items::ITEM_DIRT,
                count: 1,
                durability: 0,
            },
            ..base
        }
        .is_valid()
    );
    assert!(
        FurnaceSlot {
            input: ItemStack {
                item: ITEM_STONE,
                count: 1,
                durability: 0,
            },
            ..base
        }
        .is_valid()
    );
    assert!(
        FurnaceSlot {
            fuel: ItemStack {
                item: domain::items::ITEM_WOODEN_SWORD,
                count: 1,
                durability: 59,
            },
            ..base
        }
        .is_valid()
    );
}

#[test]
fn dimension_allowlist_rejects_unknown_dimensions() {
    let mut save = ChunkSave {
        key: ChunkKey {
            dimension: DEPTHS,
            x: 0,
            z: 0,
        },
        revision: 1,
        chunk: air_chunk(),
    };
    let mut encoded = encode(&save).unwrap();
    for dimension in [2, -1] {
        save.key.dimension = dimension;
        assert!(matches!(encode(&save), Err(StorageError::Corrupt(_))));
        encoded[4..8].copy_from_slice(&dimension.to_le_bytes());
        assert!(matches!(
            decode_envelope(&encoded),
            Err(StorageError::Corrupt(_))
        ));
    }
}

#[test]
fn active_container_slots_must_point_at_their_block() {
    let mut chunk = air_chunk();
    chunk.furnaces[0] = FurnaceSlot {
        generation: 2,
        active: true,
        block_index: 0,
        input: ItemStack::default(),
        fuel: ItemStack::default(),
        output: ItemStack::default(),
        progress_ticks: 0,
        burn_ticks: 0,
        burn_total: 0,
    };
    let save = ChunkSave {
        key: ChunkKey {
            dimension: OVERWORLD,
            x: 0,
            z: 0,
        },
        revision: 1,
        chunk: chunk.clone(),
    };
    assert!(matches!(encode(&save), Err(StorageError::Corrupt(_))));

    let mut chunk = air_chunk();
    chunk.chests[0] = ChestSlot {
        generation: 2,
        active: true,
        block_index: 0,
        items: [ItemStack::default(); CHEST_SLOTS],
    };
    let save = ChunkSave {
        key: ChunkKey {
            dimension: OVERWORLD,
            x: 0,
            z: 0,
        },
        revision: 1,
        chunk,
    };
    assert!(matches!(encode(&save), Err(StorageError::Corrupt(_))));
}

#[test]
fn active_chest_slot_pointing_at_barrel_round_trips() {
    let mut chunk = air_chunk();
    chunk.sections[0] = ContainerSnapshot {
        kind: StorageKind::Single,
        bits: 0,
        single: domain::blocks::BARREL,
        palette: Vec::new(),
        packed: Vec::new(),
    };
    let mut items = [ItemStack::default(); CHEST_SLOTS];
    items[0] = ItemStack {
        item: domain::items::ITEM_SANDSTONE,
        count: 16,
        durability: 0,
    };
    chunk.chests[0] = ChestSlot {
        generation: 1,
        active: true,
        block_index: 0,
        items,
    };
    let save = ChunkSave {
        key: ChunkKey {
            dimension: OVERWORLD,
            x: 0,
            z: 0,
        },
        revision: 1,
        chunk,
    };
    let encoded = encode(&save).expect("encode barrel container chunk");
    let decoded = decode(save.key, save.revision, &encoded).expect("decode barrel container chunk");
    assert_eq!(decoded.chunk, save.chunk);
}
