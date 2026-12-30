use domain::{Dimension, Event, HostileId, HostileKind};

use protocol::{HOSTILE_KIND_BONE_THROWER, HOSTILE_KIND_CREEPER, HOSTILE_KIND_NIGHTWALKER};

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

fn archetype(kind: HostileKind) -> u8 {
    match kind {
        HostileKind::Nightwalker => HOSTILE_KIND_NIGHTWALKER,
        HostileKind::BoneThrower => HOSTILE_KIND_BONE_THROWER,
        HostileKind::Creeper => HOSTILE_KIND_CREEPER,
    }
}

fn stable_key(id: HostileId, dimension: Dimension) -> StableRecordKey {
    StableRecordKey::Actor {
        kind: ActorKind::Hostile,
        dimension: ActorDimension::Known(dimension),
        id: ActorId::Hostile(id),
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
    id: HostileId,
) -> Result<Dimension, ClientError> {
    let wanted = ActorId::Hostile(id);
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

/// Projects the hostile records of one immutable view, in actual source
/// order: observation key first, then the packet record ordinal.
pub fn project_hostile(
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
                protocol::ServerPacket::HostileSpawn(_)
                    | protocol::ServerPacket::HostileState(_)
                    | protocol::ServerPacket::HostileDespawn(_)
            )
        })?
        else {
            continue;
        };
        match &event {
            Event::HostileSpawn(spawn) => {
                for (ordinal, record) in spawn.spawns().iter().enumerate() {
                    let record_ordinal =
                        u32::try_from(ordinal).map_err(|_| ClientError::Capacity)?;
                    let actor = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::Hostile,
                        ActorId::Hostile(record.id()),
                        ActorDimension::Known(record.dimension()),
                        Some(widened(record.position().get())),
                        Some(f64::from(record.yaw())),
                        None,
                        None,
                        Some(ActorDetail::Hostile {
                            archetype: archetype(record.kind()),
                            health: record.health(),
                        }),
                    )?;
                    records.push(OrderedRecord::try_new(
                        ProjectionOrder::Confirmed {
                            observation: key,
                            record_ordinal,
                        },
                        stable_key(record.id(), record.dimension()),
                        actor,
                    )?);
                }
            }
            Event::HostileState(states) => {
                for (ordinal, record) in states.states().iter().enumerate() {
                    if !observation.actor_record_is_current(ordinal) {
                        continue;
                    }
                    let record_ordinal =
                        u32::try_from(ordinal).map_err(|_| ClientError::Capacity)?;
                    let dimension = resolved_dimension(observation, record.id())?;
                    let actor = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::Hostile,
                        ActorId::Hostile(record.id()),
                        ActorDimension::Known(dimension),
                        Some(widened(record.position().get())),
                        Some(f64::from(record.yaw())),
                        None,
                        Some(widened(record.velocity().get())),
                        Some(ActorDetail::Hostile {
                            archetype: archetype(record.kind()),
                            health: record.health(),
                        }),
                    )?;
                    records.push(OrderedRecord::try_new(
                        ProjectionOrder::Confirmed {
                            observation: key,
                            record_ordinal,
                        },
                        stable_key(record.id(), dimension),
                        actor,
                    )?);
                }
            }
            Event::HostileDespawn(despawn) => {
                for (ordinal, id) in despawn.ids().iter().enumerate() {
                    let record_ordinal =
                        u32::try_from(ordinal).map_err(|_| ClientError::Capacity)?;
                    let dimension = resolved_dimension(observation, *id)?;
                    let actor = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Remove)?,
                        ActorKind::Hostile,
                        ActorId::Hostile(*id),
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
                        actor,
                    )?);
                }
            }
            _ => {}
        }
    }
    Ok(records)
}
