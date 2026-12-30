use std::sync::Arc;

use domain::items::{ITEM_APPLE, ITEM_COAL, ITEM_IRON_HELMET, ITEM_IRON_SWORD, ITEM_STONE};
use domain::{
    ArmorTrim, ComponentValue, ItemComponents, ItemCustomName, PotionContents, ResourceId,
    RgbColor, StatusEffectInstance, UseCooldown,
};
use storage::{
    BiomeSnapshot, ChestSlot, Chunk, ChunkKey, ChunkSave, CompanionBody, CompanionSave,
    ContainerSnapshot, DropSlot, FurnaceSlot, Inventory, ItemStack, PlayerId, PlayerLocation,
    PlayerSave, StorageKind, StoredCompanionLifecycle, decode_chunk, decode_companions,
    decode_player, encode_chunk, encode_companions, encode_player,
};

fn rid(raw: &str) -> ResourceId {
    ResourceId::try_new(raw).expect("valid resource id")
}

fn uuid(tag: u8) -> PlayerId {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    PlayerId::from_bytes(bytes)
}

fn rich_components() -> Arc<ItemComponents> {
    let nested = domain::ItemStack::try_new(ITEM_APPLE, 3, 0)
        .unwrap()
        .with_components(
            ItemComponents::default().with_custom_name(ItemCustomName::try_new("Snack").unwrap()),
        )
        .unwrap();
    Arc::new(
        ItemComponents::default()
            .with_enchantment(rid("mornlea:sharpness"), 5)
            .with_stored_enchantment(rid("mornlea:unbreaking"), 3)
            .with_custom_name(ItemCustomName::try_new("Sunblade").unwrap())
            .with_repair_cost(11)
            .with_potion_contents(PotionContents {
                potion: Some(rid("mornlea:swiftness")),
                custom_color: Some(RgbColor::from_rgb(0x11, 0x22, 0x33)),
                custom_effects: vec![
                    StatusEffectInstance::try_new(rid("mornlea:speed"), 1, 200, false, true, true)
                        .unwrap(),
                ],
                custom_name: Some(ItemCustomName::try_new("Dash").unwrap()),
            })
            .with_container_slot(4, nested)
            .with_trim(ArmorTrim::new(rid("mornlea:gold"), rid("mornlea:coast")))
            .with_dyed_color(RgbColor::from_rgb(0xAA, 0x55, 0x00))
            .with_use_cooldown(UseCooldown::try_new(40, Some(rid("mornlea:dash"))).unwrap())
            .with_custom(rid("mornlea:note"), ComponentValue::Text("ok".into())),
    )
}

