use std::collections::{BTreeMap, BTreeSet};

use domain::items::{
    ComponentValue, ITEM_STONE, ItemComponents, MAX_CUSTOM_COMPONENTS, MAX_CUSTOM_VALUE_BYTES,
    ResourceId,
};
use domain::{ChunkPos, DropId, Event, ItemDrop, ItemDropParts, ItemStack, RoutedEvent};
use protocol::{MAX_SMALL_PAYLOAD_BYTES, ServerPacket};

use super::{Observer, SessionView, Visibility, emit_drops};
use crate::contracts::SessionKey;

fn heavy_drop(index: u32) -> ItemDrop {
    let payload = vec![index as u8; MAX_CUSTOM_VALUE_BYTES].into_boxed_slice();
    let mut components = ItemComponents::default();
    for key_idx in 0..MAX_CUSTOM_COMPONENTS {
        let key = ResourceId::try_new(format!("mornlea:k{key_idx:02}")).expect("resource id");
        components = components.with_custom(key, ComponentValue::Bytes(payload.clone()));
    }
    let stack = ItemStack::try_new(ITEM_STONE, 1, 0)
        .expect("item stack")
        .with_components(components)
        .expect("valid components");
    ItemDrop::try_new(ItemDropParts {
        id: DropId::try_new(0, ChunkPos::new(0, 0), index as u8, 1).expect("drop id"),
        block_index: index,
        stack,
    })
    .expect("item drop")
}

#[test]
fn emit_drops_splits_component_bearing_drops_within_small_payload_limit() {
    let session = SessionKey::from_raw(1).expect("session");
    let drops: Vec<ItemDrop> = (0..32).map(heavy_drop).collect();
    let visibility = Visibility {
        remotes: BTreeMap::new(),
        companions: BTreeSet::new(),
        hostiles: BTreeSet::new(),
        passives: BTreeSet::new(),
        projectiles: BTreeSet::new(),
        falling_blocks: BTreeSet::new(),
        primed_tnts: BTreeSet::new(),
        drops: drops.iter().map(ItemDrop::id).collect(),
    };
    let observer = Observer {
        session,
        wanted: BTreeSet::new(),
        center: None,
        has_actor: true,
        trusted: false,
    };
    let mut views = vec![SessionView::default()];
    let mut events: Vec<RoutedEvent> = Vec::new();
    emit_drops(
        &mut views,
        &[observer],
        &[visibility],
        &drops,
        7,
        &mut events,
    );

    let mut batches = 0usize;
    let mut seen = Vec::new();
    for routed in events {
        let Event::ItemDropUpserts(batch) = routed.event().clone() else {
            continue;
        };
        batches += 1;
        seen.extend(batch.drops().iter().map(ItemDrop::id));
        let packet =
            ServerPacket::try_from(Event::ItemDropUpserts(batch)).expect("convert drop batch");
        let ServerPacket::ItemDropUpserts(upserts) = packet else {
            unreachable!();
        };
        let wire = upserts.encode().expect("encode drop batch");
        assert!(wire.len() <= MAX_SMALL_PAYLOAD_BYTES);
    }

    assert!(batches > 1, "expected multiple batches, got {batches}");
    assert_eq!(seen.len(), drops.len());
    assert!(seen.windows(2).all(|pair| pair[0] < pair[1]));
    let expected: Vec<DropId> = drops.iter().map(ItemDrop::id).collect();
    assert_eq!(seen, expected);
}
