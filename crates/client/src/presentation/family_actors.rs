use crate::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, FAMILY_ACTORS, FamilyOperation, SessionEpoch,
};
use crate::presentation::assembly::validate_family_budget;
use crate::presentation::frame::{ActorDimension, ActorId};
use crate::presentation::frame::{ActorRecord, FamilyRecords};
use crate::presentation::{AcceptedObservation, OrderedRecord, ProjectionOrder, StableRecordKey};
use domain::Event;

/// Assembles the eight checked per-kind provider vectors into the complete
/// actor family record vector, in retained source order.
pub fn assemble_actors(
    epoch: SessionEpoch,
    revision: ConfirmedRevision,
    parts: [Vec<OrderedRecord<ActorRecord>>; 8],
    limits: &ClientLimits,
    observations: &[AcceptedObservation],
) -> Result<Vec<ActorRecord>, ClientError> {
    let mut merged: Vec<OrderedRecord<ActorRecord>> = parts.into_iter().flatten().collect();

    let mut slots: Vec<(ProjectionOrder, StableRecordKey)> = Vec::with_capacity(merged.len());
    for entry in &merged {
        let record = entry.record();
        if record.id().kind() != record.kind() {
            return Err(ClientError::InvalidInput);
        }
        let derived = StableRecordKey::Actor {
            kind: record.kind(),
            dimension: *record.dimension(),
            id: *record.id(),
        };
        if *entry.stable_key() != derived {
            return Err(ClientError::InvalidInput);
        }
        if record.header().epoch() != epoch {
            return Err(ClientError::StaleEpoch);
        }
        if record.header().revision() != revision {
            return Err(ClientError::InvalidInput);
        }
        let order_epoch = match entry.order() {
            ProjectionOrder::Confirmed { observation, .. } => observation.epoch(),
            ProjectionOrder::AfterConfirmed { epoch, .. } => *epoch,
        };
        if order_epoch != epoch {
            return Err(ClientError::StaleEpoch);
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

    let mut live: Vec<StableRecordKey> = Vec::new();
    let mut removed: Vec<StableRecordKey> = Vec::new();
    for entry in &merged {
        match entry.record().header().operation() {
            FamilyOperation::Upsert => {
                removed.retain(|key| key != entry.stable_key());
                if !live.contains(entry.stable_key()) {
                    live.push(*entry.stable_key());
                }
            }
            FamilyOperation::Remove => {
                if removed.contains(entry.stable_key()) {
                    return Err(ClientError::InvalidInput);
                }
                if let Some(index) = live.iter().position(|key| key == entry.stable_key()) {
                    live.remove(index);
                } else if !accepted_removal(entry, observations)? {
                    return Err(ClientError::InvalidInput);
                }
                removed.push(*entry.stable_key());
            }
        }
    }

    validate_family_budget(
        epoch,
        revision,
        FAMILY_ACTORS,
        merged.len(),
        limits,
        || {
            merged
                .into_iter()
                .map(|entry| entry.into_record())
                .collect()
        },
        |records| FamilyRecords::Actors(records.to_vec()),
    )
}

fn accepted_removal(
    entry: &OrderedRecord<ActorRecord>,
    observations: &[AcceptedObservation],
) -> Result<bool, ClientError> {
    let ProjectionOrder::Confirmed {
        observation,
        record_ordinal,
    } = entry.order()
    else {
        return Ok(false);
    };
    let Some(source) = observations
        .iter()
        .find(|source| source.key() == observation)
    else {
        return Ok(false);
    };
    let index = *record_ordinal as usize;
    let Some(event) = source.event_if(|packet| {
        matches!(
            packet,
            protocol::ServerPacket::RemotePlayerDespawn(_)
                | protocol::ServerPacket::CompanionDespawn(_)
                | protocol::ServerPacket::HostileDespawn(_)
                | protocol::ServerPacket::PassiveDespawn(_)
                | protocol::ServerPacket::ProjectileDespawn(_)
                | protocol::ServerPacket::FallingBlockDespawn(_)
                | protocol::ServerPacket::PrimedTntDespawn(_)
                | protocol::ServerPacket::ItemDropRemoves(_)
        )
    })?
    else {
        return Ok(false);
    };
    let id = match &event {
        Event::RemotePlayerDespawn(event) if index == 0 => {
            Some(ActorId::RemotePlayer(event.player_id()))
        }
        Event::CompanionDespawn(event) if index == 0 => Some(ActorId::Companion(event.id())),
        Event::HostileDespawn(event) => event.ids().get(index).copied().map(ActorId::Hostile),
        Event::PassiveDespawn(event) => event
            .despawns()
            .get(index)
            .map(|record| ActorId::Passive(record.id())),
        Event::ProjectileDespawn(event) => event.ids().get(index).copied().map(ActorId::Projectile),
        Event::FallingBlockDespawn(event) => {
            event.ids().get(index).copied().map(ActorId::FallingBlock)
        }
        Event::PrimedTntDespawn(event) => event.ids().get(index).copied().map(ActorId::PrimedTnt),
        Event::ItemDropRemoves(event) => event.ids().get(index).copied().map(ActorId::Drop),
        _ => None,
    };
    let Some(id) = id.filter(|id| id == entry.record().id()) else {
        return Ok(false);
    };
    if let ActorId::Drop(id) = id {
        return Ok(*entry.record().dimension() == ActorDimension::DropRaw(id.dimension()));
    }
    let mut matches = source.resolved().iter().filter(|resolved| {
        resolved.id() == &id
            && resolved.kind() == entry.record().kind()
            && *entry.record().dimension() == ActorDimension::Known(resolved.dimension())
    });
    Ok(matches.next().is_some() && matches.next().is_none())
}
