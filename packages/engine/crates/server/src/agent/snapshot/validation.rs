use super::*;

// ---------------------------------------------------------------------------
// Snapshot validation and digest.
// ---------------------------------------------------------------------------

fn valid_block_y(y: i32) -> bool {
    (BLOCK_Y_MIN..BLOCK_Y_MAX).contains(&y)
}

pub(super) fn validate_snapshot(snapshot: &PlanningSnapshot) -> Result<(), ServerError> {
    if !go_text_valid(snapshot.instruction.as_str(), MAX_INSTRUCTION_BYTES, true) {
        return Err(invalid("snapshot_instruction"));
    }
    if domain::PlayerId::try_from_bytes(snapshot.issuer.player_id.bytes()).is_err() {
        return Err(invalid("snapshot_issuer"));
    }
    let issuer_position = snapshot.issuer.position.get();
    if !issuer_position
        .iter()
        .all(|component| component.is_finite())
        || !snapshot.issuer.look.yaw().is_finite()
        || !snapshot.issuer.look.pitch().is_finite()
    {
        return Err(invalid("snapshot_issuer"));
    }
    if snapshot
        .issuer
        .look_hit
        .is_some_and(|hit| !valid_block_y(hit.y()))
    {
        return Err(invalid("snapshot_issuer"));
    }
    if domain::CompanionId::try_from_bytes(snapshot.companion.companion_id.bytes()).is_err() {
        return Err(invalid("snapshot_companion"));
    }
    let companion_position = snapshot.companion.position.get();
    if !companion_position
        .iter()
        .all(|component| component.is_finite())
        || !snapshot.companion.look.yaw().is_finite()
        || !snapshot.companion.look.pitch().is_finite()
    {
        return Err(invalid("snapshot_companion"));
    }
    if !snapshot
        .companion
        .inventory
        .iter()
        .all(|slot| slot.is_valid())
    {
        return Err(invalid("snapshot_inventory"));
    }
    if !go_text_valid(
        snapshot.companion.task_status.as_str(),
        MAX_STATUS_BYTES,
        false,
    ) {
        return Err(invalid("snapshot_task_status"));
    }
    if snapshot.exposed_blocks.len() > MAX_EXPOSED_BLOCKS {
        return Err(invalid("snapshot_exposed"));
    }
    for (index, block) in snapshot.exposed_blocks.iter().enumerate() {
        if block.block_id == 0
            || !registered_block(block.block_id)
            || !valid_block_y(block.position.y())
            || (index > 0
                && (block.position.x(), block.position.y(), block.position.z())
                    <= (
                        snapshot.exposed_blocks[index - 1].position.x(),
                        snapshot.exposed_blocks[index - 1].position.y(),
                        snapshot.exposed_blocks[index - 1].position.z(),
                    ))
        {
            return Err(invalid("snapshot_exposed"));
        }
    }
    validate_terrain(snapshot)?;
    if snapshot.chunk_revisions.len() > MAX_CHUNK_REVISIONS {
        return Err(invalid("snapshot_chunks"));
    }
    for (index, revision) in snapshot.chunk_revisions.iter().enumerate() {
        if index > 0
            && (revision.pos.x(), revision.pos.z())
                <= (
                    snapshot.chunk_revisions[index - 1].pos.x(),
                    snapshot.chunk_revisions[index - 1].pos.z(),
                )
        {
            return Err(invalid("snapshot_chunks"));
        }
    }
    if snapshot.online_players.len() > MAX_ONLINE_PLAYERS {
        return Err(invalid("snapshot_players"));
    }
    for (index, player) in snapshot.online_players.iter().enumerate() {
        if domain::PlayerId::try_from_bytes(player.player_id.bytes()).is_err() {
            return Err(invalid("snapshot_players"));
        }
        let position = player.position.get();
        if !position.iter().all(|component| component.is_finite())
            || !player.look.yaw().is_finite()
            || !player.look.pitch().is_finite()
            || player.look_hit.is_some_and(|hit| !valid_block_y(hit.y()))
            || (index > 0
                && snapshot.online_players[index - 1].player_id.bytes() >= player.player_id.bytes())
        {
            return Err(invalid("snapshot_players"));
        }
    }
    Ok(())
}

fn validate_terrain(snapshot: &PlanningSnapshot) -> Result<(), ServerError> {
    let terrain = &snapshot.terrain;
    if terrain.dimensions != TERRAIN_DIMENSIONS
        || terrain.ready_columns.len() != TERRAIN_READY_BYTES
        || terrain.heights.len() != TERRAIN_COLUMNS
        || terrain.blocks.len() != TERRAIN_BLOCKS
    {
        return Err(invalid("snapshot_terrain"));
    }
    if i64::from(terrain.origin.x()) + 33 - 1 > i64::from(i32::MAX)
        || i64::from(terrain.origin.y()) + 17 - 1 > i64::from(i32::MAX)
        || i64::from(terrain.origin.z()) + 33 - 1 > i64::from(i32::MAX)
        || terrain.ready_columns[TERRAIN_READY_BYTES - 1] & 0xfe != 0
    {
        return Err(invalid("snapshot_terrain"));
    }
    for column in 0..TERRAIN_COLUMNS {
        let ready = terrain.ready_columns[column / 8] & (1 << (column % 8)) != 0;
        let height = i32::from(terrain.heights[column]);
        if (!ready && height != BLOCK_Y_MIN - 1)
            || (ready && height != BLOCK_Y_MIN - 1 && !valid_block_y(height))
        {
            return Err(invalid("snapshot_terrain"));
        }
    }
    for (index, block) in terrain.blocks.iter().enumerate() {
        let dx = index / (17 * 33);
        let dy = (index % (17 * 33)) / 33;
        let dz = index % 33;
        let column = dx * 33 + dz;
        let y = terrain.origin.y() + dy as i32;
        let observable =
            terrain.ready_columns[column / 8] & (1 << (column % 8)) != 0 && valid_block_y(y);
        if (!observable && *block != 0) || (observable && !registered_block(*block)) {
            return Err(invalid("snapshot_terrain"));
        }
    }
    // The origin is the companion floor cell shifted by `[-16, -8, -16]`.
    let position = snapshot.companion.position.get();
    let floor = [
        (f64::from(position[0])).floor(),
        (f64::from(position[1])).floor(),
        (f64::from(position[2])).floor(),
    ];
    const MIN: f64 = i32::MIN as f64;
    const MAX: f64 = i32::MAX as f64;
    if floor[0] < MIN + 16.0
        || floor[0] > MAX - 16.0
        || floor[1] < MIN + 8.0
        || floor[1] > MAX - 8.0
        || floor[2] < MIN + 16.0
        || floor[2] > MAX - 16.0
        || terrain.origin.x() != floor[0] as i32 - 16
        || terrain.origin.y() != floor[1] as i32 - 8
        || terrain.origin.z() != floor[2] as i32 - 16
    {
        return Err(invalid("snapshot_terrain"));
    }
    Ok(())
}