#[test]
fn player_save_round_trips_rich_item_components_and_rejects_corruption() {
    let components = rich_components();
    let mut inventory = Inventory::default();
    inventory.hotbar.slots[0] =
        ItemStack::with_components(ITEM_IRON_SWORD, 1, 250, Some(Arc::clone(&components)));
    let mut armor = [ItemStack::EMPTY; 4];
    armor[0] = ItemStack::with_components(ITEM_IRON_HELMET, 1, 165, Some(components));
    let id = uuid(7);
    let save = PlayerSave {
        player_id: id,
        revision: 3,
        display_name: "Ada".into(),
        current: PlayerLocation {
            dimension: 0,
            position: [1.5, 64.0, -2.5],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory,
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor,
    };

    let bytes = encode_player(&save).expect("encode player with components");
    let decoded = decode_player(id, &bytes).expect("decode player with components");
    assert_eq!(decoded, save);

    let truncated = &bytes[..bytes.len() - 1];
    assert!(decode_player(id, truncated).is_err());

    let mut plain_save = save;
    plain_save.inventory.hotbar.slots[0] = ItemStack::plain(ITEM_IRON_SWORD, 1, 250);
    plain_save.armor = [ItemStack::EMPTY; 4];
    let plain_bytes = encode_player(&plain_save).expect("encode plain player");
    assert!(plain_bytes.len() < bytes.len());
}

#[test]
fn companion_save_round_trips_item_components() {
    let ns = uuid(1);
    let cid = uuid(2);
    let mut inventory = Inventory::default();
    inventory.hotbar.slots[2] =
        ItemStack::with_components(ITEM_STONE, 5, 0, Some(rich_components()));
    let save = CompanionSave {
        revision: 2,
        agent_namespace_id: ns,
        records: vec![CompanionBody {
            id: cid,
            dimension: 0,
            position: [0.0, 64.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            inventory,
        }],
        lifecycles: vec![StoredCompanionLifecycle {
            id: cid,
            active: true,
            memory_epoch: 1,
            memory_revision: 0,
            memory_operation_id: PlayerId::default(),
            summary: String::new(),
            tombstone_operation_id: PlayerId::default(),
        }],
        queues: Vec::new(),
    };
    let expected_len = storage::companions_encoded_len(&save).expect("measure companion");
    let bytes = encode_companions(&save).expect("encode companion");
    assert_eq!(bytes.len(), expected_len);
    let decoded = decode_companions(&bytes).expect("decode companion");
    assert_eq!(decoded, save);
}

#[test]
fn chunk_drops_furnaces_and_chests_round_trip_item_components() {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: Vec::new(),
            packed: Vec::new(),
        };
        domain::SECTIONS_PER_CHUNK
    ];
    sections[0] = ContainerSnapshot {
        kind: StorageKind::Indexed,
        bits: 4,
        single: 0,
        palette: vec![0, domain::blocks::FURNACE, domain::blocks::CHEST],
        packed: {
            let mut words = vec![0u64; 256];
            words[0] = 1 | (2 << 4);
            words
        },
    };
    let mut drops = vec![DropSlot::default(); 32];
    drops[0] = DropSlot {
        generation: 1,
        active: true,
        stack: ItemStack::with_components(ITEM_IRON_SWORD, 1, 200, Some(rich_components())),
        block_index: 5,
        age_ticks: 10,
        pickup_delay_ticks: 0,
    };
    let mut furnaces = vec![FurnaceSlot::default(); 32];
    furnaces[0] = FurnaceSlot {
        generation: 1,
        active: true,
        block_index: 0,
        input: ItemStack::with_components(ITEM_STONE, 2, 0, Some(rich_components())),
        fuel: ItemStack::plain(ITEM_COAL, 1, 0),
        output: ItemStack::EMPTY,
        progress_ticks: 10,
        burn_ticks: 100,
        burn_total: 1600,
    };
    let mut chests = vec![ChestSlot::default(); 16];
    let mut items = [ItemStack::EMPTY; 27];
    items[3] = ItemStack::with_components(ITEM_IRON_HELMET, 1, 165, Some(rich_components()));
    chests[0] = ChestSlot {
        generation: 1,
        active: true,
        block_index: 1,
        items,
    };
    let save = ChunkSave {
        key: ChunkKey {
            dimension: 0,
            x: 0,
            z: 0,
        },
        revision: 1,
        chunk: Chunk {
            sections,
            biomes: vec![BiomeSnapshot::Single(0); domain::SECTIONS_PER_CHUNK],
            drops,
            furnaces,
            chests,
        },
    };
    let bytes = encode_chunk(&save).expect("encode chunk");
    let decoded = decode_chunk(save.key, save.revision, &bytes).expect("decode chunk");
    assert_eq!(decoded, save);
}

