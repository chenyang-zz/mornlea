use domain::{DropId, Event};

use crate::contracts::{ClientError, FamilyOperation, RecordHeader};
use crate::presentation::frame::{ActorDetail, ActorDimension, ActorId, ActorKind, ActorRecord};
use crate::presentation::geometry::drop_position;
use crate::presentation::{OrderedRecord, ProjectionOrder, ProjectionView, StableRecordKey};

fn stable_key(id: DropId) -> StableRecordKey {
    StableRecordKey::Actor {
        kind: ActorKind::Drop,
        dimension: ActorDimension::DropRaw(id.dimension()),
        id: ActorId::Drop(id),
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

fn ordinal(index: usize) -> Result<u32, ClientError> {
    u32::try_from(index).map_err(|_| ClientError::Capacity)
}

/// Projects the drop records of one immutable view, in actual source order:
/// observation key first, then the packet record ordinal.
pub fn project_drop(
    view: &ProjectionView<'_>,
) -> Result<Vec<OrderedRecord<ActorRecord>>, ClientError> {
    let mut records: Vec<OrderedRecord<ActorRecord>> = Vec::new();
    for observation in view.observations() {
        let key = *observation.key();
        if key.epoch() != view.frame_epoch() {
            return Err(ClientError::StaleEpoch);
        }
        let Some(event) = observation.event_if(|packet| {
            matches!(
                packet,
                protocol::ServerPacket::ItemDropUpserts(_)
                    | protocol::ServerPacket::ItemDropRemoves(_)
            )
        })?
        else {
            continue;
        };
        match &event {
            Event::ItemDropUpserts(upserts) => {
                for (index, drop) in upserts.drops().iter().enumerate() {
                    let record_ordinal = ordinal(index)?;
                    let id = drop.id();
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::Drop,
                        ActorId::Drop(id),
                        ActorDimension::DropRaw(id.dimension()),
                        Some(drop_position(id, drop.block_index())?),
                        None,
                        None,
                        None,
                        Some(ActorDetail::Drop {
                            block_index: drop.block_index(),
                            stack: drop.stack(),
                        }),
                    )?;
                    records.push(OrderedRecord::try_new(
                        ProjectionOrder::Confirmed {
                            observation: key,
                            record_ordinal,
                        },
                        stable_key(id),
                        entry,
                    )?);
                }
            }
            Event::ItemDropRemoves(removes) => {
                for (index, id) in removes.ids().iter().enumerate() {
                    let record_ordinal = ordinal(index)?;
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Remove)?,
                        ActorKind::Drop,
                        ActorId::Drop(*id),
                        ActorDimension::DropRaw(id.dimension()),
                        None,
                        None,
                        None,
                        None,
                        None,
                    )?;
                    records.push(OrderedRecord::try_new(
                        ProjectionOrder::Confirmed {
                            observation: key,
                            record_ordinal,
                        },
                        stable_key(*id),
                        entry,
                    )?);
                }
            }
            _ => {}
        }
    }
    Ok(records)
}
