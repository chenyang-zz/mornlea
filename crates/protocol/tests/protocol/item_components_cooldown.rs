use std::sync::Arc;

use domain::items::{
    ArmorTrim, COMPONENT_TAG_CUSTOM_NAME, COMPONENT_TAG_REPAIR_COST, ComponentValue,
    ITEM_IRON_INGOT, ITEM_IRON_SWORD, ItemComponents, ItemCustomName, MAX_CUSTOM_COMPONENTS,
    MAX_CUSTOM_VALUE_BYTES, PotionContents, ResourceId, RgbColor, StatusEffectInstance,
    UseCooldown, durability_max,
};
use domain::{
    ChunkPos, CooldownGroup, Event, ItemCooldown as DomainItemCooldown, MAX_COOLDOWN_TICKS,
};
use protocol::{
    ARMOR_SLOTS, BACKPACK_SLOTS, CHEST_SLOTS, CONTAINER_KIND_CHEST, CONTAINER_KIND_FURNACE,
    COOLDOWN_GROUP_ITEM, COOLDOWN_GROUP_NAMED, CRAFTING_GRID_SIZE_WORKBENCH, ChestState,
    ContainerRef, CraftingState, DropId, FurnaceState, HOTBAR_SLOTS, INVENTORY_STATE_WIRE_BYTES,
    ITEM_COAL, ITEM_HAS_COMPONENTS_BIT, ITEM_NONE, ITEM_STONE, InventoryState, ItemCooldown,
    ItemDrop, ItemDropUpserts, ItemStack, MAX_ITEM_COMPONENTS_WIRE_BYTES, MAX_SMALL_PAYLOAD_BYTES,
    ProtocolError, STACK_FIXED_WIRE_BYTES, ServerPacket,
};

fn rid(raw: &str) -> ResourceId {
    ResourceId::try_new(raw).expect("resource id")
}

fn full_components() -> Arc<ItemComponents> {
    let nested_name = ItemCustomName::try_new("Pebble").expect("nested name");
    let nested_stack = ItemStack::try_new_with_components(
        ITEM_STONE,
        3,
        0,
        Some(Arc::new(
            ItemComponents::default().with_custom_name(nested_name),
        )),
    )
    .expect("nested stack");
    let potion = PotionContents {
        potion: Some(rid("mornlea:swiftness")),
        custom_color: Some(RgbColor::try_new(0x112233).expect("color")),
        custom_effects: vec![
            StatusEffectInstance::try_new(rid("mornlea:speed"), 1, 200, false, true, true)
                .expect("effect"),
        ],
        custom_name: Some(ItemCustomName::try_new("Quick Brew").expect("potion name")),
    };
    let components = ItemComponents::default()
        .with_enchantment(rid("mornlea:sharpness"), 5)
        .with_stored_enchantment(rid("mornlea:unbreaking"), 3)
        .with_custom_name(ItemCustomName::try_new("Dawnblade").expect("name"))
        .with_repair_cost(7)
        .with_potion_contents(potion)
        .with_container_slot(0, nested_stack)
        .with_trim(ArmorTrim::new(rid("mornlea:gold"), rid("mornlea:coast")))
        .with_dyed_color(RgbColor::try_new(0x445566).expect("dyed"))
        .with_use_cooldown(UseCooldown::try_new(40, Some(rid("mornlea:blades"))).expect("cd"))
        .with_custom(rid("mornlea:flag"), ComponentValue::Bool(true))
        .with_custom(rid("mornlea:score"), ComponentValue::Int(-42))
        .with_custom(
            rid("mornlea:note"),
            ComponentValue::Text("hello".to_owned()),
        )
        .with_custom(
            rid("mornlea:blob"),
            ComponentValue::Bytes(vec![1, 2, 3, 4].into_boxed_slice()),
        );
    Arc::new(components)
}

fn chest_ref() -> ContainerRef {
    ContainerRef {
        dimension: 0,
        chunk_x: 0,
        chunk_z: 0,
        kind: CONTAINER_KIND_CHEST,
        slot: 0,
        generation: 1,
    }
}

fn furnace_ref() -> ContainerRef {
    ContainerRef {
        dimension: 0,
        chunk_x: 0,
        chunk_z: 0,
        kind: CONTAINER_KIND_FURNACE,
        slot: 0,
        generation: 1,
    }
}

fn stack_with(item: u16, count: u8, components: Arc<ItemComponents>) -> ItemStack {
    ItemStack::try_new_with_components(
        item,
        count,
        durability_max(item).unwrap_or(0),
        Some(components),
    )
    .expect("component stack")
}

