use domain::{Dimension, Event, FallingBlockId};

use crate::contracts::{ClientError, FamilyOperation, RecordHeader};
use crate::presentation::frame::{ActorDetail, ActorDimension, ActorId, ActorKind, ActorRecord};
use crate::presentation::{
    AcceptedObservation, OrderedRecord, ProjectionOrder, ProjectionView, StableRecordKey,
};

fn widened(components: [f32; 3]) -> [f64; 3] {
    [
        f64::from(components[0]),
        f64::from(components[1]),
        f64::from(components[2]),
    ]
}

fn stable_key(id: FallingBlockId, dimension: Dimension) -> StableRecordKey {
    StableRecordKey::Actor {
        kind: ActorKind::FallingBlock,
        dimension: ActorDimension::Known(dimension),
        id: ActorId::FallingBlock(id),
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

fn resolved_dimension(
    observation: &AcceptedObservation,
    id: FallingBlockId,
) -> Result<Dimension, ClientError> {
    let wanted = ActorId::FallingBlock(id);
    let mut matches = observation
        .resolved()
        .iter()
        .filter(|resolved| *resolved.id() == wanted);
    let dimension = matches.next().ok_or(ClientError::InvalidInput)?.dimension();
    if matches.next().is_some() {
        return Err(ClientError::InvalidInput);
    }
    Ok(dimension)
}

fn ordinal(index: usize) -> Result<u32, ClientError> {
    u32::try_from(index).map_err(|_| ClientError::Capacity)
}

/// Projects the falling block records of one immutable view, in actual source
/// order: observation key first, then the packet record ordinal.
pub fn project_falling_block(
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
                protocol::ServerPacket::FallingBlockSpawn(_)
                    | protocol::ServerPacket::FallingBlockState(_)
                    | protocol::ServerPacket::FallingBlockDespawn(_)
            )
        })?
        else {
            continue;
        };
        match &event {
            Event::FallingBlockSpawn(spawn) => {
                for (index, record) in spawn.spawns().iter().enumerate() {
                    let record_ordinal = ordinal(index)?;
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::FallingBlock,
                        ActorId::FallingBlock(record.id()),
                        ActorDimension::Known(record.dimension()),
                        Some(widened(record.position().get())),
                        None,
                        None,
                        Some(widened(record.velocity().get())),
                        Some(ActorDetail::FallingBlock {
                            block_state: record.block_state(),
                        }),
                    )?;
                    records.push(OrderedRecord::try_new(
                        ProjectionOrder::Confirmed {
                            observation: key,
                            record_ordinal,
                        },
                        stable_key(record.id(), record.dimension()),
                        entry,
                    )?);
                }
            }
            Event::FallingBlockState(states) => {
                for (index, record) in states.states().iter().enumerate() {
                    if !observation.actor_record_is_current(index) {
                        continue;
                    }
                    let record_ordinal = ordinal(index)?;
                    let dimension = resolved_dimension(observation, record.id())?;
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::FallingBlock,
                        ActorId::FallingBlock(record.id()),
                        ActorDimension::Known(dimension),
                        Some(widened(record.position().get())),
                        None,
                        None,
                        Some(widened(record.velocity().get())),
                        None,
                    )?;
                    records.push(OrderedRecord::try_new(
                        ProjectionOrder::Confirmed {
                            observation: key,
                            record_ordinal,
                        },
                        stable_key(record.id(), dimension),
                        entry,
                    )?);
                }
            }
            Event::FallingBlockDespawn(despawn) => {
                for (index, id) in despawn.ids().iter().enumerate() {
                    let record_ordinal = ordinal(index)?;
                    let dimension = resolved_dimension(observation, *id)?;
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Remove)?,
                        ActorKind::FallingBlock,
                        ActorId::FallingBlock(*id),
                        ActorDimension::Known(dimension),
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
                        stable_key(*id, dimension),
                        entry,
                    )?);
                }
            }
            _ => {}
        }
    }
    Ok(records)
}
