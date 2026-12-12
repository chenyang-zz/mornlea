use super::*;

struct DigestWriter {
    out: Vec<u8>,
}

impl DigestWriter {
    fn key(&mut self, key: &str) {
        write_string(&mut self.out, key);
        self.out.push(b':');
    }

    fn text(&mut self, value: &str) {
        write_string(&mut self.out, value);
    }

    fn int(&mut self, value: impl std::fmt::Display) {
        self.out.extend_from_slice(value.to_string().as_bytes());
    }

    fn float(&mut self, value: f32) -> Result<(), ServerError> {
        self.out.extend_from_slice(go_float_text(value)?.as_bytes());
        Ok(())
    }

    fn position(&mut self, x: i32, y: i32, z: i32) {
        self.out.push(b'{');
        self.key("x");
        self.int(x);
        self.out.push(b',');
        self.key("y");
        self.int(y);
        self.out.push(b',');
        self.key("z");
        self.int(z);
        self.out.push(b'}');
    }

    fn look_pair(
        &mut self,
        player_id: [u8; 16],
        position: [f32; 3],
        yaw: f32,
        pitch: f32,
        look_hit: Option<(i32, i32, i32)>,
    ) -> Result<(), ServerError> {
        self.out.push(b'{');
        self.key("has_look_hit");
        self.out.extend_from_slice(if look_hit.is_some() {
            b"true"
        } else {
            b"false"
        });
        self.out.push(b',');
        self.key("look_hit");
        match look_hit {
            Some((x, y, z)) => self.position(x, y, z),
            None => self.out.extend_from_slice(b"null"),
        }
        self.out.push(b',');
        self.key("pitch");
        self.float(pitch)?;
        self.out.push(b',');
        self.key("player_id");
        self.text(&uuid_text(player_id));
        self.out.push(b',');
        self.key("position");
        self.out.push(b'[');
        self.float(position[0])?;
        self.out.push(b',');
        self.float(position[1])?;
        self.out.push(b',');
        self.float(position[2])?;
        self.out.push(b']');
        self.out.push(b',');
        self.key("yaw");
        self.float(yaw)?;
        self.out.push(b'}');
        Ok(())
    }
}

/// Canonical terrain digest JSON: big-endian planes with padded standard
/// base64, strictly below [`MAX_TERRAIN_DIGEST_BYTES`].
pub fn canonical_terrain_digest(
    terrain: &crate::contracts::SnapshotTerrain,
) -> Result<Vec<u8>, ServerError> {
    // Length and dimension checks run here so the digest owns the terrain
    // shape even for callers that bypass snapshot validation.
    if terrain.dimensions != TERRAIN_DIMENSIONS
        || terrain.ready_columns.len() != TERRAIN_READY_BYTES
        || terrain.heights.len() != TERRAIN_COLUMNS
        || terrain.blocks.len() != TERRAIN_BLOCKS
    {
        return Err(invalid("snapshot_terrain"));
    }
    let mut heights = Vec::with_capacity(TERRAIN_COLUMNS * 2);
    for height in &terrain.heights {
        heights.extend_from_slice(&height.to_be_bytes());
    }
    let mut blocks = Vec::with_capacity(TERRAIN_BLOCKS * 2);
    for block in &terrain.blocks {
        blocks.extend_from_slice(&block.to_be_bytes());
    }
    let mut writer = DigestWriter { out: Vec::new() };
    writer.out.push(b'{');
    writer.key("blocks_be_u16_b64");
    writer.text(&base64_encode(&blocks, STD_ALPHABET, true));
    writer.out.push(b',');
    writer.key("dimensions");
    writer.out.extend_from_slice(b"[33,17,33]");
    writer.out.push(b',');
    writer.key("heights_be_i16_b64");
    writer.text(&base64_encode(&heights, STD_ALPHABET, true));
    writer.out.push(b',');
    writer.key("origin");
    writer.position(terrain.origin.x(), terrain.origin.y(), terrain.origin.z());
    writer.out.push(b',');
    writer.key("ready_columns_b64");
    writer.text(&base64_encode(&terrain.ready_columns, STD_ALPHABET, true));
    writer.out.push(b'}');
    if writer.out.len() >= MAX_TERRAIN_DIGEST_BYTES {
        return Err(invalid("snapshot_terrain"));
    }
    Ok(writer.out)
}

