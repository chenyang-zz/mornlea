use protocol::{
    BACKPACK_SLOTS, CHEST_SLOTS, CHESTS_PER_CHUNK, CONTAINER_KIND_CHEST, CONTAINER_KIND_FURNACE,
    CRAFTING_GRID_SIZE_PERSONAL, CRAFTING_GRID_SIZE_WORKBENCH, ChestState, ContainerClosed,
    ContainerRef, CraftingState, FURNACE_BURN_TICKS, FURNACE_SMELT_TICKS, FurnaceState,
    HOTBAR_SLOTS, INVENTORY_STATE_WIRE_BYTES, InventoryState, ItemStack, ProtocolError,
};

use crate::support::{
    EncodeInto, InvalidValueBatchCase, OwnedDecodeCase, RoundTrip, ShortDestinationCase,
    assert_round_trip,
};

const SENTINEL: u8 = 0xa5;

fn stack(item: u16, count: u8, durability: u16) -> ItemStack {
    ItemStack::try_new(item, count, durability).expect("a registered slot value")
}

const FURNACE_REF: ContainerRef = ContainerRef {
    dimension: 0,
    chunk_x: -1,
    chunk_z: 2,
    kind: CONTAINER_KIND_FURNACE,
    slot: 31,
    generation: 1,
};

const CHEST_REF: ContainerRef = ContainerRef {
    dimension: 0,
    chunk_x: -1,
    chunk_z: 2,
    kind: CONTAINER_KIND_CHEST,
    slot: 15,
    generation: 1,
};

const FURNACE_REF_WIRE: [u8; 18] = [
    0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x02, 0x00, 0x00, 0x00, 0x00, 0x1f, 0x01, 0x00,
    0x00, 0x00,
];

const CHEST_REF_WIRE: [u8; 18] = [
    0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x02, 0x00, 0x00, 0x00, 0x01, 0x0f, 0x01, 0x00,
    0x00, 0x00,
];

