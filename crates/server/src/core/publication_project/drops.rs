use super::*;

pub(super) fn emit_drops(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    drops: &[ItemDrop],
    tick: u64,
    events: &mut Vec<RoutedEvent>,
) {
    for ((observer, view), visibility) in
        observers.iter().zip(view_list.iter_mut()).zip(visibilities)
    {
        let mut upserts = Vec::new();
        for drop in drops {
            if visibility.drops.contains(&drop.id())
                && view.visible_drops.get(&drop.id()) != Some(drop)
            {
                upserts.push(drop.clone());
            }
        }
        upserts.sort_by_key(|drop| drop.id());
        let removes: Vec<domain::DropId> = view
            .visible_drops
            .keys()
            .filter(|id| !visibility.drops.contains(id))
            .copied()
            .collect();
        for group in removes.chunks(DROP_BATCH_CAP) {
            if let Ok(batch) = ItemDropRemoves::try_new(ItemDropRemovesParts {
                server_tick: tick,
                ids: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::ItemDropRemoves(batch),
                ));
            }
        }
        let mut batch = Vec::new();
        let mut records_bytes = 0usize;
        for drop in upserts {
            let Ok(record_bytes) = protocol::ItemDropUpserts::record_wire_len(&drop.stack()) else {
                continue;
            };
            let next_count = batch.len() + 1;
            let next_total = protocol::ItemDropUpserts::batch_header_wire_len(next_count)
                .saturating_add(records_bytes)
                .saturating_add(record_bytes);
            if !batch.is_empty()
                && (next_count > DROP_BATCH_CAP || next_total > protocol::MAX_SMALL_PAYLOAD_BYTES)
            {
                flush_drop_batch(observer.session, tick, &mut batch, events);
                records_bytes = 0;
            }
            if protocol::ItemDropUpserts::batch_header_wire_len(1).saturating_add(record_bytes)
                <= protocol::MAX_SMALL_PAYLOAD_BYTES
            {
                batch.push(drop);
                records_bytes = records_bytes.saturating_add(record_bytes);
            }
        }
        if !batch.is_empty() {
            flush_drop_batch(observer.session, tick, &mut batch, events);
        }
    }
}

fn flush_drop_batch(
    session: SessionKey,
    tick: u64,
    batch: &mut Vec<ItemDrop>,
    events: &mut Vec<RoutedEvent>,
) {
    let drained = std::mem::take(batch).into_boxed_slice();
    if let Ok(upserts) = ItemDropUpserts::try_new(ItemDropUpsertsParts {
        server_tick: tick,
        drops: drained,
    }) {
        events.push(RoutedEvent::new(
            EventRecipient::Session(session.get()),
            Event::ItemDropUpserts(upserts),
        ));
    }
}
