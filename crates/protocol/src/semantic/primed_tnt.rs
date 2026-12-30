use super::{check_record_cap, finite_vec3, wire_error};
use crate::error::ProtocolError;
use crate::primed_tnt::{
    MAX_PRIMED_TNT_RECORDS, PrimedTntDespawn, PrimedTntSpawn, PrimedTntSpawnRecord, PrimedTntState,
    PrimedTntStateRecord,
};
use crate::registry::ServerPacket;
use domain::{
    Event, PrimedTntDespawn as DomainPrimedTntDespawn, PrimedTntDespawnParts,
    PrimedTntSpawn as DomainPrimedTntSpawn, PrimedTntSpawnParts,
    PrimedTntSpawnRecord as DomainPrimedTntSpawnRecord, PrimedTntSpawnRecordParts,
    PrimedTntState as DomainPrimedTntState, PrimedTntStateParts,
    PrimedTntStateRecord as DomainPrimedTntStateRecord, PrimedTntStateRecordParts,
};

pub(super) fn primed_tnt_spawn_event(batch: PrimedTntSpawn) -> Result<Event, ProtocolError> {
    batch.validate()?;
    let mut spawns: Vec<DomainPrimedTntSpawnRecord> = Vec::with_capacity(batch.spawns.len());
    for record in batch.spawns {
        spawns.push(DomainPrimedTntSpawnRecord::new(PrimedTntSpawnRecordParts {
            id: record.id,
            dimension: record.dimension,
            position: finite_vec3(record.position)?,
            velocity: finite_vec3(record.velocity)?,
            fuse: record.fuse,
        }));
    }
    Ok(Event::PrimedTntSpawn(
        DomainPrimedTntSpawn::try_new(PrimedTntSpawnParts {
            server_tick: batch.server_tick,
            spawns: spawns.into_boxed_slice(),
        })
        .map_err(wire_error)?,
    ))
}

pub(super) fn primed_tnt_state_event(batch: PrimedTntState) -> Result<Event, ProtocolError> {
    batch.validate()?;
    let mut states: Vec<DomainPrimedTntStateRecord> = Vec::with_capacity(batch.states.len());
    for record in batch.states {
        states.push(DomainPrimedTntStateRecord::new(PrimedTntStateRecordParts {
            id: record.id,
            position: finite_vec3(record.position)?,
            velocity: finite_vec3(record.velocity)?,
            fuse: record.fuse,
        }));
    }
    Ok(Event::PrimedTntState(
        DomainPrimedTntState::try_new(PrimedTntStateParts {
            server_tick: batch.server_tick,
            states: states.into_boxed_slice(),
        })
        .map_err(wire_error)?,
    ))
}

pub(super) fn primed_tnt_despawn_event(batch: PrimedTntDespawn) -> Result<Event, ProtocolError> {
    batch.validate()?;
    Ok(Event::PrimedTntDespawn(
        DomainPrimedTntDespawn::try_new(PrimedTntDespawnParts {
            server_tick: batch.server_tick,
            ids: batch.ids.into_boxed_slice(),
        })
        .map_err(wire_error)?,
    ))
}

pub(super) fn primed_tnt_spawn_packet(
    batch: DomainPrimedTntSpawn,
) -> Result<ServerPacket, ProtocolError> {
    check_record_cap(batch.spawns().len(), MAX_PRIMED_TNT_RECORDS)?;
    let spawns: Vec<PrimedTntSpawnRecord> = batch
        .spawns()
        .iter()
        .map(|record| PrimedTntSpawnRecord {
            id: record.id(),
            dimension: record.dimension(),
            position: record.position().get(),
            velocity: record.velocity().get(),
            fuse: record.fuse(),
        })
        .collect();
    Ok(ServerPacket::PrimedTntSpawn(PrimedTntSpawn::new(
        batch.server_tick(),
        spawns,
    )?))
}

pub(super) fn primed_tnt_state_packet(
    batch: DomainPrimedTntState,
) -> Result<ServerPacket, ProtocolError> {
    check_record_cap(batch.states().len(), MAX_PRIMED_TNT_RECORDS)?;
    let states: Vec<PrimedTntStateRecord> = batch
        .states()
        .iter()
        .map(|record| PrimedTntStateRecord {
            id: record.id(),
            position: record.position().get(),
            velocity: record.velocity().get(),
            fuse: record.fuse(),
        })
        .collect();
    Ok(ServerPacket::PrimedTntState(PrimedTntState::new(
        batch.server_tick(),
        states,
    )?))
}

pub(super) fn primed_tnt_despawn_packet(
    batch: DomainPrimedTntDespawn,
) -> Result<ServerPacket, ProtocolError> {
    check_record_cap(batch.ids().len(), MAX_PRIMED_TNT_RECORDS)?;
    Ok(ServerPacket::PrimedTntDespawn(PrimedTntDespawn::new(
        batch.server_tick(),
        batch.ids().to_vec(),
    )?))
}
