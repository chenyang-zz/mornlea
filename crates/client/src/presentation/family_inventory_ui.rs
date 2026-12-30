use crate::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, FAMILY_INVENTORY_UI, FamilyOperation,
    SessionEpoch,
};
use crate::presentation::assembly::validate_family_budget;
use crate::presentation::frame::{FamilyRecords, InventoryUiRecord};
use crate::presentation::{
    InventoryTopic, InventoryUiView, OrderedRecord, ProjectionOrder, StableRecordKey, UiOutcome,
};

/// Assembles the four checked per-topic provider vectors into the complete
/// inventory UI family record vector, in retained source order.
pub fn assemble_inventory_ui(
    epoch: SessionEpoch,
    revision: ConfirmedRevision,
    parts: [Vec<OrderedRecord<InventoryUiRecord>>; 4],
    limits: &ClientLimits,
) -> Result<Vec<InventoryUiRecord>, ClientError> {
    let mut merged: Vec<OrderedRecord<InventoryUiRecord>> = parts.into_iter().flatten().collect();

    let mut slots: Vec<(ProjectionOrder, StableRecordKey)> = Vec::with_capacity(merged.len());
    for entry in &merged {
        let record = entry.record();
        let (topic, identity, operation, attributed, outcome) = match record.view() {
            InventoryUiView::Inventory(_) => (
                InventoryTopic::Inventory,
                None,
                FamilyOperation::Upsert,
                None,
                None,
            ),
            InventoryUiView::Crafting(_) => (
                InventoryTopic::Crafting,
                None,
                FamilyOperation::Upsert,
                None,
                None,
            ),
            InventoryUiView::Furnace(state) => (
                InventoryTopic::Furnace,
                Some(state.container()),
                FamilyOperation::Upsert,
                Some(state.container()),
                None,
            ),
            InventoryUiView::Chest(state) => (
                InventoryTopic::Chest,
                Some(state.container()),
                FamilyOperation::Upsert,
                Some(state.container()),
                None,
            ),
            InventoryUiView::Closed(reference) => (
                InventoryTopic::Closed,
                Some(*reference),
                FamilyOperation::Remove,
                None,
                None,
            ),
            InventoryUiView::Rejected(rejection) => (
                InventoryTopic::Rejected,
                None,
                FamilyOperation::Upsert,
                None,
                Some(UiOutcome::Rejected {
                    sequence: rejection.sequence(),
                    reason: rejection.reason(),
                }),
            ),
            InventoryUiView::Cooldown(cooldown) => (
                InventoryTopic::Cooldown,
                None,
                if cooldown.duration_ticks() > 0 {
                    FamilyOperation::Upsert
                } else {
                    FamilyOperation::Remove
                },
                None,
                None,
            ),
        };
        let derived = StableRecordKey::Inventory { topic, identity };
        if *entry.stable_key() != derived {
            return Err(ClientError::InvalidInput);
        }
        if record.header().operation() != operation {
            return Err(ClientError::InvalidInput);
        }
        if record.outcome() != outcome.as_ref() {
            return Err(ClientError::InvalidInput);
        }

        let source_revision = match entry.order() {
            ProjectionOrder::Confirmed { observation, .. } => {
                if observation.epoch() != epoch {
                    return Err(ClientError::StaleEpoch);
                }
                observation.confirmed_revision()
            }
            ProjectionOrder::AfterConfirmed {
                epoch: order_epoch,
                revision: sampled,
                ..
            } => {
                if *order_epoch != epoch {
                    return Err(ClientError::StaleEpoch);
                }
                *sampled
            }
        };

        match attributed {
            Some(reference) => {
                let token = record.token().ok_or(ClientError::InvalidInput)?;
                if token.epoch() != epoch {
                    return Err(ClientError::StaleEpoch);
                }
                if token.reference() != reference {
                    return Err(ClientError::InvalidInput);
                }
                if token.confirmed_revision() != source_revision {
                    return Err(ClientError::InvalidInput);
                }
            }
            None => {
                if record.token().is_some() {
                    return Err(ClientError::InvalidInput);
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
        FAMILY_INVENTORY_UI,
        merged.len(),
        limits,
        || {
            merged
                .into_iter()
                .map(|entry| entry.into_record())
                .collect()
        },
        |records| FamilyRecords::InventoryUi(records.to_vec()),
    )
}
