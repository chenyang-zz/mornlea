use storage::{
    ContainerSnapshot, ItemStack, PlayerId, PlayerSave, StorageError, StorageKind, checked_section,
    decode_player, encode_player,
};

fn bytes(version: u8, variant: u8, last: u8) -> [u8; 16] {
    let mut raw = [0u8; 16];
    raw[6] = version << 4;
    raw[8] = variant;
    raw[15] = last;
    raw
}

fn canonical() -> PlayerId {
    PlayerId::from_bytes([
        0x6f, 0xce, 0x82, 0x77, 0xa9, 0x33, 0x46, 0xcb, 0x9a, 0x1f, 0xda, 0x13, 0xb7, 0xee, 0x56,
        0x44,
    ])
}

#[test]
fn identity_checked_conversions_match_domain_uuid_v4() {
    let raw = canonical();
    let player = storage::checked_player_id(raw).expect("player id");
    let companion = storage::checked_companion_id(raw).expect("companion id");
    assert_eq!(player.bytes(), raw.to_bytes());
    assert_eq!(companion.bytes(), raw.to_bytes());

    for raw in [
        PlayerId::from_bytes([0u8; 16]),
        PlayerId::from_bytes(bytes(5, 0x80, 1)),
        PlayerId::from_bytes(bytes(4, 0x00, 1)),
    ] {
        assert!(matches!(
            storage::checked_player_id(raw),
            Err(StorageError::Corrupt(_))
        ));
        assert!(matches!(
            storage::checked_companion_id(raw),
            Err(StorageError::Corrupt(_))
        ));
        assert_eq!(
            raw.is_valid(),
            domain::PlayerId::try_from_bytes(raw.to_bytes()).is_ok()
        );
    }
    assert!(raw_table_agrees());
}

#[test]
fn stack_ordinary_rules_and_armor_follow_domain() {
    let empty = ItemStack::default();
    let checked = storage::checked_item_stack(empty).expect("empty stack");
    assert_eq!(checked.item(), 0);
    assert_eq!(checked.count(), 0);
    assert_eq!(checked.durability(), 0);

    assert!(
        storage::checked_item_stack(ItemStack {
            item: 1,
            count: 64,
            durability: 0,
            components: None,
        })
        .is_ok()
    );
    assert!(matches!(
        storage::checked_item_stack(ItemStack {
            item: 1,
            count: 65,
            durability: 0,
            components: None,
        }),
        Err(StorageError::Corrupt(_))
    ));
    assert!(matches!(
        storage::checked_item_stack(ItemStack {
            item: storage::ITEM_ID_MAX,
            count: 1,
            durability: 0,
            components: None,
        }),
        Err(StorageError::Corrupt(_))
    ));
    for durability in [0u16, 132] {
        assert!(matches!(
            storage::checked_item_stack(ItemStack {
                item: 10,
                count: 1,
                durability,
                components: None,
            }),
            Err(StorageError::Corrupt(_))
        ));
    }
    for durability in [1u16, 131] {
        assert!(
            storage::checked_item_stack(ItemStack {
                item: 10,
                count: 1,
                durability,
                components: None,
            })
            .is_ok()
        );
    }
    assert!(matches!(
        storage::checked_item_stack(ItemStack {
            item: 1,
            count: 1,
            durability: 1,
            components: None,
        }),
        Err(StorageError::Corrupt(_))
    ));

    for item in 0..=storage::ITEM_ID_MAX {
        for count in [0u8, 1, 64, 65] {
            for durability in [0u16, 1, 131, 132] {
                let raw = ItemStack {
                    item,
                    count,
                    durability,
                    components: None,
                };
                assert_eq!(
                    raw.is_valid(),
                    domain::ItemStack::try_new(item, count, durability).is_ok(),
                    "item {item} count {count} durability {durability}"
                );
            }
        }
    }

    let unregistered = ItemStack {
        item: 4242,
        count: 65,
        durability: 999,
        components: None,
    };
    assert!(matches!(
        storage::checked_item_stack(unregistered.clone()),
        Err(StorageError::Corrupt(_))
    ));
    let player = canonical();
    let valid_armor = [
        ItemStack {
            item: domain::items::ITEM_IRON_HELMET,
            count: 1,
            durability: 165,
            components: None,
        },
        ItemStack {
            item: domain::items::ITEM_IRON_CHESTPLATE,
            count: 1,
            durability: 240,
            components: None,
        },
        ItemStack {
            item: domain::items::ITEM_IRON_LEGGINGS,
            count: 1,
            durability: 225,
            components: None,
        },
        ItemStack {
            item: domain::items::ITEM_IRON_BOOTS,
            count: 1,
            durability: 195,
            components: None,
        },
    ];
    let save = PlayerSave {
        player_id: player,
        revision: 1,
        display_name: "Player".to_owned(),
        current: storage::PlayerLocation {
            dimension: 0,
            position: [0.0, 64.0, 0.0],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: Default::default(),
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: valid_armor.clone(),
    };
    let encoded = encode_player(&save).expect("valid armor encodes");
    let round = decode_player(player, &encoded).expect("valid armor decodes");
    assert_eq!(round.armor, valid_armor);

    let invalid_armor_cases = [
        ("unregistered item", 0, unregistered),
        (
            "wrong slot",
            0,
            ItemStack {
                item: domain::items::ITEM_IRON_CHESTPLATE,
                count: 1,
                durability: 100,
                components: None,
            },
        ),
        (
            "non-armor item",
            0,
            ItemStack {
                item: domain::items::ITEM_STONE,
                count: 1,
                durability: 0,
                components: None,
            },
        ),
        (
            "count above single-stack limit",
            0,
            ItemStack {
                item: domain::items::ITEM_IRON_HELMET,
                count: 2,
                durability: 100,
                components: None,
            },
        ),
        (
            "zero durability",
            1,
            ItemStack {
                item: domain::items::ITEM_IRON_CHESTPLATE,
                count: 1,
                durability: 0,
                components: None,
            },
        ),
        (
            "durability above maximum",
            0,
            ItemStack {
                item: domain::items::ITEM_IRON_HELMET,
                count: 1,
                durability: 166,
                components: None,
            },
        ),
    ];
    for (case, slot, bad_stack) in invalid_armor_cases {
        let mut invalid = save.clone();
        invalid.armor[slot] = bad_stack;
        assert!(
            matches!(encode_player(&invalid), Err(StorageError::Corrupt(_))),
            "{case}"
        );
    }
}

const SECTION_CELLS: usize = 4096;

fn packed_words(bits: u8, slots: &[(usize, u64)]) -> Vec<u64> {
    let per_word = 64 / bits as usize;
    let mut words = vec![0u64; SECTION_CELLS.div_ceil(per_word)];
    for &(index, slot) in slots {
        words[index / per_word] |= slot << ((index % per_word) * bits as usize);
    }
    words
}

fn single_section(block: u16) -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Single,
        bits: 0,
        single: block,
        palette: Vec::new(),
        packed: Vec::new(),
    }
}

