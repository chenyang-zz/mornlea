use domain::ChunkPos;
use protocol::{
    DROP_ID_WIRE_BYTES, DropId, ITEM_DROP_WIRE_BYTES, ItemDrop, ItemDropRemoves, ItemDropUpserts,
    MAX_CHUNK_BLOCK_INDEX, MAX_ITEM_DROP_BATCH, ProtocolError,
};

use crate::support::{
    EncodeInto, InvalidValueBatchCase, RoundTrip, ShortDestinationCase, assert_round_trip,
};

const SENTINEL: u8 = 0xa5;

const ITEM_DROP_UPSERTS_WIRE: [u8; 61] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0xff, 0xff, 0xff, 0x07, 0x00, 0x00,
    0x00, 0xfd, 0xff, 0xff, 0xff, 0x1f, 0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x04, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0xfc, 0xff, 0xff, 0xff, 0x09, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0xff, 0x7f, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
const ITEM_DROP_REMOVES_WIRE: [u8; 26] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
    0x00, 0xfe, 0xff, 0xff, 0xff, 0x03, 0x07, 0x00, 0x00, 0x00,
];

const ITEM_DROP_ORDERED_PAIR_WIRE: [u8; 43] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0xff, 0xff, 0xff, 0x1f, 0x00, 0x00,
    0x00, 0x1f, 0x00, 0x00, 0x00, 0x1f, 0xff, 0xff, 0xff, 0xff, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
];

fn drop_id(dimension: i32, chunk_x: i32, chunk_z: i32, slot: u8, generation: u32) -> DropId {
    DropId::try_new(dimension, ChunkPos::new(chunk_x, chunk_z), slot, generation)
        .expect("reviewed drop identity")
}

fn drop_record(id: DropId, block_index: u32, item: u16, count: u8, durability: u16) -> ItemDrop {
    ItemDrop {
        id,
        block_index,
        item,
        count,
        durability,
        components: None,
    }
}

fn canonical_upserts() -> ItemDropUpserts {
    ItemDropUpserts::new(
        0,
        vec![
            drop_record(drop_id(-1, 7, -3, 31, u32::MAX), 0, 1, 4, 0),
            drop_record(
                drop_id(256, -4, 9, 0, 1),
                MAX_CHUNK_BLOCK_INDEX - 1,
                0,
                0,
                0,
            ),
        ],
    )
    .expect("the canonical batch is valid")
}

fn canonical_removes() -> ItemDropRemoves {
    ItemDropRemoves::new(0, vec![drop_id(0, 1, -2, 3, 7)]).expect("the canonical batch is valid")
}

fn full_removes() -> ItemDropRemoves {
    let ids: Vec<DropId> = (0..MAX_ITEM_DROP_BATCH as i32)
        .map(|dimension| drop_id(dimension, 0, 0, 0, 1))
        .collect();
    ItemDropRemoves::new(0, ids).expect("the full batch is valid")
}

fn full_upserts() -> ItemDropUpserts {
    let drops: Vec<ItemDrop> = (0..MAX_ITEM_DROP_BATCH as i32)
        .map(|dimension| drop_record(drop_id(dimension, 0, 0, 0, 1), 1, 1, 1, 0))
        .collect();
    ItemDropUpserts::new(0, drops).expect("the full batch is valid")
}