#[test]
fn plain_inventory_keeps_fixed_five_byte_slot_layout() {
    let state = InventoryState::new(
        0,
        [ItemStack::EMPTY; HOTBAR_SLOTS],
        [ItemStack::EMPTY; BACKPACK_SLOTS],
        [ItemStack::EMPTY; ARMOR_SLOTS],
        ItemStack::EMPTY,
    )
    .expect("plain inventory");
    assert_eq!(STACK_FIXED_WIRE_BYTES, 5);
    assert_eq!(
        state.encoded_len().expect("len"),
        INVENTORY_STATE_WIRE_BYTES
    );
    let wire = state.encode().expect("encode");
    assert_eq!(wire.len(), INVENTORY_STATE_WIRE_BYTES);
    assert_eq!(InventoryState::decode(&wire).expect("decode"), state);
}

#[test]
fn components_round_trip_through_all_stack_bearing_packets() {
    let rich = full_components();
    let rich_sword = stack_with(ITEM_IRON_SWORD, 1, rich.clone());

    let mut hotbar = [ItemStack::EMPTY; HOTBAR_SLOTS];
    hotbar[0] = rich_sword.clone();
    let inventory = InventoryState::new(
        0,
        hotbar,
        [ItemStack::EMPTY; BACKPACK_SLOTS],
        [ItemStack::EMPTY; ARMOR_SLOTS],
        ItemStack::EMPTY,
    )
    .expect("inventory");
    let inv_wire = inventory.encode().expect("encode inventory");
    assert!(inv_wire.len() > INVENTORY_STATE_WIRE_BYTES);
    assert_eq!(
        InventoryState::decode(&inv_wire).expect("decode inventory"),
        inventory
    );

    let mut chest_items = [ItemStack::EMPTY; CHEST_SLOTS];
    chest_items[2] = rich_sword.clone();
    let chest = ChestState::new(chest_ref(), chest_items).expect("chest");
    let chest_wire = chest.encode().expect("encode chest");
    assert_eq!(
        ChestState::decode(&chest_wire).expect("decode chest"),
        chest
    );

    let furnace_output = stack_with(ITEM_IRON_INGOT, 1, rich.clone());
    let furnace = FurnaceState::new(
        furnace_ref(),
        rich_sword.clone(),
        stack_with(ITEM_COAL, 2, rich.clone()),
        furnace_output,
        10,
        50,
        100,
    )
    .expect("furnace");
    let furnace_wire = furnace.encode().expect("encode furnace");
    assert_eq!(
        FurnaceState::decode(&furnace_wire).expect("decode furnace"),
        furnace
    );

    let mut grid = [ItemStack::EMPTY; 9];
    grid[0] = rich_sword.clone();
    let crafting = CraftingState::new(CRAFTING_GRID_SIZE_WORKBENCH, grid, rich_sword.clone())
        .expect("crafting");
    let crafting_wire = crafting.encode().expect("encode crafting");
    assert_eq!(
        CraftingState::decode(&crafting_wire).expect("decode crafting"),
        crafting
    );

    let drop = ItemDrop {
        id: DropId::try_new(0, ChunkPos::new(0, 0), 1, 1).expect("drop id"),
        block_index: 10,
        item: ITEM_IRON_SWORD,
        count: 1,
        durability: durability_max(ITEM_IRON_SWORD).unwrap_or(0),
        components: Some(rich),
    };
    let upserts = ItemDropUpserts::new(7, vec![drop]).expect("upserts");
    let upserts_wire = upserts.encode().expect("encode upserts");
    assert_eq!(
        ItemDropUpserts::decode(&upserts_wire).expect("decode upserts"),
        upserts
    );

    let event = Event::try_from(ServerPacket::ItemDropUpserts(upserts.clone())).expect("event");
    let back = ServerPacket::try_from(event).expect("packet");
    assert_eq!(back, ServerPacket::ItemDropUpserts(upserts));
}

