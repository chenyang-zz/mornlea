use super::{check_record_cap, finite_vec3, wire_error};
use crate::error::ProtocolError;
use crate::falling_block::{
    FallingBlockDespawn, FallingBlockSpawn, FallingBlockSpawnRecord, FallingBlockState,
    FallingBlockStateRecord, MAX_FALLING_BLOCK_RECORDS,
};
use crate::registry::ServerPacket;
use domain::{
    Event, FallingBlockDespawn as DomainFallingBlockDespawn, FallingBlockDespawnParts,
    FallingBlockSpawn as DomainFallingBlockSpawn, FallingBlockSpawnParts,
    FallingBlockSpawnRecord as DomainFallingBlockSpawnRecord, FallingBlockSpawnRecordParts,
    FallingBlockState as DomainFallingBlockState, FallingBlockStateParts,
    FallingBlockStateRecord as DomainFallingBlockStateRecord, FallingBlockStateRecordParts,
};

pub(super) fn falling_block_spawn_event(batch: FallingBlockSpawn) -> Result<Event, ProtocolError> {
    batch.validate()?;
    let mut spawns: Vec<DomainFallingBlockSpawnRecord> = Vec::with_capacity(batch.spawns.len());
    for record in batch.spawns {
        spawns.push(
            DomainFallingBlockSpawnRecord::try_new(FallingBlockSpawnRecordParts {
                id: record.id,
                block_state: record.block_state,
                dimension: record.dimension,
                position: finite_vec3(record.position)?,
                velocity: finite_vec3(record.velocity)?,
            })
            .map_err(wire_error)?,
        );
    }
    Ok(Event::FallingBlockSpawn(
        DomainFallingBlockSpawn::try_new(FallingBlockSpawnParts {
            server_tick: batch.server_tick,
            spawns: spawns.into_boxed_slice(),
        })
        .map_err(wire_error)?,
    ))
}

pub(super) fn falling_block_state_event(batch: FallingBlockState) -> Result<Event, ProtocolError> {
    batch.validate()?;
    let mut states: Vec<DomainFallingBlockStateRecord> = Vec::with_capacity(batch.states.len());
    for record in batch.states {
        states.push(DomainFallingBlockStateRecord::new(
            FallingBlockStateRecordParts {
                id: record.id,
                position: finite_vec3(record.position)?,
                velocity: finite_vec3(record.velocity)?,
            },
        ));
    }
    Ok(Event::FallingBlockState(
        DomainFallingBlockState::try_new(FallingBlockStateParts {
            server_tick: batch.server_tick,
            states: states.into_boxed_slice(),
        })
        .map_err(wire_error)?,
    ))
}

pub(super) fn falling_block_despawn_event(
    batch: FallingBlockDespawn,
) -> Result<Event, ProtocolError> {
    batch.validate()?;
    Ok(Event::FallingBlockDespawn(
        DomainFallingBlockDespawn::try_new(FallingBlockDespawnParts {
            server_tick: batch.server_tick,
            ids: batch.ids.into_boxed_slice(),
        })
        .map_err(wire_error)?,
    ))
}

pub(super) fn falling_block_spawn_packet(
    batch: DomainFallingBlockSpawn,
) -> Result<ServerPacket, ProtocolError> {
    check_record_cap(batch.spawns().len(), MAX_FALLING_BLOCK_RECORDS)?;
    let spawns: Vec<FallingBlockSpawnRecord> = batch
        .spawns()
        .iter()
        .map(|record| FallingBlockSpawnRecord {
            id: record.id(),
            block_state: record.block_state(),
            dimension: record.dimension(),
            position: record.position().get(),
            velocity: record.velocity().get(),
        })
        .collect();
    Ok(ServerPacket::FallingBlockSpawn(FallingBlockSpawn::new(
        batch.server_tick(),
        spawns,
    )?))
}

pub(super) fn falling_block_state_packet(
    batch: DomainFallingBlockState,
) -> Result<ServerPacket, ProtocolError> {
    check_record_cap(batch.states().len(), MAX_FALLING_BLOCK_RECORDS)?;
    let states: Vec<FallingBlockStateRecord> = batch
        .states()
        .iter()
        .map(|record| FallingBlockStateRecord {
            id: record.id(),
            position: record.position().get(),
            velocity: record.velocity().get(),
        })
        .collect();
    Ok(ServerPacket::FallingBlockState(FallingBlockState::new(
        batch.server_tick(),
        states,
    )?))
}

pub(super) fn falling_block_despawn_packet(
    batch: DomainFallingBlockDespawn,
) -> Result<ServerPacket, ProtocolError> {
    check_record_cap(batch.ids().len(), MAX_FALLING_BLOCK_RECORDS)?;
    Ok(ServerPacket::FallingBlockDespawn(FallingBlockDespawn::new(
        batch.server_tick(),
        batch.ids().to_vec(),
    )?))
}