#[test]
fn item_drops_upserts_round_trips_through_the_fallible_surface() {
    let upserts = canonical_upserts();
    let decoded = ItemDropUpserts::decode(&ITEM_DROP_UPSERTS_WIRE).expect("decode");
    assert_round_trip(RoundTrip {
        label: "item drop upserts",
        noun: "batch",
        payload: &ITEM_DROP_UPSERTS_WIRE,
        validate: || upserts.validate(),
        encoded_len: || upserts.encoded_len(),
        encode_into: |dst: &mut [u8]| upserts.encode_into(dst),
        encode: || upserts.encode(),
        decode: |payload: &[u8]| ItemDropUpserts::decode(payload).map(|_| ()),
        re_encode: || decoded.encode(),
        equals: || decoded == upserts,
    });
    assert_eq!(
        ITEM_DROP_UPSERTS_WIRE.len(),
        8 + 1 + 2 * ITEM_DROP_WIRE_BYTES
    );
    assert_eq!(decoded.server_tick, 0);
    assert_eq!(decoded.drops.len(), 2);
    assert_eq!(decoded.drops[0].id.dimension(), -1);
    assert_eq!(decoded.drops[1].id.dimension(), 256);
    assert_eq!(decoded.drops[0].id.slot(), 31);
    assert_eq!(decoded.drops[0].id.generation(), u32::MAX);
    assert_eq!(decoded.drops[1].id.slot(), 0);
    assert_eq!(decoded.drops[1].id.generation(), 1);
    assert_eq!(decoded.drops[0].block_index, 0);
    assert_eq!(decoded.drops[1].block_index, MAX_CHUNK_BLOCK_INDEX - 1);
    assert_eq!(
        (
            decoded.drops[0].item,
            decoded.drops[0].count,
            decoded.drops[0].durability
        ),
        (1, 4, 0)
    );
    assert_eq!(
        (
            decoded.drops[1].item,
            decoded.drops[1].count,
            decoded.drops[1].durability
        ),
        (0, 0, 0)
    );
}

#[test]
fn item_drops_removes_round_trips_through_the_fallible_surface() {
    let removes = canonical_removes();
    let decoded = ItemDropRemoves::decode(&ITEM_DROP_REMOVES_WIRE).expect("decode");
    assert_round_trip(RoundTrip {
        label: "item drop removes",
        noun: "batch",
        payload: &ITEM_DROP_REMOVES_WIRE,
        validate: || removes.validate(),
        encoded_len: || removes.encoded_len(),
        encode_into: |dst: &mut [u8]| removes.encode_into(dst),
        encode: || removes.encode(),
        decode: |payload: &[u8]| ItemDropRemoves::decode(payload).map(|_| ()),
        re_encode: || decoded.encode(),
        equals: || decoded == removes,
    });
    assert_eq!(ITEM_DROP_REMOVES_WIRE.len(), 8 + 1 + DROP_ID_WIRE_BYTES);
    assert_eq!(decoded.server_tick, 0);
    assert_eq!(decoded.ids.len(), 1);
    assert_eq!(decoded.ids[0].dimension(), 0);
    assert_eq!(decoded.ids[0].chunk().x(), 1);
    assert_eq!(decoded.ids[0].chunk().z(), -2);
    assert_eq!(decoded.ids[0].slot(), 3);
    assert_eq!(decoded.ids[0].generation(), 7);
}

