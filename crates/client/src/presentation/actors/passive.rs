use domain::{Dimension, Event, PassiveId, PassiveKind};

use protocol::{PASSIVE_KIND_CHICKEN, PASSIVE_KIND_COW};

use crate::contracts::{ClientError, FamilyOperation, RecordHeader};
use crate::presentation::frame::{ActorDetail, ActorDimension, ActorId, ActorKind, ActorRecord};
use crate::presentation::{
    AcceptedObservation, OrderedRecord, ProjectionOrder, ProjectionView, StableRecordKey,
};

fn archetype(kind: PassiveKind) -> u8 {
    match kind {
        PassiveKind::Cow => PASSIVE_KIND_COW,
        PassiveKind::Chicken => PASSIVE_KIND_CHICKEN,
    }
}

fn widened(components: [f32; 3]) -> [f64; 3] {
    [
        f64::from(components[0]),
        f64::from(components[1]),
        f64::from(components[2]),
    ]
}

fn stable_key(id: PassiveId, dimension: Dimension) -> StableRecordKey {
    StableRecordKey::Actor {
        kind: ActorKind::Passive,
        dimension: ActorDimension::Known(dimension),
        id: ActorId::Passive(id),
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
    id: PassiveId,
) -> Result<Dimension, ClientError> {
    let wanted = ActorId::Passive(id);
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

/// Projects the passive records of one immutable view, in actual source
/// order: observation key first, then the packet record ordinal.
pub fn project_passive(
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
                protocol::ServerPacket::PassiveSpawn(_)
                    | protocol::ServerPacket::PassiveState(_)
                    | protocol::ServerPacket::PassiveDespawn(_)
            )
        })?
        else {
            continue;
        };
        match &event {
            Event::PassiveSpawn(spawn) => {
                for (index, record) in spawn.spawns().iter().enumerate() {
                    let record_ordinal = ordinal(index)?;
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::Passive,
                        ActorId::Passive(record.id()),
                        ActorDimension::Known(record.dimension()),
                        Some(widened(record.position().get())),
                        Some(f64::from(record.yaw())),
                        None,
                        None,
                        Some(ActorDetail::Passive {
                            archetype: Some(archetype(record.kind())),
                            health: Some(record.health()),
                            despawn_reason: None,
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
            Event::PassiveState(states) => {
                for (index, record) in states.states().iter().enumerate() {
                    if !observation.actor_record_is_current(index) {
                        continue;
                    }
                    let record_ordinal = ordinal(index)?;
                    let dimension = resolved_dimension(observation, record.id())?;
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::Passive,
                        ActorId::Passive(record.id()),
                        ActorDimension::Known(dimension),
                        Some(widened(record.position().get())),
                        Some(f64::from(record.yaw())),
                        None,
                        Some(widened(record.velocity().get())),
                        Some(ActorDetail::Passive {
                            archetype: None,
                            health: Some(record.health()),
                            despawn_reason: None,
                        }),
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
            Event::PassiveDespawn(despawn) => {
                for (index, record) in despawn.despawns().iter().enumerate() {
                    let record_ordinal = ordinal(index)?;
                    let dimension = resolved_dimension(observation, record.id())?;
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Remove)?,
                        ActorKind::Passive,
                        ActorId::Passive(record.id()),
                        ActorDimension::Known(dimension),
                        None,
                        None,
                        None,
                        None,
                        Some(ActorDetail::Passive {
                            archetype: None,
                            health: None,
                            despawn_reason: Some(record.reason()),
                        }),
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
            _ => {}
        }
    }
    Ok(records)
}