fn indexed_section(bits: u8, palette: Vec<u16>, packed: Vec<u64>) -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Indexed,
        bits,
        single: 0,
        palette,
        packed,
    }
}

fn direct_section(packed: Vec<u64>) -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Direct,
        bits: 15,
        single: 0,
        palette: Vec::new(),
        packed,
    }
}

fn assert_section_corrupt(raw: &ContainerSnapshot) {
    assert!(matches!(
        checked_section(raw),
        Err(StorageError::Corrupt(_))
    ));
}

#[test]
fn section_checked_conversions_preserve_compact_views_and_reject_residue() {
    use domain::blocks::BLOCK_ID_MAX;
    let last_block = BLOCK_ID_MAX - 1;

    for block in [0u16, 103, 104, last_block] {
        let raw = single_section(block);
        let section = checked_section(&raw).expect("registered single section");
        assert_eq!(section.as_single(), Some(block));
        assert_eq!(section.as_indexed(), None);
        assert_eq!(section.as_direct(), None);
        assert_eq!(section.block_at(0), Some(block));
        assert_eq!(section.block_at(100), Some(block));
        assert_eq!(section.block_at(SECTION_CELLS - 1), Some(block));
    }
    assert_section_corrupt(&single_section(BLOCK_ID_MAX));

    let mut nonzero_bits = single_section(0);
    nonzero_bits.bits = 4;
    assert_section_corrupt(&nonzero_bits);
    let mut leftover_palette = single_section(0);
    leftover_palette.palette = vec![0];
    assert_section_corrupt(&leftover_palette);
    let mut leftover_packed = single_section(0);
    leftover_packed.packed = vec![0];
    assert_section_corrupt(&leftover_packed);

    let palette4 = vec![18u16, 0];
    let packed4 = packed_words(4, &[(0, 0), (1, 1), (SECTION_CELLS - 1, 0)]);
    let raw4 = indexed_section(4, palette4.clone(), packed4.clone());
    let section4 = checked_section(&raw4).expect("4-bit section");
    let (bits, palette, words) = section4.as_indexed().expect("indexed view");
    assert_eq!(bits, 4);
    assert!(std::ptr::eq(palette, raw4.palette.as_slice()));
    assert!(std::ptr::eq(words, raw4.packed.as_slice()));
    assert_eq!(palette, palette4.as_slice());
    assert_eq!(words, packed4.as_slice());
    assert_eq!(section4.as_single(), None);
    assert_eq!(section4.block_at(0), Some(18));
    assert_eq!(section4.block_at(1), Some(0));
    assert_eq!(section4.block_at(SECTION_CELLS - 1), Some(18));

    let palette8_len = usize::from(BLOCK_ID_MAX).min(256);
    let palette8_last = (palette8_len - 1) as u16;
    let palette8: Vec<u16> = (0..palette8_len as u16).collect();
    let packed8 = packed_words(
        8,
        &[
            (0, u64::from(palette8_last)),
            (100, 18),
            (SECTION_CELLS - 1, 0),
        ],
    );
    let raw8 = indexed_section(8, palette8.clone(), packed8.clone());
    let section8 = checked_section(&raw8).expect("8-bit section");
    let (bits, palette, words) = section8.as_indexed().expect("indexed view");
    assert_eq!(bits, 8);
    assert_eq!(palette, palette8.as_slice());
    assert_eq!(words, packed8.as_slice());
    assert_eq!(words.len(), 512);
    assert_eq!(section8.block_at(0), Some(palette8_last));
    assert_eq!(section8.block_at(100), Some(18));
    assert_eq!(section8.block_at(SECTION_CELLS - 1), Some(0));

    let packed_direct = packed_words(
        15,
        &[(0, 0), (100, 9), (SECTION_CELLS - 1, u64::from(last_block))],
    );
    let raw_direct = direct_section(packed_direct.clone());
    let section_direct = checked_section(&raw_direct).expect("direct section");
    assert_eq!(section_direct.as_direct(), Some(packed_direct.as_slice()));
    assert_eq!(section_direct.as_single(), None);
    assert_eq!(section_direct.as_indexed(), None);
    assert_eq!(section_direct.block_at(0), Some(0));
    assert_eq!(section_direct.block_at(100), Some(9));
    assert_eq!(section_direct.block_at(SECTION_CELLS - 1), Some(last_block));

    assert_section_corrupt(&indexed_section(4, Vec::new(), packed_words(4, &[])));
    assert_section_corrupt(&indexed_section(4, vec![0, 0], packed_words(4, &[])));
    assert_section_corrupt(&indexed_section(4, (0..17).collect(), packed_words(4, &[])));
    assert_section_corrupt(&indexed_section(4, vec![0, 1], vec![0u64; 255]));
    assert_section_corrupt(&indexed_section(4, vec![0, 1], vec![0u64; 257]));
    assert_section_corrupt(&indexed_section(4, vec![0, 1], packed_words(4, &[(5, 2)])));
    assert_section_corrupt(&indexed_section(
        4,
        vec![0, BLOCK_ID_MAX],
        packed_words(4, &[]),
    ));
    let mut nonzero_single = indexed_section(4, vec![0], packed_words(4, &[]));
    nonzero_single.single = 1;
    assert_section_corrupt(&nonzero_single);

    let mut high_bits = packed_words(15, &[(0, u64::from(last_block))]);
    high_bits[7] |= 1 << 60;
    assert_section_corrupt(&direct_section(high_bits));
    assert_section_corrupt(&direct_section(packed_words(
        15,
        &[(0, u64::from(BLOCK_ID_MAX))],
    )));
    assert_section_corrupt(&direct_section(vec![0u64; 1023]));
    let mut direct_single = direct_section(packed_words(15, &[]));
    direct_single.single = 1;
    assert_section_corrupt(&direct_single);
    let mut direct_palette = direct_section(packed_words(15, &[]));
    direct_palette.palette = vec![0];
    assert_section_corrupt(&direct_palette);
}

fn raw_table_agrees() -> bool {
    let samples = [
        canonical().to_bytes(),
        [0u8; 16],
        bytes(5, 0x80, 1),
        bytes(4, 0x00, 1),
        bytes(4, 0x80, 0),
        bytes(4, 0xc0, 9),
    ];
    samples.into_iter().all(|raw| {
        let storage = PlayerId::from_bytes(raw);
        storage.is_valid() == domain::PlayerId::try_from_bytes(raw).is_ok()
    })
}