#[test]
fn item_drops_identity_order_compares_the_raw_dimension_first() {
    let negative = drop_id(-1, 31, 31, 31, u32::MAX);
    let zero = drop_id(0, 0, 0, 0, 1);
    let one = drop_id(1, 0, 0, 0, 1);
    let wide = drop_id(256, 0, 0, 0, 1);
    assert!(
        negative < zero,
        "the −1 dimension sorts before the 0 dimension"
    );
    assert!(
        zero < one && one < wide,
        "the raw dimension order is ascending"
    );

    let ordered = ItemDropRemoves::new(0, vec![negative, wide]).expect("an ordered pair is valid");
    assert_eq!(ordered.ids, vec![negative, wide]);
    assert_eq!(
        ItemDropRemoves::new(0, vec![wide, negative]),
        Err(ProtocolError::InvalidRange)
    );
    let decoded = ItemDropRemoves::decode(&ITEM_DROP_ORDERED_PAIR_WIRE).expect("decode");
    assert_eq!(decoded.ids, vec![negative, wide]);

    let ordered_upserts = ItemDropUpserts::new(
        0,
        vec![
            drop_record(negative, 0, 0, 0, 0),
            drop_record(wide, 1, 0, 0, 0),
        ],
    )
    .expect("an ordered pair is valid");
    assert_eq!(
        ItemDropUpserts::new(
            0,
            vec![
                drop_record(wide, 0, 0, 0, 0),
                drop_record(negative, 1, 0, 0, 0),
            ],
        ),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(ordered_upserts.drops.len(), 2);
}

#[test]
fn item_drops_block_index_boundary_is_exact() {
    let mut above = canonical_upserts();
    above.drops[1].block_index = MAX_CHUNK_BLOCK_INDEX;
    assert_eq!(
        ItemDropUpserts::new(0, above.drops.clone()),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(above.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(above.encoded_len(), Err(ProtocolError::InvalidRange));
    assert_eq!(above.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(
        above.encode_into(&mut [0u8; ITEM_DROP_UPSERTS_WIRE.len()]),
        Err(ProtocolError::InvalidRange)
    );

    let mut payload = ITEM_DROP_UPSERTS_WIRE;
    payload[52..56].copy_from_slice(&MAX_CHUNK_BLOCK_INDEX.to_le_bytes());
    assert_eq!(
        ItemDropUpserts::decode(&payload),
        Err(ProtocolError::InvalidRange)
    );
    let boundary = MAX_CHUNK_BLOCK_INDEX - 1;
    assert_eq!(ITEM_DROP_UPSERTS_WIRE[52..56], boundary.to_le_bytes());
}

#[test]
fn item_drops_the_count_bound_fires_before_the_record_rule() {
    for count in [0u8, 33] {
        let mut short = ITEM_DROP_UPSERTS_WIRE.to_vec();
        short[8] = count;
        short.truncate(20);
        assert_eq!(
            ItemDropUpserts::decode(&short),
            Err(ProtocolError::InvalidRange),
            "count {count} is refused at the count bound"
        );
        assert_eq!(
            ItemDropRemoves::decode(&short),
            Err(ProtocolError::InvalidRange),
            "count {count} is refused at the count bound"
        );
        let mut full = ITEM_DROP_UPSERTS_WIRE;
        full[8] = count;
        assert_eq!(
            ItemDropUpserts::decode(&full),
            Err(ProtocolError::InvalidRange)
        );
    }
    let mut mismatched = ITEM_DROP_REMOVES_WIRE;
    mismatched[8] = 2;
    assert_eq!(
        ItemDropRemoves::decode(&mismatched),
        Err(ProtocolError::Truncated)
    );
    let mut mismatched_upserts = ITEM_DROP_UPSERTS_WIRE;
    mismatched_upserts[8] = 3;
    assert_eq!(
        ItemDropUpserts::decode(&mismatched_upserts),
        Err(ProtocolError::Truncated)
    );
    assert_eq!(
        ItemDropUpserts::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        ItemDropRemoves::new(0, Vec::new()),
        Err(ProtocolError::InvalidRange)
    );
    let over: Vec<DropId> = (0..=MAX_ITEM_DROP_BATCH as i32)
        .map(|dimension| drop_id(dimension, 0, 0, 0, 1))
        .collect();
    assert_eq!(
        ItemDropRemoves::new(0, over),
        Err(ProtocolError::InvalidRange)
    );
}

#[test]
fn item_drops_admit_the_full_batch_at_the_record_ceiling() {
    let removes = full_removes();
    assert_eq!(removes.ids.len(), MAX_ITEM_DROP_BATCH as usize);
    assert_eq!(
        removes.encoded_len().expect("encoded_len"),
        8 + 1 + MAX_ITEM_DROP_BATCH as usize * DROP_ID_WIRE_BYTES
    );
    let wire = removes.encode().expect("encode the full batch");
    assert_eq!(wire.len(), 553);
    assert_eq!(
        ItemDropRemoves::decode(&wire).expect("decode the full batch"),
        removes
    );
    let mut exact = vec![0u8; 553];
    assert_eq!(removes.encode_into(&mut exact).expect("encode_into"), 553);
    assert_eq!(exact, wire);

    let upserts = full_upserts();
    assert_eq!(upserts.drops.len(), MAX_ITEM_DROP_BATCH as usize);
    assert_eq!(
        upserts.encoded_len().expect("encoded_len"),
        8 + 1 + MAX_ITEM_DROP_BATCH as usize * ITEM_DROP_WIRE_BYTES
    );
    let wire = upserts.encode().expect("encode the full upsert batch");
    assert_eq!(
        ItemDropUpserts::decode(&wire).expect("decode the full upsert batch"),
        upserts
    );
}

#[test]
fn item_drops_the_stack_rule_preserves_the_valid_empty_triple() {
    let empty = drop_record(drop_id(0, 0, 0, 0, 1), 0, 0, 0, 0);
    let upserts = ItemDropUpserts::new(0, vec![empty]).expect("the empty triple is valid");
    let decoded = ItemDropUpserts::decode(&upserts.encode().expect("encode")).expect("decode");
    assert_eq!(decoded, upserts);
    for bad in [
        drop_record(drop_id(0, 0, 0, 0, 1), 0, 0, 1, 0),
        drop_record(drop_id(0, 0, 0, 0, 1), 0, 0, 0, 1),
        drop_record(drop_id(0, 0, 0, 0, 1), 0, 0, 1, 1),
    ] {
        assert_eq!(
            ItemDropUpserts::new(0, vec![bad]),
            Err(ProtocolError::InvalidRange),
            "a non-canonical empty stack is refused"
        );
    }
    for bad in [
        drop_record(drop_id(0, 0, 0, 0, 1), 0, 1, 65, 0),
        drop_record(drop_id(0, 0, 0, 0, 1), 0, 10, 1, 0),
        drop_record(drop_id(0, 0, 0, 0, 1), 0, 10, 1, 200),
    ] {
        assert_eq!(
            ItemDropUpserts::new(0, vec![bad]),
            Err(ProtocolError::InvalidRange),
            "a stack the domain rule refuses is refused"
        );
    }
}

#[test]
fn item_drops_unregistered_item_number_is_pinned_here_not_in_the_corpus() {
    let mut payload = ITEM_DROP_UPSERTS_WIRE;
    payload[30..32].copy_from_slice(&protocol::ITEM_ID_MAX.to_le_bytes());
    payload[32] = 1;
    assert_eq!(
        ItemDropUpserts::decode(&payload),
        Err(ProtocolError::InvalidEnum),
        "an unregistered item number is the Rust enum boundary"
    );
    let mut unregistered = canonical_upserts();
    unregistered.drops[0].item = protocol::ITEM_ID_MAX;
    assert_eq!(unregistered.encode(), Err(ProtocolError::InvalidEnum));
    assert_eq!(unregistered.validate(), Err(ProtocolError::InvalidEnum));
    assert_eq!(unregistered.encoded_len(), Err(ProtocolError::InvalidEnum));
    assert_eq!(protocol::ITEM_ID_MAX, 205);
}

#[test]
fn item_drops_the_identity_rejection_is_the_identity_boundary() {
    let mut slot_above = ITEM_DROP_UPSERTS_WIRE;
    slot_above[21] = 32;
    assert_eq!(
        ItemDropUpserts::decode(&slot_above),
        Err(ProtocolError::InvalidIdentity)
    );
    let mut zero_generation = ITEM_DROP_UPSERTS_WIRE;
    for byte in &mut zero_generation[22..26] {
        *byte = 0;
    }
    assert_eq!(
        ItemDropUpserts::decode(&zero_generation),
        Err(ProtocolError::InvalidIdentity)
    );

    let mut remove_slot_above = ITEM_DROP_REMOVES_WIRE;
    remove_slot_above[21] = 32;
    assert_eq!(
        ItemDropRemoves::decode(&remove_slot_above),
        Err(ProtocolError::InvalidIdentity)
    );
    let mut remove_zero_generation = ITEM_DROP_REMOVES_WIRE;
    for byte in &mut remove_zero_generation[22..26] {
        *byte = 0;
    }
    assert_eq!(
        ItemDropRemoves::decode(&remove_zero_generation),
        Err(ProtocolError::InvalidIdentity)
    );

    assert!(DropId::try_new(0, ChunkPos::new(0, 0), 32, 1).is_err());
    assert!(DropId::try_new(0, ChunkPos::new(0, 0), 0, 0).is_err());
    assert!(DropId::try_new(-1, ChunkPos::new(0, 0), 0, 1).is_ok());
    assert!(DropId::try_new(256, ChunkPos::new(0, 0), 0, 1).is_ok());
}

#[test]
fn item_drops_invalid_value_wins_over_short_capacity() {
    let mut above_block_index = canonical_upserts();
    above_block_index.drops[0].block_index = MAX_CHUNK_BLOCK_INDEX;
    let mut over_count = canonical_upserts();
    over_count.drops[0].count = 65;
    let mut non_canonical_empty = canonical_upserts();
    non_canonical_empty.drops[1] = drop_record(
        drop_id(256, -4, 9, 0, 1),
        MAX_CHUNK_BLOCK_INDEX - 1,
        0,
        1,
        0,
    );
    let mut duplicate = canonical_upserts();
    duplicate.drops[1] = duplicate.drops[0].clone();
    let mut reversed = canonical_upserts();
    reversed.drops.reverse();
    let mut empty_upserts = canonical_upserts();
    empty_upserts.drops.clear();
    let mut empty_removes = canonical_removes();
    empty_removes.ids.clear();
    let mut duplicate_removes = canonical_removes();
    duplicate_removes.ids.push(duplicate_removes.ids[0]);
    let mut reversed_removes = canonical_removes();
    reversed_removes.ids.insert(0, drop_id(256, 0, 0, 0, 1));

    let cases = vec![
        InvalidValueBatchCase {
            label: "upserts block index is outside the chunk",
            error: ProtocolError::InvalidRange,
            needed: ITEM_DROP_UPSERTS_WIRE.len(),
            encoders: {
                let record = above_block_index.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "upserts count is above the stack limit",
            error: ProtocolError::InvalidRange,
            needed: ITEM_DROP_UPSERTS_WIRE.len(),
            encoders: {
                let record = over_count.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "upserts carry a non-canonical empty stack",
            error: ProtocolError::InvalidRange,
            needed: ITEM_DROP_UPSERTS_WIRE.len(),
            encoders: {
                let record = non_canonical_empty.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "upserts carry a duplicate identity",
            error: ProtocolError::InvalidRange,
            needed: ITEM_DROP_UPSERTS_WIRE.len(),
            encoders: {
                let record = duplicate.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "upserts are descending",
            error: ProtocolError::InvalidRange,
            needed: ITEM_DROP_UPSERTS_WIRE.len(),
            encoders: {
                let record = reversed.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "upserts batch is empty",
            error: ProtocolError::InvalidRange,
            needed: ITEM_DROP_UPSERTS_WIRE.len(),
            encoders: {
                let record = empty_upserts.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "removes batch is empty",
            error: ProtocolError::InvalidRange,
            needed: ITEM_DROP_REMOVES_WIRE.len(),
            encoders: {
                let record = empty_removes.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "removes carry a duplicate identity",
            error: ProtocolError::InvalidRange,
            needed: 8 + 1 + 2 * DROP_ID_WIRE_BYTES,
            encoders: {
                let record = duplicate_removes.clone();
                vec![EncodeInto::new(move |dst: &mut [u8]| {
                    record.encode_into(dst)
                })]
            },
        },
        InvalidValueBatchCase {
            label: "removes are descending",
            error: ProtocolError::InvalidRange,
            needed: 8 + 1 + 2 * DROP_ID_WIRE_BYTES,
            encoders: {
                let record = reversed_removes.clone();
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

    assert_eq!(above_block_index.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(over_count.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(
        non_canonical_empty.encode(),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(duplicate.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(reversed.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(empty_upserts.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(empty_removes.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(duplicate_removes.encode(), Err(ProtocolError::InvalidRange));
    assert_eq!(reversed_removes.encode(), Err(ProtocolError::InvalidRange));
}

#[test]
fn item_drops_mutated_public_fields_are_never_published() {
    let mut above = canonical_upserts();
    above.drops[0].block_index = MAX_CHUNK_BLOCK_INDEX;
    assert_eq!(above.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(above.encoded_len(), Err(ProtocolError::InvalidRange));
    assert_eq!(above.encode(), Err(ProtocolError::InvalidRange));

    let mut empty = canonical_upserts();
    empty.drops.clear();
    assert_eq!(empty.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(empty.encoded_len(), Err(ProtocolError::InvalidRange));
    assert_eq!(empty.encode(), Err(ProtocolError::InvalidRange));

    let mut duplicate = canonical_removes();
    duplicate.ids.push(duplicate.ids[0]);
    assert_eq!(duplicate.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(duplicate.encoded_len(), Err(ProtocolError::InvalidRange));
    assert_eq!(duplicate.encode(), Err(ProtocolError::InvalidRange));

    let mut reversed = canonical_removes();
    reversed.ids.insert(0, drop_id(256, 0, 0, 0, 1));
    assert_eq!(reversed.validate(), Err(ProtocolError::InvalidRange));
    assert_eq!(reversed.encoded_len(), Err(ProtocolError::InvalidRange));
    assert_eq!(reversed.encode(), Err(ProtocolError::InvalidRange));
}

#[test]
fn item_drops_decode_rejects_every_proper_truncation() {
    for cut in 0..ITEM_DROP_UPSERTS_WIRE.len() {
        let error = ItemDropUpserts::decode(&ITEM_DROP_UPSERTS_WIRE[..cut])
            .err()
            .unwrap_or_else(|| panic!("upserts: truncation at {cut} bytes decoded"));
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "upserts: truncation at {cut} bytes reports {error:?}"
        );
    }
    for cut in 0..ITEM_DROP_REMOVES_WIRE.len() {
        let error = ItemDropRemoves::decode(&ITEM_DROP_REMOVES_WIRE[..cut])
            .err()
            .unwrap_or_else(|| panic!("removes: truncation at {cut} bytes decoded"));
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "removes: truncation at {cut} bytes reports {error:?}"
        );
    }
    let full = full_removes().encode().expect("encode the full batch");
    for cut in 0..=9 {
        let error = ItemDropRemoves::decode(&full[..cut])
            .err()
            .unwrap_or_else(|| panic!("full batch: truncation at {cut} bytes decoded"));
        assert_eq!(
            error,
            ProtocolError::Truncated,
            "full batch: truncation at {cut} bytes reports {error:?}"
        );
    }
    for record in 1..=MAX_ITEM_DROP_BATCH as usize {
        for offset in [
            record * DROP_ID_WIRE_BYTES - 1,
            record * DROP_ID_WIRE_BYTES / 2,
        ] {
            let cut = 9 + offset;
            let error = ItemDropRemoves::decode(&full[..cut])
                .err()
                .unwrap_or_else(|| panic!("full batch: truncation at {cut} bytes decoded"));
            assert_eq!(
                error,
                ProtocolError::Truncated,
                "full batch: truncation at {cut} bytes reports {error:?}"
            );
        }
    }
}

#[test]
fn item_drops_decode_rejects_one_trailing_byte() {
    let mut upserts = ITEM_DROP_UPSERTS_WIRE.to_vec();
    upserts.push(0x00);
    assert_eq!(
        ItemDropUpserts::decode(&upserts),
        Err(ProtocolError::TrailingBytes)
    );
    let mut removes = ITEM_DROP_REMOVES_WIRE.to_vec();
    removes.push(0x00);
    assert_eq!(
        ItemDropRemoves::decode(&removes),
        Err(ProtocolError::TrailingBytes)
    );
    let mut ordered_pair = ITEM_DROP_ORDERED_PAIR_WIRE.to_vec();
    ordered_pair.push(0x00);
    assert_eq!(
        ItemDropRemoves::decode(&ordered_pair),
        Err(ProtocolError::TrailingBytes)
    );
    let mut full = full_removes().encode().expect("encode the full batch");
    full.push(0x00);
    assert_eq!(
        ItemDropRemoves::decode(&full),
        Err(ProtocolError::TrailingBytes)
    );
}

#[test]
fn item_drops_encode_into_leaves_a_short_destination_unchanged() {
    let cases = vec![
        ShortDestinationCase {
            label: "item drop upserts",
            length: ITEM_DROP_UPSERTS_WIRE.len(),
            encode_into: EncodeInto::new(|dst: &mut [u8]| canonical_upserts().encode_into(dst)),
        },
        ShortDestinationCase {
            label: "item drop upserts at the ceiling",
            length: 8 + 1 + MAX_ITEM_DROP_BATCH as usize * ITEM_DROP_WIRE_BYTES,
            encode_into: EncodeInto::new(|dst: &mut [u8]| full_upserts().encode_into(dst)),
        },
        ShortDestinationCase {
            label: "item drop removes",
            length: ITEM_DROP_REMOVES_WIRE.len(),
            encode_into: EncodeInto::new(|dst: &mut [u8]| canonical_removes().encode_into(dst)),
        },
        ShortDestinationCase {
            label: "item drop removes at the ceiling",
            length: 8 + 1 + MAX_ITEM_DROP_BATCH as usize * DROP_ID_WIRE_BYTES,
            encode_into: EncodeInto::new(|dst: &mut [u8]| full_removes().encode_into(dst)),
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
fn item_drops_packet_ids_are_pinned() {
    assert_eq!(ItemDropUpserts::PACKET_ID, 11);
    assert_eq!(ItemDropRemoves::PACKET_ID, 12);
}