#[test]
fn decoder_rejects_malformed_component_envelopes_and_oversized_payloads() {
    let base_inv = InventoryState::new(
        0,
        [ItemStack::EMPTY; HOTBAR_SLOTS],
        [ItemStack::EMPTY; BACKPACK_SLOTS],
        [ItemStack::EMPTY; ARMOR_SLOTS],
        ItemStack::EMPTY,
    )
    .expect("empty inv");
    let plain_tail = &base_inv.encode().expect("plain")[6..];

    let wrap = |slot_bytes: &[u8]| {
        let mut wire = Vec::with_capacity(1 + slot_bytes.len() + plain_tail.len());
        wire.push(0u8);
        wire.extend_from_slice(slot_bytes);
        wire.extend_from_slice(plain_tail);
        wire
    };

    let item_flag = (ITEM_STONE | ITEM_HAS_COMPONENTS_BIT).to_le_bytes();
    let none_flag = (ITEM_NONE | ITEM_HAS_COMPONENTS_BIT).to_le_bytes();

    let wire_none = wrap(&[
        none_flag[0],
        none_flag[1],
        0,
        0,
        0,
        1,
        COMPONENT_TAG_REPAIR_COST,
        4,
        0,
        1,
        0,
        0,
        0,
    ]);
    assert!(InventoryState::decode(&wire_none).is_err());

    let wire_unknown_tag = wrap(&[item_flag[0], item_flag[1], 1, 0, 0, 1, 99, 0, 0]);
    assert_eq!(
        InventoryState::decode(&wire_unknown_tag),
        Err(ProtocolError::InvalidEnum)
    );

    let wire_order = wrap(&[
        item_flag[0],
        item_flag[1],
        1,
        0,
        0,
        2,
        COMPONENT_TAG_REPAIR_COST,
        4,
        0,
        1,
        0,
        0,
        0,
        COMPONENT_TAG_CUSTOM_NAME,
        2,
        0,
        1,
        b'a',
    ]);
    assert_eq!(
        InventoryState::decode(&wire_order),
        Err(ProtocolError::InvalidRange)
    );

    let too_big = (MAX_ITEM_COMPONENTS_WIRE_BYTES as u16) + 1;
    let wire_oversized = wrap(&[
        item_flag[0],
        item_flag[1],
        1,
        0,
        0,
        1,
        COMPONENT_TAG_REPAIR_COST,
        too_big.to_le_bytes()[0],
        too_big.to_le_bytes()[1],
    ]);
    assert_eq!(
        InventoryState::decode(&wire_oversized),
        Err(ProtocolError::Allocation)
    );

    let mut named_hotbar = [ItemStack::EMPTY; HOTBAR_SLOTS];
    named_hotbar[0] = stack_with(
        ITEM_STONE,
        1,
        Arc::new(
            ItemComponents::default()
                .with_custom_name(ItemCustomName::try_new("Marker").expect("name")),
        ),
    );
    let named = InventoryState::new(
        0,
        named_hotbar,
        [ItemStack::EMPTY; BACKPACK_SLOTS],
        [ItemStack::EMPTY; ARMOR_SLOTS],
        ItemStack::EMPTY,
    )
    .expect("named");
    let valid_wire = named.encode().expect("encode");
    assert!(InventoryState::decode(&valid_wire[..valid_wire.len() - 1]).is_err());
    let mut trailing = valid_wire;
    trailing.push(0);
    assert!(InventoryState::decode(&trailing).is_err());

    let mut nested_bytes = vec![
        item_flag[0],
        item_flag[1],
        1,
        0,
        0,
        1,
        COMPONENT_TAG_REPAIR_COST,
        4,
        0,
        1,
        0,
        0,
        0,
    ];
    for _ in 0..5 {
        let payload_len = (2 + nested_bytes.len()) as u16;
        let mut outer = vec![
            item_flag[0],
            item_flag[1],
            1,
            0,
            0,
            1,
            domain::items::COMPONENT_TAG_CONTAINER,
            payload_len.to_le_bytes()[0],
            payload_len.to_le_bytes()[1],
            1,
            0,
        ];
        outer.extend_from_slice(&nested_bytes);
        nested_bytes = outer;
    }
    assert_eq!(
        InventoryState::decode(&wrap(&nested_bytes)),
        Err(ProtocolError::InvalidRange)
    );

    let big_bytes = vec![0x5au8; MAX_CUSTOM_VALUE_BYTES].into_boxed_slice();
    let mut big_components = ItemComponents::default();
    for idx in 0..MAX_CUSTOM_COMPONENTS {
        big_components = big_components.with_custom(
            rid(&format!("mornlea:k{idx:02}")),
            ComponentValue::Bytes(big_bytes.clone()),
        );
    }
    let big = Arc::new(big_components);
    let mut big_hotbar = [ItemStack::EMPTY; HOTBAR_SLOTS];
    for slot in &mut big_hotbar {
        *slot = stack_with(ITEM_STONE, 1, big.clone());
    }
    let mut big_backpack = [ItemStack::EMPTY; BACKPACK_SLOTS];
    for slot in &mut big_backpack[..12] {
        *slot = stack_with(ITEM_STONE, 1, big.clone());
    }
    let huge_inv = InventoryState::new(
        0,
        big_hotbar,
        big_backpack,
        [ItemStack::EMPTY; ARMOR_SLOTS],
        ItemStack::EMPTY,
    )
    .expect("huge inv");
    assert!(MAX_SMALL_PAYLOAD_BYTES < 21 * MAX_CUSTOM_COMPONENTS * MAX_CUSTOM_VALUE_BYTES);
    assert_eq!(huge_inv.encoded_len(), Err(ProtocolError::Allocation));
}

