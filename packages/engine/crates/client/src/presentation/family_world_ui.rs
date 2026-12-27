use crate::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, FAMILY_WORLD_UI, FamilyOperation, SessionEpoch,
};
use crate::presentation::assembly::validate_family_budget;
use crate::presentation::frame::{FamilyRecords, WorldUiRecord};
use crate::presentation::{
    OrderedRecord, ProjectionOrder, StableRecordKey, WorldTopic, WorldUiView,
};

/// Assembles the five checked per-topic provider vectors into the complete
/// world UI family record vector, in retained source order.
pub fn assemble_world_ui(
    epoch: SessionEpoch,
    revision: ConfirmedRevision,
    parts: [Vec<OrderedRecord<WorldUiRecord>>; 5],
    limits: &ClientLimits,
) -> Result<Vec<WorldUiRecord>, ClientError> {
    let mut merged: Vec<OrderedRecord<WorldUiRecord>> = parts.into_iter().flatten().collect();

    let mut slots: Vec<(ProjectionOrder, StableRecordKey)> = Vec::with_capacity(merged.len());
    for entry in &merged {
        let record = entry.record();
        let topic = match record.view() {
            WorldUiView::Environment(_) => WorldTopic::Environment,
            WorldUiView::Survival(_) => WorldTopic::Survival,
            WorldUiView::Chat(_) => WorldTopic::Chat,
            WorldUiView::Task(_) => WorldTopic::Task,
            WorldUiView::Prompt(_) => WorldTopic::Prompt,
        };
        let identity = match (topic, entry.order()) {
            (
                WorldTopic::Chat | WorldTopic::Task,
                ProjectionOrder::Confirmed { observation, .. },
            ) => Some(*observation),
            (WorldTopic::Chat | WorldTopic::Task, ProjectionOrder::AfterConfirmed { .. }) => {
                return Err(ClientError::InvalidInput);
            }
            _ => None,
        };
        let derived = StableRecordKey::World { topic, identity };
        if *entry.stable_key() != derived {
            return Err(ClientError::InvalidInput);
        }
        if record.header().operation() != FamilyOperation::Upsert {
            return Err(ClientError::InvalidInput);
        }

        match entry.order() {
            ProjectionOrder::Confirmed { observation, .. } => {
                if observation.epoch() != epoch {
                    return Err(ClientError::StaleEpoch);
                }
            }
            ProjectionOrder::AfterConfirmed {
                epoch: order_epoch, ..
            } => {
                if *order_epoch != epoch {
                    return Err(ClientError::StaleEpoch);
                }
            }
        }
        if record.header().epoch() != epoch {
            return Err(ClientError::StaleEpoch);
        }
        if record.header().revision() != revision {
            return Err(ClientError::InvalidInput);
        }
        slots.push((*entry.order(), *entry.stable_key()));
    }

    slots.sort();
    for pair in slots.windows(2) {
        if pair[0] == pair[1] {
            return Err(ClientError::InvalidInput);
        }
    }

    merged.sort_by(|left, right| {
        left.order()
            .cmp(right.order())
            .then_with(|| left.stable_key().cmp(right.stable_key()))
    });

    validate_family_budget(
        epoch,
        revision,
        FAMILY_WORLD_UI,
        merged.len(),
        limits,
        || {
            merged
                .into_iter()
                .map(|entry| entry.into_record())
                .collect()
        },
        |records| FamilyRecords::WorldUi(records.to_vec()),
    )
}
