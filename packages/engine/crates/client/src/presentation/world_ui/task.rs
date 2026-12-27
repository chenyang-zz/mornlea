use domain::{ChatBody, Event};

use crate::contracts::{ClientError, FamilyOperation, ObservationKey, RecordHeader};
use crate::presentation::frame::WorldUiRecord;
use crate::presentation::{
    OrderedRecord, ProjectionOrder, ProjectionView, StableRecordKey, TaskView, WorldTopic,
    WorldUiView,
};

fn stable_key(key: ObservationKey) -> StableRecordKey {
    StableRecordKey::World {
        topic: WorldTopic::Task,
        identity: Some(key),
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

/// Projects the task records of one immutable view, in actual source order:
/// observation key first, then the packet record ordinal.
pub fn project_task(
    view: &ProjectionView<'_>,
) -> Result<Vec<OrderedRecord<WorldUiRecord>>, ClientError> {
    let mut records: Vec<OrderedRecord<WorldUiRecord>> = Vec::new();
    let mut seen: Vec<ObservationKey> = Vec::new();
    for observation in view.observations() {
        let key = *observation.key();
        if key.epoch() != view.frame_epoch() {
            return Err(ClientError::StaleEpoch);
        }
        let event =
            Event::try_from(observation.packet().clone()).map_err(|_| ClientError::InvalidInput)?;
        let Event::Chat(event) = event else {
            continue;
        };
        let ChatBody::Task {
            companion,
            command,
            state,
        } = event.body()
        else {
            continue;
        };
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let task = TaskView::try_new(key, companion.clone(), command.clone(), *state)?;
        let record = WorldUiRecord::try_new(
            header(view, observation.source_tick())?,
            WorldUiView::Task(task),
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
    Ok(records)
}