/// Canonical snapshot digest JSON with its lowercase SHA-256. The legacy
/// height list is not a field of the frozen snapshot, so only the dense
/// height plane enters the digest.
pub fn canonical_snapshot_digest(
    snapshot: &PlanningSnapshot,
) -> Result<(Vec<u8>, [u8; 32]), ServerError> {
    validate_snapshot(snapshot)?;
    let mut writer = DigestWriter { out: Vec::new() };
    writer.out.push(b'{');
    writer.key("chunk_revisions");
    writer.out.push(b'[');
    for (index, revision) in snapshot.chunk_revisions.iter().enumerate() {
        if index > 0 {
            writer.out.push(b',');
        }
        writer.out.push(b'{');
        writer.key("revision");
        writer.int(revision.revision);
        writer.out.push(b',');
        writer.key("x");
        writer.int(revision.pos.x());
        writer.out.push(b',');
        writer.key("z");
        writer.int(revision.pos.z());
        writer.out.push(b'}');
    }
    writer.out.push(b']');
    writer.out.push(b',');
    writer.key("companion");
    writer.out.push(b'{');
    writer.key("companion_id");
    writer.text(&uuid_text(snapshot.companion.companion_id.bytes()));
    writer.out.push(b',');
    writer.key("inventory");
    writer.out.push(b'[');
    let mut first_slot = true;
    for (slot, stack) in snapshot.companion.inventory.iter().enumerate() {
        if stack.item == 0 {
            continue;
        }
        if !first_slot {
            writer.out.push(b',');
        }
        first_slot = false;
        writer.out.push(b'{');
        writer.key("count");
        writer.int(stack.count);
        writer.out.push(b',');
        writer.key("durability");
        writer.int(stack.durability);
        writer.out.push(b',');
        writer.key("item_id");
        writer.int(stack.item);
        writer.out.push(b',');
        writer.key("slot");
        writer.int(slot);
        writer.out.push(b'}');
    }
    writer.out.push(b']');
    writer.out.push(b',');
    writer.key("pitch");
    writer.float(snapshot.companion.look.pitch())?;
    writer.out.push(b',');
    writer.key("position");
    let companion_position = snapshot.companion.position.get();
    writer.out.push(b'[');
    writer.float(companion_position[0])?;
    writer.out.push(b',');
    writer.float(companion_position[1])?;
    writer.out.push(b',');
    writer.float(companion_position[2])?;
    writer.out.push(b']');
    writer.out.push(b',');
    writer.key("task_status");
    writer.text(snapshot.companion.task_status.as_str());
    writer.out.push(b',');
    writer.key("yaw");
    writer.float(snapshot.companion.look.yaw())?;
    writer.out.push(b'}');
    writer.out.push(b',');
    writer.key("exposed_blocks");
    writer.out.push(b'[');
    for (index, block) in snapshot.exposed_blocks.iter().enumerate() {
        if index > 0 {
            writer.out.push(b',');
        }
        writer.out.push(b'{');
        writer.key("block_id");
        writer.int(block.block_id);
        writer.out.push(b',');
        writer.key("position");
        writer.position(block.position.x(), block.position.y(), block.position.z());
        writer.out.push(b'}');
    }
    writer.out.push(b']');
    writer.out.push(b',');
    writer.key("instruction");
    writer.text(snapshot.instruction.as_str());
    writer.out.push(b',');
    writer.key("issuer");
    {
        let issuer = &snapshot.issuer;
        let position = issuer.position.get();
        writer.look_pair(
            issuer.player_id.bytes(),
            position,
            issuer.look.yaw(),
            issuer.look.pitch(),
            issuer.look_hit.map(|hit| (hit.x(), hit.y(), hit.z())),
        )?;
    }
    writer.out.push(b',');
    writer.key("online_players");
    writer.out.push(b'[');
    for (index, player) in snapshot.online_players.iter().enumerate() {
        if index > 0 {
            writer.out.push(b',');
        }
        writer.look_pair(
            player.player_id.bytes(),
            player.position.get(),
            player.look.yaw(),
            player.look.pitch(),
            player.look_hit.map(|hit| (hit.x(), hit.y(), hit.z())),
        )?;
    }
    writer.out.push(b']');
    writer.out.push(b',');
    writer.key("terrain");
    let terrain = canonical_terrain_digest(&snapshot.terrain)?;
    writer.out.extend_from_slice(&terrain);
    writer.out.push(b',');
    writer.key("world_time_ticks");
    writer.int(snapshot.world_time_ticks);
    writer.out.push(b'}');
    if writer.out.len() > MAX_SNAPSHOT_DIGEST_BYTES {
        return Err(invalid("snapshot_digest"));
    }
    let digest = sha256(&writer.out);
    Ok((writer.out, digest))
}
