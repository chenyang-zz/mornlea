use domain::Event;

use crate::contracts::{ClientError, FamilyOperation, RecordHeader};
use crate::input::CraftingViewToken;
use crate::presentation::frame::InventoryUiRecord;
use crate::presentation::{
    InventoryTopic, InventoryUiView, OrderedRecord, ProjectionOrder, ProjectionView,
    StableRecordKey, UiOutcome,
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

/// Projects the crafting records of one immutable view, in actual source
/// order: observation key first, then the packet record ordinal.
pub fn project_crafting(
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
                protocol::ServerPacket::CraftingState(_)
                    | protocol::ServerPacket::CommandRejected(_)
            )
        })?
        else {
            continue;
        };
        match &event {
            Event::CraftingState(state) => {
                let crafting_token = CraftingViewToken::try_new(
                    view.frame_epoch(),
                    key.confirmed_revision(),
                    state.size(),
                )?;
                let record = InventoryUiRecord::try_new(
                    header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                    InventoryUiView::Crafting(state.clone()),
                    None,
                    None,
                )?
                .with_crafting_token(crafting_token);
                records.push(OrderedRecord::try_new(
                    ProjectionOrder::Confirmed {
                        observation: key,
                        record_ordinal: 0,
                    },
                    StableRecordKey::Inventory {
                        topic: InventoryTopic::Crafting,
                        identity: None,
                    },
                    record,
                )?);
            }
            Event::CommandRejected(rejection) => {
                let record = InventoryUiRecord::try_new(
                    header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                    InventoryUiView::Rejected(rejection.clone()),
                    None,
                    Some(UiOutcome::Rejected {
                        sequence: rejection.sequence(),
                        reason: rejection.reason(),
                    }),
                )?;
                records.push(OrderedRecord::try_new(
                    ProjectionOrder::Confirmed {
                        observation: key,
                        record_ordinal: 0,
                    },
                    StableRecordKey::Inventory {
                        topic: InventoryTopic::Rejected,
                        identity: None,
                    },
                    record,
                )?);
            }
            _ => {}
        }
    }
    Ok(records)
}
