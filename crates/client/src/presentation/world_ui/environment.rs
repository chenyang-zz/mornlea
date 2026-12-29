use domain::Event;

use crate::contracts::{ClientError, FamilyOperation, RecordHeader};
use crate::presentation::frame::WorldUiRecord;
use crate::presentation::{
    EnvironmentView, OrderedRecord, ProjectionOrder, ProjectionView, StableRecordKey, WorldTopic,
    WorldUiView,
};

fn stable_key() -> StableRecordKey {
    StableRecordKey::World {
        topic: WorldTopic::Environment,
        identity: None,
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

/// Projects the environment records of one immutable view, in actual source
/// order: observation key first, then the packet record ordinal.
pub fn project_environment(
    view: &ProjectionView<'_>,
) -> Result<Vec<OrderedRecord<WorldUiRecord>>, ClientError> {
    let mut records: Vec<OrderedRecord<WorldUiRecord>> = Vec::new();
    for observation in view.observations() {
        let key = *observation.key();
        if key.epoch() != view.frame_epoch() {
            return Err(ClientError::StaleEpoch);
        }
        let event =
            Event::try_from(observation.packet().clone()).map_err(|_| ClientError::InvalidInput)?;
        if let Event::PlayerState(state) = event {
            let record = WorldUiRecord::try_new(
                header(view, observation.source_tick())?,
                WorldUiView::Environment(EnvironmentView::new(state.dimension(), state.world())),
            )?;
            records.push(OrderedRecord::try_new(
                ProjectionOrder::Confirmed {
                    observation: key,
                    record_ordinal: 0,
                },
                stable_key(),
                record,
            )?);
        }
    }
    Ok(records)
}
