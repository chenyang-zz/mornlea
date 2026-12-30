use domain::{Dimension, Event, PlayerId};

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

fn stable_key(id: PlayerId, dimension: Dimension) -> StableRecordKey {
    StableRecordKey::Actor {
        kind: ActorKind::RemotePlayer,
        dimension: ActorDimension::Known(dimension),
        id: ActorId::RemotePlayer(id),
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
    id: PlayerId,
) -> Result<Dimension, ClientError> {
    let wanted = ActorId::RemotePlayer(id);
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

/// Projects the remote-player records of one immutable view, in actual
/// source order: observation key first, then the packet record ordinal.
pub fn project_remote_player(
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
                protocol::ServerPacket::RemotePlayerSpawn(_)
                    | protocol::ServerPacket::RemotePlayerStates(_)
                    | protocol::ServerPacket::RemotePlayerDespawn(_)
            )
        })?
        else {
            continue;
        };
        match &event {
            Event::RemotePlayerSpawn(spawn) => {
                let record = ActorRecord::try_new(
                    header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                    ActorKind::RemotePlayer,
                    ActorId::RemotePlayer(spawn.player_id()),
                    ActorDimension::Known(spawn.dimension()),
                    Some(widened(spawn.position().get())),
                    Some(f64::from(spawn.look().yaw())),
                    Some(f64::from(spawn.look().pitch())),
                    None,
                    Some(ActorDetail::RemotePlayer {
                        display_name: Some(BoundedText::try_new(
                            spawn.display_name().as_str().to_owned(),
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
                    stable_key(spawn.player_id(), spawn.dimension()),
                    record,
                )?);
            }
            Event::RemotePlayerStates(batch) => {
                for (ordinal, state) in batch.states().iter().enumerate() {
                    let record_ordinal =
                        u32::try_from(ordinal).map_err(|_| ClientError::Capacity)?;
                    let record = ActorRecord::try_new(
                        header(view, observation.source_tick(), FamilyOperation::Upsert)?,
                        ActorKind::RemotePlayer,
                        ActorId::RemotePlayer(state.player_id()),
                        ActorDimension::Known(state.dimension()),
                        Some(widened(state.position().get())),
                        Some(f64::from(state.look().yaw())),
                        Some(f64::from(state.look().pitch())),
                        None,
                        Some(ActorDetail::RemotePlayer {
                            display_name: None,
                            reset: Some(state.reset()),
                        }),
                    )?;
                    records.push(OrderedRecord::try_new(
                        ProjectionOrder::Confirmed {
                            observation: key,
                            record_ordinal,
                        },
                        stable_key(state.player_id(), state.dimension()),
                        record,
                    )?);
                }
            }
            Event::RemotePlayerDespawn(despawn) => {
                let dimension = resolved_dimension(observation, despawn.player_id())?;
                let record = ActorRecord::try_new(
                    header(view, observation.source_tick(), FamilyOperation::Remove)?,
                    ActorKind::RemotePlayer,
                    ActorId::RemotePlayer(despawn.player_id()),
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
                    stable_key(despawn.player_id(), dimension),
                    record,
                )?);
            }
            _ => {}
        }
    }
    Ok(records)
}