#[test]
fn player_save_rejects_malformed_component_tags_and_ordering() {
    let id = uuid(9);
    let base_save = |slot: ItemStack| {
        let mut inventory = Inventory::default();
        inventory.hotbar.slots[0] = slot;
        PlayerSave {
            player_id: id,
            revision: 1,
            display_name: "Ada".into(),
            current: PlayerLocation {
                dimension: 0,
                position: [0.0, 64.0, 0.0],
            },
            yaw: 0.0,
            pitch: 0.0,
            safe: None,
            inventory,
            health: 20.0,
            hunger: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            respawn_present: false,
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: [ItemStack::EMPTY; 4],
        }
    };
    let slot = ItemStack::with_components(
        ITEM_STONE,
        1,
        0,
        Some(Arc::new(
            ItemComponents::default()
                .with_repair_cost(3)
                .with_dyed_color(RgbColor::from_rgb(10, 20, 30)),
        )),
    );
    let mut encoded = encode_player(&base_save(slot)).expect("encode");
    let marker = (ITEM_STONE | domain::ITEM_HAS_COMPONENTS_BIT).to_le_bytes();
    let start = encoded
        .windows(5)
        .position(|w| w == [marker[0], marker[1], 1, 0, 0])
        .expect("hotbar stack marker");
    let comp_offset = start + 5;
    assert_eq!(encoded[comp_offset], 2);
    assert_eq!(encoded[comp_offset + 1], domain::COMPONENT_TAG_REPAIR_COST);

    let recompute_crc = |buf: &mut [u8]| {
        let crc = storage::crc32c_join(&[&buf[4..32], &buf[36..]]);
        buf[32..36].copy_from_slice(&crc.to_le_bytes());
    };

    let mut unsorted = encoded.clone();
    unsorted[comp_offset + 1] = domain::COMPONENT_TAG_DYED_COLOR;
    recompute_crc(&mut unsorted);
    assert!(decode_player(id, &unsorted).is_err());

    let mut unknown = encoded.clone();
    unknown[comp_offset + 1] = 250;
    recompute_crc(&mut unknown);
    assert!(decode_player(id, &unknown).is_err());

    encoded[comp_offset + 4..comp_offset + 8].copy_from_slice(&0u32.to_le_bytes());
    recompute_crc(&mut encoded);
    assert!(decode_player(id, &encoded).is_err());
}

#[test]
fn oversized_container_components_return_error_without_panicking() {
    let big_bytes = vec![0x5au8; domain::items::MAX_CUSTOM_VALUE_BYTES].into_boxed_slice();
    let mut child_components = ItemComponents::default();
    for idx in 0..domain::items::MAX_CUSTOM_COMPONENTS {
        child_components = child_components.with_custom(
            rid(&format!("mornlea:k{idx:02}")),
            ComponentValue::Bytes(big_bytes.clone()),
        );
    }
    let child_stack = domain::ItemStack::try_new(ITEM_STONE, 1, 0)
        .unwrap()
        .with_components(child_components)
        .unwrap();
    let mut outer = ItemComponents::default();
    for slot in 0..16u8 {
        outer = outer.with_container_slot(slot, child_stack.clone());
    }
    let stack = ItemStack::with_components(ITEM_STONE, 1, 0, Some(Arc::new(outer)));
    assert!(stack.is_valid());

    let mut inventory = Inventory::default();
    inventory.hotbar.slots[0] = stack.clone();
    let id = uuid(12);
    let player_save = PlayerSave {
        player_id: id,
        revision: 1,
        display_name: "Ada".into(),
        current: PlayerLocation {
            dimension: 0,
            position: [0.0, 64.0, 0.0],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: inventory.clone(),
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: [ItemStack::EMPTY; 4],
    };
    assert!(encode_player(&player_save).is_err());

    let cid = uuid(13);
    let companion_save = CompanionSave {
        revision: 1,
        agent_namespace_id: uuid(14),
        records: vec![CompanionBody {
            id: cid,
            dimension: 0,
            position: [0.0, 64.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            inventory,
        }],
        lifecycles: vec![StoredCompanionLifecycle {
            id: cid,
            active: true,
            memory_epoch: 1,
            memory_revision: 0,
            memory_operation_id: PlayerId::default(),
            summary: String::new(),
            tombstone_operation_id: PlayerId::default(),
        }],
        queues: Vec::new(),
    };
    assert!(encode_companions(&companion_save).is_err());

    let mut drops = vec![DropSlot::default(); 32];
    drops[0] = DropSlot {
        generation: 1,
        active: true,
        stack,
        block_index: 5,
        age_ticks: 10,
        pickup_delay_ticks: 0,
    };
    let chunk_save = ChunkSave {
        key: ChunkKey {
            dimension: 0,
            x: 0,
            z: 0,
        },
        revision: 1,
        chunk: Chunk {
            sections: vec![
                ContainerSnapshot {
                    kind: StorageKind::Single,
                    bits: 0,
                    single: 0,
                    palette: Vec::new(),
                    packed: Vec::new(),
                };
                domain::SECTIONS_PER_CHUNK
            ],
            biomes: vec![BiomeSnapshot::Single(0); domain::SECTIONS_PER_CHUNK],
            drops,
            furnaces: vec![FurnaceSlot::default(); 32],
            chests: vec![ChestSlot::default(); 16],
        },
    };
    assert!(encode_chunk(&chunk_save).is_err());
}
