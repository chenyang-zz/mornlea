use domain::Event;

use crate::contracts::{ClientError, FamilyOperation, RecordHeader};
use crate::input::ContainerToken;
use crate::presentation::frame::InventoryUiRecord;
use crate::presentation::{
    InventoryTopic, InventoryUiView, OrderedRecord, ProjectionOrder, ProjectionView,
    StableRecordKey,
};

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

/// Projects the container records of one immutable view, in actual source
/// order: observation key first, then the packet record ordinal.
pub fn project_container(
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
                protocol::ServerPacket::ChestState(_) | protocol::ServerPacket::ContainerClosed(_)
            )
        })?
        else {
            continue;
        };
        match &event {
            Event::ChestState(state) => {
                let reference = state.container();
                let token = ContainerToken::try_new(
                    view.frame_epoch(),
                    reference,
                    key.confirmed_revision(),
                )?;
                let record = InventoryUiRecord::try_new(
                    header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                    InventoryUiView::Chest(state.clone()),
                    Some(token),
                    None,
                )?;
                records.push(OrderedRecord::try_new(
                    ProjectionOrder::Confirmed {
                        observation: key,
                        record_ordinal: 0,
                    },
                    StableRecordKey::Inventory {
                        topic: InventoryTopic::Chest,
                        identity: Some(reference),
                    },
                    record,
                )?);
            }
            Event::ContainerClosed(closed) => {
                let reference = closed.container();
                let record = InventoryUiRecord::try_new(
                    header(view, observation.source_tick(), FamilyOperation::Remove)?,
                    InventoryUiView::Closed(reference),
                    None,
                    None,
                )?;
                records.push(OrderedRecord::try_new(
                    ProjectionOrder::Confirmed {
                        observation: key,
                        record_ordinal: 0,
                    },
                    StableRecordKey::Inventory {
                        topic: InventoryTopic::Closed,
                        identity: Some(reference),
                    },
                    record,
                )?);
            }
            _ => {}
        }
    }
    Ok(records)
}
