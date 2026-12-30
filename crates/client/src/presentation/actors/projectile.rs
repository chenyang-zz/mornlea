use domain::{Dimension, Event, ProjectileId, ProjectileKind};

use protocol::{PROJECTILE_KIND_ARROW, PROJECTILE_KIND_SHARD};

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

fn archetype(kind: ProjectileKind) -> u8 {
    match kind {
        ProjectileKind::Shard => PROJECTILE_KIND_SHARD,
        ProjectileKind::Arrow => PROJECTILE_KIND_ARROW,
    }
}

fn stable_key(id: ProjectileId, dimension: Dimension) -> StableRecordKey {
    StableRecordKey::Actor {
        kind: ActorKind::Projectile,
        dimension: ActorDimension::Known(dimension),
        id: ActorId::Projectile(id),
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
    id: ProjectileId,
) -> Result<Dimension, ClientError> {
    let wanted = ActorId::Projectile(id);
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

/// Projects the projectile records of one immutable view, in actual source
/// order: observation key first, then the packet record ordinal.
pub fn project_projectile(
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
                protocol::ServerPacket::ProjectileSpawn(_)
                    | protocol::ServerPacket::ProjectileState(_)
                    | protocol::ServerPacket::ProjectileDespawn(_)
            )
        })?
        else {
            continue;
        };
        match &event {
            Event::ProjectileSpawn(spawn) => {
                for (index, record) in spawn.spawns().iter().enumerate() {
                    let record_ordinal = ordinal(index)?;
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::Projectile,
                        ActorId::Projectile(record.id()),
                        ActorDimension::Known(record.dimension()),
                        Some(widened(record.position().get())),
                        None,
                        None,
                        Some(widened(record.velocity().get())),
                        Some(ActorDetail::Projectile {
                            archetype: Some(archetype(record.kind())),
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
            Event::ProjectileState(states) => {
                for (index, record) in states.states().iter().enumerate() {
                    if !observation.actor_record_is_current(index) {
                        continue;
                    }
                    let record_ordinal = ordinal(index)?;
                    let dimension = resolved_dimension(observation, record.id())?;
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::Projectile,
                        ActorId::Projectile(record.id()),
                        ActorDimension::Known(dimension),
                        Some(widened(record.position().get())),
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
                        stable_key(record.id(), dimension),
                        entry,
                    )?);
                }
            }
            Event::ProjectileDespawn(despawn) => {
                for (index, id) in despawn.ids().iter().enumerate() {
                    let record_ordinal = ordinal(index)?;
                    let dimension = resolved_dimension(observation, *id)?;
                    let entry = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Remove)?,
                        ActorKind::Projectile,
                        ActorId::Projectile(*id),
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
