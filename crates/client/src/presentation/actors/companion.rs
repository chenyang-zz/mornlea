use domain::{Dimension, Event};

use crate::contracts::{ClientError, FamilyOperation, RecordHeader};
use crate::presentation::frame::{ActorDetail, ActorDimension, ActorId, ActorKind, ActorRecord};
use crate::presentation::{
    AcceptedObservation, BoundedText, OrderedRecord, ProjectionOrder, ProjectionView,
    StableRecordKey, TextKind,
};

fn widened(components: [f32; 3]) -> [f64; 3] {
    [
        f64::from(components[0]),
        f64::from(components[1]),
        f64::from(components[2]),
    ]
}

fn stable_key(id: domain::CompanionId, dimension: Dimension) -> StableRecordKey {
    StableRecordKey::Actor {
        kind: ActorKind::Companion,
        dimension: ActorDimension::Known(dimension),
        id: ActorId::Companion(id),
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
    id: domain::CompanionId,
) -> Result<Dimension, ClientError> {
    let wanted = ActorId::Companion(id);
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

/// Projects the companion records of one immutable view, in actual source
/// order: observation key first, then the packet record ordinal.
pub fn project_companion(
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
                protocol::ServerPacket::CompanionSpawn(_)
                    | protocol::ServerPacket::CompanionStates(_)
                    | protocol::ServerPacket::CompanionDespawn(_)
            )
        })?
        else {
            continue;
        };
        match &event {
            Event::CompanionSpawn(spawn) => {
                let record = ActorRecord::try_new(
                    header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                    ActorKind::Companion,
                    ActorId::Companion(spawn.id()),
                    ActorDimension::Known(spawn.dimension()),
                    Some(widened(spawn.position().get())),
                    Some(f64::from(spawn.look().yaw())),
                    Some(f64::from(spawn.look().pitch())),
                    None,
                    Some(ActorDetail::Companion {
                        name: Some(BoundedText::try_new(
                            spawn.name().as_str().to_owned(),
                            TextKind::Name,
                        )?),
                        reset: None,
                    }),
                )?;
                records.push(OrderedRecord::try_new(
                    ProjectionOrder::Confirmed {
                        observation: key,
                        record_ordinal: 0,
                    },
                    stable_key(spawn.id(), spawn.dimension()),
                    record,
                )?);
            }
            Event::CompanionStates(states) => {
                for (ordinal, state) in states.states().iter().enumerate() {
                    let record_ordinal =
                        u32::try_from(ordinal).map_err(|_| ClientError::Capacity)?;
                    let record = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::Companion,
                        ActorId::Companion(state.id()),
                        ActorDimension::Known(state.dimension()),
                        Some(widened(state.position().get())),
                        Some(f64::from(state.look().yaw())),
                        Some(f64::from(state.look().pitch())),
                        None,
                        Some(ActorDetail::Companion {
                            name: None,
                            reset: Some(state.reset()),
                        }),
                    )?;
                    records.push(OrderedRecord::try_new(
                        ProjectionOrder::Confirmed {
                            observation: key,
                            record_ordinal,
                        },
                        stable_key(state.id(), state.dimension()),
                        record,
                    )?);
                }
            }
            Event::CompanionDespawn(despawn) => {
                let dimension = resolved_dimension(observation, despawn.id())?;
                let record = ActorRecord::try_new(
                    header(view, observation.source_tick(), FamilyOperation::Remove)?,
                    ActorKind::Companion,
                    ActorId::Companion(despawn.id()),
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
                        record_ordinal: 0,
                    },
                    stable_key(despawn.id(), dimension),
                    record,
                )?);
            }
            _ => {}
        }
    }
    Ok(records)
}