#[test]
fn item_cooldown_packet_round_trips_and_rejects_invalid_wire() {
    assert_eq!(ItemCooldown::PACKET_ID, 38);

    let item_packet = ItemCooldown::new(CooldownGroup::Item(ITEM_STONE), 25).expect("item cd");
    let item_wire = item_packet.encode().expect("encode item cd");
    assert_eq!(item_wire[0], COOLDOWN_GROUP_ITEM);
    assert_eq!(
        ItemCooldown::decode(&item_wire).expect("decode"),
        item_packet
    );

    let clear_packet =
        ItemCooldown::new(CooldownGroup::Named(rid("mornlea:pearl")), 0).expect("clear");
    let clear_wire = clear_packet.encode().expect("encode clear");
    assert_eq!(clear_wire[0], COOLDOWN_GROUP_NAMED);
    assert_eq!(
        ItemCooldown::decode(&clear_wire).expect("decode clear"),
        clear_packet
    );

    let event = Event::try_from(ServerPacket::ItemCooldown(clear_packet.clone())).expect("event");
    assert_eq!(
        event,
        Event::ItemCooldown(DomainItemCooldown::clear(CooldownGroup::Named(rid(
            "mornlea:pearl"
        ))))
    );
    assert_eq!(
        ServerPacket::try_from(event).expect("round-trip packet"),
        ServerPacket::ItemCooldown(clear_packet)
    );

    assert_eq!(
        ItemCooldown::new(CooldownGroup::Item(protocol::ITEM_ID_MAX), 10),
        Err(ProtocolError::InvalidEnum)
    );
    assert_eq!(
        ItemCooldown::new(CooldownGroup::Item(ITEM_STONE), MAX_COOLDOWN_TICKS + 1),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        ItemCooldown::decode(&[9, 1, 0, 0, 0, 0, 0]),
        Err(ProtocolError::InvalidEnum)
    );
    assert_eq!(
        ItemCooldown::decode(&[COOLDOWN_GROUP_NAMED, 3, b'B', b'A', b'D', 0, 0, 0, 0]),
        Err(ProtocolError::InvalidString)
    );
    assert!(ItemCooldown::decode(&item_wire[..item_wire.len() - 1]).is_err());
    let mut trailing = item_wire;
    trailing.push(0);
    assert!(ItemCooldown::decode(&trailing).is_err());
}

#[test]
fn oversized_container_components_return_allocation_error() {
    let big_bytes = vec![0x5au8; MAX_CUSTOM_VALUE_BYTES].into_boxed_slice();
    let mut child_components = ItemComponents::default();
    for idx in 0..MAX_CUSTOM_COMPONENTS {
        child_components = child_components.with_custom(
            rid(&format!("mornlea:k{idx:02}")),
            ComponentValue::Bytes(big_bytes.clone()),
        );
    }
    let child_stack = stack_with(ITEM_STONE, 1, Arc::new(child_components));
    let mut outer = ItemComponents::default();
    for slot in 0..16u8 {
        outer = outer.with_container_slot(slot, child_stack.clone());
    }
    let outer = Arc::new(outer);
    let mut hotbar = [ItemStack::EMPTY; HOTBAR_SLOTS];
    hotbar[0] = stack_with(ITEM_STONE, 1, outer.clone());
    let inv = InventoryState::new(
        0,
        hotbar,
        [ItemStack::EMPTY; BACKPACK_SLOTS],
        [ItemStack::EMPTY; ARMOR_SLOTS],
        ItemStack::EMPTY,
    )
    .expect("valid domain stack");
    assert_eq!(inv.encoded_len(), Err(ProtocolError::Allocation));

    let drop = ItemDrop {
        id: DropId::try_new(0, ChunkPos::new(0, 0), 1, 1).expect("drop id"),
        block_index: 10,
        item: ITEM_STONE,
        count: 1,
        durability: 0,
        components: Some(outer),
    };
    let upserts = ItemDropUpserts::new(7, vec![drop]).expect("valid drop batch");
    assert_eq!(upserts.encoded_len(), Err(ProtocolError::Allocation));
}
