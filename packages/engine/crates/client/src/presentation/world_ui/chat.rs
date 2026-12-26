use domain::Event;

use crate::contracts::{ClientError, FamilyOperation, ObservationKey, RecordHeader};
use crate::presentation::frame::WorldUiRecord;
use crate::presentation::{
    OrderedRecord, ProjectionOrder, ProjectionView, StableRecordKey, WorldTopic, WorldUiView,
};

const CHAT_RING_CAPACITY: usize = 32;

fn stable_key(observation: ObservationKey) -> StableRecordKey {
    StableRecordKey::World {
        topic: WorldTopic::Chat,
        identity: Some(observation),
    }
}

fn header(
    view: &ProjectionView<'_>,
    source_tick: Option<u64>,
) -> Result<RecordHeader, ClientError> {
    RecordHeader::try_new(
        view.frame_epoch(),
        view.frame_revision(),
        source_tick,
        FamilyOperation::Upsert,
    )
}

/// Projects the chat records of one immutable view, in actual source order:
/// observation key first, then the packet record ordinal.
pub fn project_chat(
    view: &ProjectionView<'_>,
) -> Result<Vec<OrderedRecord<WorldUiRecord>>, ClientError> {
    let mut records: Vec<OrderedRecord<WorldUiRecord>> = Vec::new();
    let mut last_accepted_id: Option<u64> = None;
    for observation in view.observations() {
        let key = *observation.key();
        if key.epoch() != view.frame_epoch() {
            return Err(ClientError::StaleEpoch);
        }
        let event =
            Event::try_from(observation.packet().clone()).map_err(|_| ClientError::InvalidInput)?;
        let fact = match event {
            Event::Chat(fact) => fact,
            _ => continue,
        };
        if let Some(last) = last_accepted_id
            && fact.event_id() <= last
        {
            continue;
        }
        last_accepted_id = Some(fact.event_id());
        let record = WorldUiRecord::try_new(
            header(view, observation.source_tick())?,
            WorldUiView::Chat(fact),
        )?;
        records.push(OrderedRecord::try_new(
            ProjectionOrder::Confirmed {
                observation: key,
                record_ordinal: 0,
            },
            stable_key(key),
            record,
        )?);
    }
    if records.len() > CHAT_RING_CAPACITY {
        records.drain(..records.len() - CHAT_RING_CAPACITY);
    }
    Ok(records)
}