const INVENTORY_STATE_WIRE: [u8; INVENTORY_STATE_WIRE_BYTES] = [
    0x08, 0x01, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x01, 0x3c, 0x00, 0x02, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x05,
    0x00, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x09, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const CRAFTING_STATE_WIRE: [u8; 51] = [
    0x02, 0x01, 0x00, 0x02, 0x00, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x25, 0x00, 0x01, 0x00, 0x00,
    0x25, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00,
    0x01, 0x00, 0x00,
];

const FURNACE_STATE_WIRE: [u8; 38] = [
    0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x02, 0x00, 0x00, 0x00, 0x00, 0x1f, 0x01, 0x00,
    0x00, 0x00, 0x35, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x00, 0x00, 0x36, 0x00, 0x01, 0x00,
    0x00, 0xc7, 0x40, 0x06, 0x40, 0x06,
];

const CHEST_STATE_WIRE: [u8; 153] = [
    0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x02, 0x00, 0x00, 0x00, 0x01, 0x0f, 0x01, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x01,
    0x3c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x00, 0x00,
];

fn canonical_inventory() -> InventoryState {
    let mut hotbar = [ItemStack::EMPTY; HOTBAR_SLOTS];
    hotbar[0] = stack(1, 5, 0);
    hotbar[4] = stack(3, 64, 0);
    hotbar[8] = stack(10, 1, 60);
    let mut backpack = [ItemStack::EMPTY; BACKPACK_SLOTS];
    backpack[0] = stack(2, 1, 0);
    backpack[13] = stack(5, 12, 0);
    backpack[BACKPACK_SLOTS - 1] = stack(1, 9, 0);
    InventoryState::new(8, hotbar, backpack, [ItemStack::EMPTY; 4], ItemStack::EMPTY)
        .expect("the canonical inventory is valid")
}

fn canonical_crafting() -> CraftingState {
    let mut slots = [ItemStack::EMPTY; 9];
    slots[0] = stack(1, 2, 0);
    slots[1] = stack(1, 2, 0);
    slots[2] = stack(37, 1, 0);
    slots[3] = stack(37, 1, 0);
    CraftingState::new(CRAFTING_GRID_SIZE_PERSONAL, slots, stack(4, 1, 0))
        .expect("the canonical crafting state is valid")
}

fn canonical_furnace() -> FurnaceState {
    FurnaceState::new(
        FURNACE_REF,
        stack(53, 1, 0),
        stack(5, 1, 0),
        stack(54, 1, 0),
        FURNACE_SMELT_TICKS - 1,
        FURNACE_BURN_TICKS,
        FURNACE_BURN_TICKS,
    )
    .expect("the canonical furnace state is valid")
}

fn canonical_chest() -> ChestState {
    let mut items = [ItemStack::EMPTY; CHEST_SLOTS];
    items[0] = stack(1, 5, 0);
    items[15] = stack(10, 1, 60);
    items[CHEST_SLOTS - 1] = stack(2, 1, 0);
    ChestState::new(CHEST_REF, items).expect("the canonical chest state is valid")
}

fn canonical_closed_furnace() -> ContainerClosed {
    ContainerClosed::new(FURNACE_REF).expect("the canonical furnace closure is valid")
}

fn canonical_closed_chest() -> ContainerClosed {
    ContainerClosed::new(CHEST_REF).expect("the canonical chest closure is valid")
}

#[test]
fn inventory_publication_inventory_state_round_trips_through_the_fallible_surface() {
    let record = canonical_inventory();
    let decoded = InventoryState::decode(&INVENTORY_STATE_WIRE).expect("decode");
    assert_round_trip(RoundTrip {
        label: "inventory state",
        noun: "record",
        payload: &INVENTORY_STATE_WIRE,
        validate: || record.validate(),
        encoded_len: || record.encoded_len(),
        encode_into: |dst: &mut [u8]| record.encode_into(dst),
        encode: || record.encode(),
        decode: |payload: &[u8]| InventoryState::decode(payload).map(|_| ()),
        re_encode: || decoded.encode(),
        equals: || decoded == record,
    });
    assert_eq!(INVENTORY_STATE_WIRE.len(), 206);
    assert_eq!(decoded.selected, 8);
    assert_eq!(decoded.hotbar[8], stack(10, 1, 60));
    assert_eq!(decoded.backpack[13], stack(5, 12, 0));
}

#[test]
fn inventory_publication_crafting_state_round_trips_through_the_fallible_surface() {
    let record = canonical_crafting();
    let decoded = CraftingState::decode(&CRAFTING_STATE_WIRE).expect("decode");
    assert_round_trip(RoundTrip {
        label: "crafting state",
        noun: "record",
        payload: &CRAFTING_STATE_WIRE,
        validate: || record.validate(),
        encoded_len: || record.encoded_len(),
        encode_into: |dst: &mut [u8]| record.encode_into(dst),
        encode: || record.encode(),
        decode: |payload: &[u8]| CraftingState::decode(payload).map(|_| ()),
        re_encode: || decoded.encode(),
        equals: || decoded == record,
    });
    assert_eq!(CRAFTING_STATE_WIRE.len(), 51);
    assert_eq!(decoded.size, CRAFTING_GRID_SIZE_PERSONAL);
    assert_eq!(decoded.output, stack(4, 1, 0));
}

#[test]
fn inventory_publication_furnace_state_round_trips_through_the_fallible_surface() {
    let record = canonical_furnace();
    let decoded = FurnaceState::decode(&FURNACE_STATE_WIRE).expect("decode");
    assert_round_trip(RoundTrip {
        label: "furnace state",
        noun: "record",
        payload: &FURNACE_STATE_WIRE,
        validate: || record.validate(),
        encoded_len: || record.encoded_len(),
        encode_into: |dst: &mut [u8]| record.encode_into(dst),
        encode: || record.encode(),
        decode: |payload: &[u8]| FurnaceState::decode(payload).map(|_| ()),
        re_encode: || decoded.encode(),
        equals: || decoded == record,
    });
    assert_eq!(FURNACE_STATE_WIRE.len(), 38);
    assert_eq!(&FURNACE_STATE_WIRE[..18], &FURNACE_REF_WIRE);
    assert_eq!(decoded.furnace, FURNACE_REF);
    assert_eq!(decoded.progress_ticks, 199);
    assert_eq!(decoded.burn_ticks, 1600);
}

#[test]
fn inventory_publication_chest_state_round_trips_through_the_fallible_surface() {
    let record = canonical_chest();
    let decoded = ChestState::decode(&CHEST_STATE_WIRE).expect("decode");
    assert_round_trip(RoundTrip {
        label: "chest state",
        noun: "record",
        payload: &CHEST_STATE_WIRE,
        validate: || record.validate(),
        encoded_len: || record.encoded_len(),
        encode_into: |dst: &mut [u8]| record.encode_into(dst),
        encode: || record.encode(),
        decode: |payload: &[u8]| ChestState::decode(payload).map(|_| ()),
        re_encode: || decoded.encode(),
        equals: || decoded == record,
    });
    assert_eq!(CHEST_STATE_WIRE.len(), 153);
    assert_eq!(&CHEST_STATE_WIRE[..18], &CHEST_REF_WIRE);
    assert_eq!(decoded.chest, CHEST_REF);
}

#[test]
fn inventory_publication_container_closed_round_trips_through_the_fallible_surface() {
    let furnace = canonical_closed_furnace();
    let decoded_furnace = ContainerClosed::decode(&FURNACE_REF_WIRE).expect("decode");
    assert_round_trip(RoundTrip {
        label: "container closed furnace",
        noun: "record",
        payload: &FURNACE_REF_WIRE,
        validate: || furnace.validate(),
        encoded_len: || furnace.encoded_len(),
        encode_into: |dst: &mut [u8]| furnace.encode_into(dst),
        encode: || furnace.encode(),
        decode: |payload: &[u8]| ContainerClosed::decode(payload).map(|_| ()),
        re_encode: || decoded_furnace.encode(),
        equals: || decoded_furnace == furnace,
    });
    let chest = canonical_closed_chest();
    let decoded_chest = ContainerClosed::decode(&CHEST_REF_WIRE).expect("decode");
    assert_round_trip(RoundTrip {
        label: "container closed chest",
        noun: "record",
        payload: &CHEST_REF_WIRE,
        validate: || chest.validate(),
        encoded_len: || chest.encoded_len(),
        encode_into: |dst: &mut [u8]| chest.encode_into(dst),
        encode: || chest.encode(),
        decode: |payload: &[u8]| ContainerClosed::decode(payload).map(|_| ()),
        re_encode: || decoded_chest.encode(),
        equals: || decoded_chest == chest,
    });
    assert_eq!(FURNACE_REF_WIRE.len(), 18);
    assert_eq!(CHEST_REF_WIRE.len(), 18);
}

#[test]
fn inventory_publication_crafting_state_personal_residue_refuses_every_extension_slot() {
    for slot in 4..9 {
        let mut base = [ItemStack::EMPTY; 9];
        base[0] = stack(1, 1, 0);
        let mut state =
            CraftingState::new(CRAFTING_GRID_SIZE_PERSONAL, base, ItemStack::EMPTY).expect("state");
        state.slots[slot] = stack(1, 1, 0);
        assert_eq!(
            state.validate(),
            Err(ProtocolError::InvalidRange),
            "personal residue in slot {slot} must be refused"
        );
        assert_eq!(
            state.encoded_len(),
            Err(ProtocolError::InvalidRange),
            "personal residue in slot {slot} must never reach a size decision"
        );
        assert_eq!(
            state.encode(),
            Err(ProtocolError::InvalidRange),
            "personal residue in slot {slot} must never be published"
        );
        state.size = CRAFTING_GRID_SIZE_WORKBENCH;
        assert!(
            state.validate().is_ok(),
            "the workbench admits all nine cells"
        );
    }
    for size in [0u8, 1, 4, 255] {
        let mut state = canonical_crafting();
        state.size = size;
        assert_eq!(
            state.validate(),
            Err(ProtocolError::InvalidRange),
            "size {size} must be refused"
        );
        assert_eq!(
            state.encode(),
            Err(ProtocolError::InvalidRange),
            "size {size} must never be published"
        );
    }
}

#[test]
fn inventory_publication_furnace_state_invents_no_timer_relation() {
    let active = canonical_furnace();
    assert!(active.validate().is_ok());
    assert_eq!(active.progress_ticks, FURNACE_SMELT_TICKS - 1);
    assert_eq!(active.burn_ticks, FURNACE_BURN_TICKS);
    let idle = FurnaceState::new(
        FURNACE_REF,
        ItemStack::EMPTY,
        ItemStack::EMPTY,
        ItemStack::EMPTY,
        0,
        0,
        0,
    )
    .expect("the idle furnace is valid");
    assert!(idle.validate().is_ok());
    assert_eq!(
        idle.encode().expect("encode the idle furnace").len(),
        38,
        "the idle furnace publishes the same stride"
    );
    let burning = FurnaceState::new(
        FURNACE_REF,
        ItemStack::EMPTY,
        ItemStack::EMPTY,
        ItemStack::EMPTY,
        0,
        FURNACE_BURN_TICKS,
        FURNACE_BURN_TICKS,
    )
    .expect("the burning furnace is valid");
    assert!(burning.validate().is_ok());
    let mut at_limit = active.clone();
    at_limit.progress_ticks = FURNACE_SMELT_TICKS;
    assert_eq!(at_limit.validate(), Err(ProtocolError::InvalidRange));
    let mut above = active;
    above.burn_ticks = FURNACE_BURN_TICKS + 1;
    assert_eq!(above.validate(), Err(ProtocolError::InvalidRange));
}

#[test]
fn inventory_publication_invalid_value_wins_over_short_capacity() {
    let mut bad_selected = canonical_inventory();
    bad_selected.selected = 9;
    let mut bad_size = canonical_crafting();
    bad_size.size = 0;
    let mut bad_residue = canonical_crafting();
    bad_residue.slots[4] = stack(1, 1, 0);
    let mut bad_progress = canonical_furnace();
    bad_progress.progress_ticks = FURNACE_SMELT_TICKS;
    let mut bad_fuel = canonical_furnace();
    bad_fuel.fuel = stack(1, 1, 0);
    let mut bad_kind = canonical_furnace();
    bad_kind.furnace.kind = CONTAINER_KIND_CHEST;
    let mut bad_chest_kind = canonical_chest();
    bad_chest_kind.chest.kind = CONTAINER_KIND_FURNACE;
    let mut bad_generation = canonical_chest();
    bad_generation.chest.generation = 0;
    let mut bad_slot = canonical_chest();
    bad_slot.chest.slot = CHESTS_PER_CHUNK;
    let mut bad_none = canonical_closed_furnace();
    bad_none.container.generation = 0;
    let mut bad_unknown_kind = canonical_closed_furnace();
    bad_unknown_kind.container.kind = 2;

    let cases = vec![
        InvalidValueBatchCase {
            label: "inventory state selected above the hotbar",
            error: ProtocolError::InvalidRange,
            needed: INVENTORY_STATE_WIRE.len(),
            encoders: {
                let record = bad_selected.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "crafting state unknown size",
            error: ProtocolError::InvalidRange,
            needed: CRAFTING_STATE_WIRE.len(),
            encoders: {
                let record = bad_size.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "crafting state personal residue",
            error: ProtocolError::InvalidRange,
            needed: CRAFTING_STATE_WIRE.len(),
            encoders: {
                let record = bad_residue.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "furnace state progress at the requirement",
            error: ProtocolError::InvalidRange,
            needed: FURNACE_STATE_WIRE.len(),
            encoders: {
                let record = bad_progress.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "furnace state fuel is not coal",
            error: ProtocolError::InvalidRange,
            needed: FURNACE_STATE_WIRE.len(),
            encoders: {
                let record = bad_fuel.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "furnace state reference names a chest",
            error: ProtocolError::InvalidEnum,
            needed: FURNACE_STATE_WIRE.len(),
            encoders: {
                let record = bad_kind.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "chest state reference names a furnace",
            error: ProtocolError::InvalidEnum,
            needed: CHEST_STATE_WIRE.len(),
            encoders: {
                let record = bad_chest_kind.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "chest state reference generation is zero",
            error: ProtocolError::InvalidRange,
            needed: CHEST_STATE_WIRE.len(),
            encoders: {
                let record = bad_generation.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "chest state reference slot above the array",
            error: ProtocolError::InvalidRange,
            needed: CHEST_STATE_WIRE.len(),
            encoders: {
                let record = bad_slot.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "container closed generation is zero",
            error: ProtocolError::InvalidRange,
            needed: FURNACE_REF_WIRE.len(),
            encoders: {
                let record = bad_none;
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "container closed unknown kind",
            error: ProtocolError::InvalidEnum,
            needed: FURNACE_REF_WIRE.len(),
            encoders: {
                let record = bad_unknown_kind;
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
    ];

    for InvalidValueBatchCase {
        label,
        error,
        needed,
        encoders,
    } in cases
    {
        for encode_into in &encoders {
            for available in [0usize, needed - 1, needed] {
                let mut dst = vec![SENTINEL; available];
                assert_eq!(
                    encode_into.call(&mut dst),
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
                encode_into.call(&mut exact),
                Err(error),
                "{label}: the exact destination still refuses the value error"
            );
            assert!(
                exact.iter().all(|byte| *byte == 0),
                "{label}: the exact destination was modified on a value refusal"
            );
        }
    }

    assert_eq!(bad_selected.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(bad_size.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(bad_residue.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(bad_progress.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(bad_fuel.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(bad_kind.encode(), Err(ProtocolError::InvalidEnum));
    assert_eq!(bad_chest_kind.encode(), Err(ProtocolError::InvalidEnum));
    assert_eq!(bad_generation.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(bad_slot.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(bad_none.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(bad_unknown_kind.encode(), Err(ProtocolError::InvalidEnum));
}

#[test]
fn inventory_publication_decode_rejects_every_proper_truncation() {
    let cases = vec![
        OwnedDecodeCase {
            label: "inventory state",
            payload: INVENTORY_STATE_WIRE.to_vec(),
            decode: |payload: &[u8]| InventoryState::decode(payload).map(|_| ()),
        },
        OwnedDecodeCase {
            label: "crafting state",
            payload: CRAFTING_STATE_WIRE.to_vec(),
            decode: |payload: &[u8]| CraftingState::decode(payload).map(|_| ()),
        },
        OwnedDecodeCase {
            label: "furnace state",
            payload: FURNACE_STATE_WIRE.to_vec(),
            decode: |payload: &[u8]| FurnaceState::decode(payload).map(|_| ()),
        },
        OwnedDecodeCase {
            label: "chest state",
            payload: CHEST_STATE_WIRE.to_vec(),
            decode: |payload: &[u8]| ChestState::decode(payload).map(|_| ()),
        },
        OwnedDecodeCase {
            label: "container closed",
            payload: FURNACE_REF_WIRE.to_vec(),
            decode: |payload: &[u8]| ContainerClosed::decode(payload).map(|_| ()),
        },
    ];
    for OwnedDecodeCase {
        label,
        payload,
        decode,
    } in cases
    {
        for cut in 0..payload.len() {
            let error = decode(&payload[..cut])
                .err()
                .unwrap_or_else(|| panic!("{label}: truncation at {cut} bytes decoded"));
            assert_eq!(
                error,
                ProtocolError::Truncated,
                "{label}: truncation at {cut} bytes reports {error:?}"
            );
        }
    }
}

#[test]
fn inventory_publication_decode_rejects_one_trailing_byte() {
    let cases = vec![
        OwnedDecodeCase {
            label: "inventory state",
            payload: {
                let mut wire = INVENTORY_STATE_WIRE.to_vec();
                wire.push(0x00);
                wire
            },
            decode: |payload: &[u8]| InventoryState::decode(payload).map(|_| ()),
        },
        OwnedDecodeCase {
            label: "crafting state",
            payload: {
                let mut wire = CRAFTING_STATE_WIRE.to_vec();
                wire.push(0x00);
                wire
            },
            decode: |payload: &[u8]| CraftingState::decode(payload).map(|_| ()),
        },
        OwnedDecodeCase {
            label: "furnace state",
            payload: {
                let mut wire = FURNACE_STATE_WIRE.to_vec();
                wire.push(0x00);
                wire
            },
            decode: |payload: &[u8]| FurnaceState::decode(payload).map(|_| ()),
        },
        OwnedDecodeCase {
            label: "chest state",
            payload: {
                let mut wire = CHEST_STATE_WIRE.to_vec();
                wire.push(0x00);
                wire
            },
            decode: |payload: &[u8]| ChestState::decode(payload).map(|_| ()),
        },
        OwnedDecodeCase {
            label: "container closed",
            payload: {
                let mut wire = FURNACE_REF_WIRE.to_vec();
                wire.push(0x00);
                wire
            },
            decode: |payload: &[u8]| ContainerClosed::decode(payload).map(|_| ()),
        },
    ];
    for OwnedDecodeCase {
        label,
        payload,
        decode,
    } in cases
    {
        let error = decode(&payload)
            .err()
            .unwrap_or_else(|| panic!("{label}: one trailing byte decoded"));
        assert_eq!(
            error,
            ProtocolError::TrailingBytes,
            "{label}: one trailing byte reports {error:?}"
        );
    }
}

fn mutate_inventory_wire(mutator: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut wire = INVENTORY_STATE_WIRE.to_vec();
    mutator(&mut wire);
    wire
}

fn with_reference(wire: &[u8], mutator: impl FnOnce(&mut [u8; 18])) -> Vec<u8> {
    let mut owned = wire.to_vec();
    let (reference, _) = owned.split_at_mut(18);
    let reference: &mut [u8; 18] = reference.try_into().expect("the reference stride is 18");
    mutator(reference);
    owned
}

#[test]
fn inventory_publication_decode_rejects_the_pinned_invalid_values() {
    assert_eq!(
        InventoryState::decode(&mutate_inventory_wire(|wire| wire[0] = 9)),
        Err(ProtocolError::InvalidRange),
        "selected index nine"
    );
    assert_eq!(
        InventoryState::decode(&mutate_inventory_wire(|wire| {
            wire[44..46].copy_from_slice(&0u16.to_le_bytes());
        })),
        Err(ProtocolError::InvalidRange),
        "a durable tool at durability zero"
    );
    assert_eq!(
        InventoryState::decode(&mutate_inventory_wire(|wire| {
            wire[46..48].copy_from_slice(&protocol::ITEM_ID_MAX.to_le_bytes());
        })),
        Err(ProtocolError::InvalidEnum),
        "an unregistered item number"
    );

    assert_eq!(
        CraftingState::decode(&{
            let mut wire = CRAFTING_STATE_WIRE;
            wire[0] = 0;
            wire.to_vec()
        }),
        Err(ProtocolError::InvalidRange),
        "size zero"
    );
    assert_eq!(
        CraftingState::decode(&{
            let mut wire = CRAFTING_STATE_WIRE;
            wire[0] = 4;
            wire.to_vec()
        }),
        Err(ProtocolError::InvalidRange),
        "size four"
    );
    assert_eq!(
        CraftingState::decode(&{
            let mut wire = CRAFTING_STATE_WIRE;
            wire[21..26].copy_from_slice(&[0x01, 0x00, 0x01, 0x00, 0x00]);
            wire.to_vec()
        }),
        Err(ProtocolError::InvalidRange),
        "personal residue in slot four"
    );

    assert_eq!(
        FurnaceState::decode(&{
            let mut wire = FURNACE_STATE_WIRE;
            wire[33] = FURNACE_SMELT_TICKS;
            wire.to_vec()
        }),
        Err(ProtocolError::InvalidRange),
        "progress at the requirement"
    );
    assert_eq!(
        FurnaceState::decode(&{
            let mut wire = FURNACE_STATE_WIRE;
            wire[34..36].copy_from_slice(&(FURNACE_BURN_TICKS + 1).to_le_bytes());
            wire.to_vec()
        }),
        Err(ProtocolError::InvalidRange),
        "burn time above the ceiling"
    );
    assert_eq!(
        FurnaceState::decode(&with_reference(&FURNACE_STATE_WIRE, |reference| {
            reference[12] = CONTAINER_KIND_CHEST;
        })),
        Err(ProtocolError::InvalidEnum),
        "the reference names a chest"
    );
    assert_eq!(
        FurnaceState::decode(&with_reference(&FURNACE_STATE_WIRE, |reference| {
            reference[14..18].copy_from_slice(&0u32.to_le_bytes());
        })),
        Err(ProtocolError::InvalidRange),
        "the reference generation is zero"
    );
    assert_eq!(
        FurnaceState::decode(&{
            let mut wire = FURNACE_STATE_WIRE;
            wire[23..28].copy_from_slice(&[0x01, 0x00, 0x01, 0x00, 0x00]);
            wire.to_vec()
        }),
        Err(ProtocolError::InvalidRange),
        "the fuel slot holds stone"
    );
    assert_eq!(
        FurnaceState::decode(&{
            let mut wire = FURNACE_STATE_WIRE;
            wire[28..33].copy_from_slice(&[0x03, 0x00, 0x01, 0x00, 0x00]);
            wire.to_vec()
        }),
        Err(ProtocolError::InvalidRange),
        "the output slot holds dirt"
    );

    assert_eq!(
        ChestState::decode(&with_reference(&CHEST_STATE_WIRE, |reference| {
            reference[12] = CONTAINER_KIND_FURNACE;
        })),
        Err(ProtocolError::InvalidEnum),
        "the reference names a furnace"
    );
    assert_eq!(
        ChestState::decode(&with_reference(&CHEST_STATE_WIRE, |reference| {
            reference[13] = 16;
        })),
        Err(ProtocolError::InvalidRange),
        "the reference slot is above the chest array"
    );
    assert_eq!(
        ChestState::decode(&{
            let mut wire = CHEST_STATE_WIRE;
            wire[18..20].copy_from_slice(&protocol::ITEM_ID_MAX.to_le_bytes());
            wire.to_vec()
        }),
        Err(ProtocolError::InvalidEnum),
        "an unregistered item number"
    );

    assert_eq!(
        ContainerClosed::decode(&[0u8; 18]),
        Err(ProtocolError::InvalidRange),
        "the exact all-zero absent record"
    );
    assert_eq!(
        ContainerClosed::decode(&{
            let mut wire = FURNACE_REF_WIRE;
            wire[0..4].copy_from_slice(&(-1i32).to_le_bytes());
            wire.to_vec()
        }),
        Err(ProtocolError::InvalidRange),
        "a foreign dimension"
    );
    assert_eq!(
        ContainerClosed::decode(&{
            let mut wire = CHEST_REF_WIRE;
            wire[12] = 2;
            wire.to_vec()
        }),
        Err(ProtocolError::InvalidEnum),
        "an unknown container kind"
    );
}

#[test]
fn inventory_publication_encode_into_leaves_a_short_destination_unchanged() {
    let cases = vec![
        ShortDestinationCase {
            label: "inventory state",
            length: INVENTORY_STATE_WIRE.len(),
            encode_into: EncodeInto::new(|dst: &mut [u8]| canonical_inventory().encode_into(dst)),
        },
        ShortDestinationCase {
            label: "crafting state",
            length: CRAFTING_STATE_WIRE.len(),
            encode_into: EncodeInto::new(|dst: &mut [u8]| canonical_crafting().encode_into(dst)),
        },
        ShortDestinationCase {
            label: "furnace state",
            length: FURNACE_STATE_WIRE.len(),
            encode_into: EncodeInto::new(|dst: &mut [u8]| canonical_furnace().encode_into(dst)),
        },
        ShortDestinationCase {
            label: "chest state",
            length: CHEST_STATE_WIRE.len(),
            encode_into: EncodeInto::new(|dst: &mut [u8]| canonical_chest().encode_into(dst)),
        },
        ShortDestinationCase {
            label: "container closed",
            length: FURNACE_REF_WIRE.len(),
            encode_into: EncodeInto::new(|dst: &mut [u8]| {
                canonical_closed_furnace().encode_into(dst)
            }),
        },
    ];
    for ShortDestinationCase {
        label,
        length,
        encode_into,
    } in cases
    {
        for available in [0usize, length - 1, length - 3] {
            let mut dst = vec![SENTINEL; available];
            let error = encode_into
                .call(&mut dst)
                .expect_err("a short destination must be refused");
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
fn inventory_publication_the_stack_rule_boundaries_stay_pinned() {
    let mut wire = INVENTORY_STATE_WIRE.to_vec();
    wire[1..6].copy_from_slice(&[0x01, 0x00, 0x40, 0x00, 0x00]);
    assert!(
        InventoryState::decode(&wire).is_ok(),
        "a full stack is admissible"
    );
    wire[1..6].copy_from_slice(&[0x01, 0x00, 0x41, 0x00, 0x00]);
    assert_eq!(
        InventoryState::decode(&wire),
        Err(ProtocolError::InvalidRange),
        "one above the stack limit"
    );
    wire[1..6].copy_from_slice(&[0x01, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(
        InventoryState::decode(&wire),
        Err(ProtocolError::InvalidRange),
        "a zero count"
    );
    wire[1..6].copy_from_slice(&[0x01, 0x00, 0x05, 0x00, 0x00]);
    wire[41..46].copy_from_slice(&[0x0a, 0x00, 0x01, 0x01, 0x00]);
    assert!(
        InventoryState::decode(&wire).is_ok(),
        "the tool at durability one is admissible"
    );
    wire[41..46].copy_from_slice(&[0x0a, 0x00, 0x01, 0x83, 0x00]);
    assert!(
        InventoryState::decode(&wire).is_ok(),
        "the tool at durability 131 is admissible"
    );
    wire[41..46].copy_from_slice(&[0x0a, 0x00, 0x01, 0x84, 0x00]);
    assert_eq!(
        InventoryState::decode(&wire),
        Err(ProtocolError::InvalidRange),
        "the tool above durability 131"
    );
    wire[41..46].copy_from_slice(&[0x0a, 0x00, 0x02, 0x00, 0x01]);
    assert_eq!(
        InventoryState::decode(&wire),
        Err(ProtocolError::InvalidRange),
        "the tool at count two"
    );
    wire[1..6].copy_from_slice(&[0x01, 0x00, 0x01, 0x00, 0x01]);
    assert_eq!(
        InventoryState::decode(&wire),
        Err(ProtocolError::InvalidRange),
        "stone with a durability"
    );
    wire[1..6].copy_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x00]);
    assert_eq!(
        InventoryState::decode(&wire),
        Err(ProtocolError::InvalidRange),
        "the absent item with a count"
    );
    wire[1..6].copy_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x01]);
    assert_eq!(
        InventoryState::decode(&wire),
        Err(ProtocolError::InvalidRange),
        "the absent item with a durability"
    );
}

#[test]
fn inventory_publication_packet_ids_are_pinned() {
    assert_eq!(InventoryState::PACKET_ID, 10);
    assert_eq!(CraftingState::PACKET_ID, 21);
    assert_eq!(FurnaceState::PACKET_ID, 13);
    assert_eq!(ChestState::PACKET_ID, 15);
    assert_eq!(ContainerClosed::PACKET_ID, 14);
}
