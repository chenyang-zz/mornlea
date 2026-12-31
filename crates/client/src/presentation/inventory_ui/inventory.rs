use domain::Event;

use crate::contracts::{ClientError, FamilyOperation, RecordHeader};
use crate::presentation::frame::InventoryUiRecord;
use crate::presentation::{
    InventoryTopic, InventoryUiView, OrderedRecord, ProjectionOrder, ProjectionView,
    StableRecordKey,
};

fn stable_key(topic: InventoryTopic) -> StableRecordKey {
    StableRecordKey::Inventory {
        topic,
        identity: None,
    }
}

fn header(
    view: &ProjectionView<'_>,
    source_tick: Option<u64>,
    operation: FamilyOperation,
) -> Result<RecordHeader, ClientError> {
    RecordHeader::try_new(
        view.frame_epoch(),
        view.frame_revision(),
        source_tick,
        operation,
    )
}

/// Projects personal-inventory and item-cooldown records in source order:
/// observation key first, then the packet record ordinal.
pub fn project_inventory(
    view: &ProjectionView<'_>,
) -> Result<Vec<OrderedRecord<InventoryUiRecord>>, ClientError> {
    let mut records: Vec<OrderedRecord<InventoryUiRecord>> = Vec::new();
    for observation in view.observations() {
        let key = *observation.key();
        if key.epoch() != view.frame_epoch() {
            return Err(ClientError::StaleEpoch);
        }
        let Some(event) = observation.event_if(|packet| {
            matches!(
                packet,
                protocol::ServerPacket::InventoryState(_) | protocol::ServerPacket::ItemCooldown(_)
            )
        })?
        else {
            continue;
        };
        let (topic, operation, ui_view) = match event {
            Event::InventoryState(state) => (
                InventoryTopic::Inventory,
                FamilyOperation::Upsert,
                InventoryUiView::Inventory(state),
            ),
            Event::ItemCooldown(cooldown) => (
                InventoryTopic::Cooldown,
                if cooldown.duration_ticks() > 0 {
                    FamilyOperation::Upsert
                } else {
                    FamilyOperation::Remove
                },
                InventoryUiView::Cooldown(cooldown),
            ),
            _ => continue,
        };
        let record = InventoryUiRecord::try_new(
            header(view, observation.source_tick(), operation)?,
            ui_view,
            None,
            None,
        )?;
        records.push(OrderedRecord::try_new(
            ProjectionOrder::Confirmed {
                observation: key,
                record_ordinal: 0,
            },
            stable_key(topic),
            record,
        )?);
    }
    Ok(records)
}
