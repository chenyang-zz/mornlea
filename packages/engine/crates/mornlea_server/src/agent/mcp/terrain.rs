use super::*;

pub(super) fn find_blocks_tool(
    lease: &SnapshotLease,
    input: &[u8],
) -> Result<ToolSuccess, ToolFault> {
    let fields = strict_object(input, &["block_names", "limit"])?;
    let names = fields
        .get("block_names")
        .and_then(|value| value.as_array())
        .ok_or(ToolFault::InvalidInput)?;
    let limit = fields
        .get("limit")
        .and_then(|value| value.as_i64())
        .ok_or(ToolFault::InvalidInput)?;
    if names.is_empty() || names.len() > 16 || !(1..=64).contains(&limit) {
        return Err(ToolFault::InvalidInput);
    }
    let mut seen = Vec::with_capacity(names.len());
    for name in names {
        tool_checkpoint(lease)?;
        let text = name.as_str().ok_or(ToolFault::InvalidInput)?;
        if !text_valid(text, 64, true) || seen.contains(&text) {
            return Err(ToolFault::InvalidInput);
        }
        seen.push(text);
    }
    // Every name is text-valid before any lookup, so a schema violation is
    // never masked by an earlier domain failure.
    let mut wanted = Vec::with_capacity(names.len());
    for name in seen {
        tool_checkpoint(lease)?;
        match block_by_name(name) {
            Some(block) => wanted.push(block),
            None => {
                return encode_tool(
                    lease,
                    "find_visible_blocks",
                    "{\"code\":\"unknown_block\",\"hint\":\"unknown canonical block name\"}",
                    true,
                );
            }
        }
    }
    let mut matches = String::from("[");
    let mut count = 0i64;
    for block in &lease.snapshot().exposed_blocks {
        tool_checkpoint(lease)?;
        if !wanted.contains(&block.block_id) {
            continue;
        }
        let name = block_name(block.block_id).ok_or(ToolFault::Unavailable)?;
        let (_, drop) = mine_description(block.block_id);
        let drop_text = match drop {
            Some(name) => {
                let mut escaped = Vec::new();
                write_string(&mut escaped, &name);
                std::str::from_utf8(&escaped)
                    .map_err(|_| ToolFault::Unavailable)?
                    .to_owned()
            }
            None => "null".to_owned(),
        };
        if count > 0 {
            matches.push(',');
        }
        matches.push_str(&format!(
            "{{\"block_name\":\"{name}\",\"drop_item\":{drop_text},\"position\":{{\"x\":{},\"y\":{},\"z\":{}}}}}",
            block.position.x(),
            block.position.y(),
            block.position.z(),
        ));
        count += 1;
        if count == limit {
            break;
        }
    }
    matches.push(']');
    encode_tool(
        lease,
        "find_visible_blocks",
        &format!("{{\"matches\":{matches}}}"),
        false,
    )
}

pub(super) fn terrain_lookup(lease: &SnapshotLease, x: i32, y: i32, z: i32) -> Option<(u16, i32)> {
    let terrain = &lease.snapshot().terrain;
    if !(BLOCK_Y_MIN..BLOCK_Y_MAX).contains(&y) {
        return None;
    }
    let dx = x.checked_sub(terrain.origin.x())?;
    let dz = z.checked_sub(terrain.origin.z())?;
    let dy = y.checked_sub(terrain.origin.y())?;
    if !(0..33).contains(&dx) || !(0..33).contains(&dz) || !(0..17).contains(&dy) {
        return None;
    }
    let column = dx as usize * 33 + dz as usize;
    if terrain.ready_columns[column / 8] & (1 << (column % 8)) == 0 {
        return None;
    }
    let index = (dx as usize * 17 + dy as usize) * 33 + dz as usize;
    Some((
        terrain.blocks.get(index).copied().unwrap_or(0),
        i32::from(terrain.heights.get(column).copied().unwrap_or(-65)),
    ))
}

pub(super) fn terrain_tool(lease: &SnapshotLease, input: &[u8]) -> Result<ToolSuccess, ToolFault> {
    let fields = strict_object(input, &["positions"])?;
    let positions = fields
        .get("positions")
        .and_then(|value| value.as_array())
        .ok_or(ToolFault::InvalidInput)?;
    if positions.is_empty() || positions.len() > 64 {
        return Err(ToolFault::InvalidInput);
    }
    let mut points = String::from("[");
    for (index, position) in positions.iter().enumerate() {
        tool_checkpoint(lease)?;
        let entries = position.as_object().ok_or(ToolFault::InvalidInput)?;
        if entries.len() != 3
            || entries
                .iter()
                .any(|(key, _)| !["x", "y", "z"].contains(&key.as_str()))
        {
            return Err(ToolFault::InvalidInput);
        }
        let coord = |key: &str| -> Result<i32, ToolFault> {
            let value = position
                .get(key)
                .and_then(|field| field.as_i64())
                .ok_or(ToolFault::InvalidInput)?;
            i32::try_from(value).map_err(|_| ToolFault::InvalidInput)
        };
        let (x, y, z) = (coord("x")?, coord("y")?, coord("z")?);
        if !(BLOCK_Y_MIN..BLOCK_Y_MAX).contains(&y) {
            return Err(ToolFault::InvalidInput);
        }
        let Some((block, height)) = terrain_lookup(lease, x, y, z) else {
            return encode_tool(
                lease,
                "query_terrain",
                "{\"code\":\"out_of_bounds\",\"hint\":\"position is outside the frozen projection\"}",
                true,
            );
        };
        let name = block_name(block).ok_or(ToolFault::Unavailable)?;
        if index > 0 {
            points.push(',');
        }
        points.push_str(&format!(
            "{{\"block_name\":\"{name}\",\"height\":{height},\"position\":{{\"x\":{x},\"y\":{y},\"z\":{z}}}}}"
        ));
    }
    points.push(']');
    encode_tool(
        lease,
        "query_terrain",
        &format!("{{\"terrain\":{points}}}"),
        false,
    )
}

// ---------------------------------------------------------------------------
// Plan validation.
// ---------------------------------------------------------------------------

pub(super) const HINT_INVALID_SCHEMA: &str = "candidate plan does not match the strict schema";

pub(super) const HINT_OUT_OF_BOUNDS: &str = "position is outside the frozen projection";

pub(super) const HINT_UNKNOWN_PLAYER: &str = "follow target is not online in this snapshot";

pub(super) const HINT_UNMINEABLE: &str = "target is not mineable in this snapshot";

pub(super) const HINT_UNKNOWN_BLOCK: &str = "block name is not in the place registry";

pub(super) const HINT_MISSING_ITEM: &str = "required place item is missing from inventory";

pub(super) const HINT_SNAPSHOT_MISMATCH: &str = "snapshot digest does not match the frozen view";
