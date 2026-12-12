use super::*;

pub(super) fn decode_environment(value: &Json) -> Result<(), ServerError> {
    let fields = object_keys(value, &["exposed_blocks", "heights"])?;
    if !matches!(field(&fields, "exposed_blocks")?, Json::Array(_))
        || !matches!(field(&fields, "heights")?, Json::Array(_))
    {
        return Err(invalid_schema());
    }
    let blocks = field(&fields, "exposed_blocks")?.as_array();
    let heights = field(&fields, "heights")?.as_array();
    if blocks.len() > 256 || heights.len() > 1089 {
        return Err(invalid_schema());
    }
    for block in blocks {
        let block_fields = object_keys(block, &["position", "block_id"])?;
        let position = field(&block_fields, "position")?;
        let position_fields = object_keys(position, &["x", "y", "z"])?;
        let y = position_integer(field(&position_fields, "y")?)?;
        if !(-64..=319).contains(&y) {
            return Err(invalid_schema());
        }
        position_integer(field(&position_fields, "x")?)?;
        position_integer(field(&position_fields, "z")?)?;
        let block_id = field(&block_fields, "block_id")?
            .as_u64()
            .ok_or_else(invalid_schema)?;
        if block_id == 0 || block_id == 65535 || block_id > 65534 {
            return Err(invalid_schema());
        }
    }
    for height in heights {
        let height_fields = object_keys(height, &["x", "z", "height"])?;
        position_integer(field(&height_fields, "x")?)?;
        position_integer(field(&height_fields, "z")?)?;
        let value = match field(&height_fields, "height")? {
            Json::I64(value) => *value,
            Json::U64(value) => *value as i64,
            _ => return Err(invalid_schema()),
        };
        if !(-65..=319).contains(&value) {
            return Err(invalid_schema());
        }
    }
    Ok(())
}

pub(super) fn position_integer(value: &Json) -> Result<i64, ServerError> {
    match value {
        Json::I64(value) if *value >= i32::MIN as i64 && *value <= i32::MAX as i64 => Ok(*value),
        Json::U64(value) if *value <= i32::MAX as u64 => Ok(*value as i64),
        _ => Err(invalid_schema()),
    }
}

pub(super) fn decode_memory_state(value: &Json) -> Result<Json, ServerError> {
    let fields = object_keys(value, &["revision", "operation_id", "summary"])?;
    match field(&fields, "revision")? {
        Json::U64(0) => {
            if field(&fields, "operation_id")? != &Json::Null
                || field(&fields, "summary")?.as_str() != ""
            {
                return Err(invalid_schema());
            }
        }
        Json::U64(value) if *value > 0 => {
            uuid_value(field(&fields, "operation_id")?)?;
            if !valid_memory_text(field(&fields, "summary")?.as_str(), 2048) {
                return Err(invalid_schema());
            }
        }
        _ => return Err(invalid_schema()),
    }
    Ok(value.clone())
}

pub(super) fn decode_reconcile(
    value: &Json,
    mirror_key: &str,
    keys: &[&str],
) -> Result<Json, ServerError> {
    let fields = object_keys(value, keys)?;
    let mut decoded = decode_leased_with(&fields, "lease_id")?;
    uuid_value(field(&fields, "companion_id")?)?;
    positive_u64(field(&fields, "memory_epoch")?)?;
    let active = match field(&fields, "active")? {
        Json::Bool(flag) => *flag,
        _ => return Err(invalid_schema()),
    };
    let tombstone = field(&fields, "tombstone_operation_id")?;
    let mirror = field(&fields, mirror_key)?;
    if active {
        if tombstone != &Json::Null {
            return Err(invalid_schema());
        }
        decode_memory_state(mirror)?;
    } else {
        uuid_value(tombstone)?;
        if mirror != &Json::Null {
            return Err(invalid_schema());
        }
    }
    for name in [
        "companion_id",
        "memory_epoch",
        "active",
        "tombstone_operation_id",
        mirror_key,
    ] {
        decoded.extend_object(&[(name, field(&fields, name)?.clone())]);
    }
    Ok(decoded)
}

/// The plan place-block table, mirroring the MCP schema enum.
pub(super) const PLAN_BLOCKS: &[(&str, PlanBlock)] = &[
    ("brick", PlanBlock::Brick),
    ("chest", PlanBlock::Chest),
    ("clay", PlanBlock::Clay),
    ("cobblestone", PlanBlock::Cobblestone),
    ("dirt", PlanBlock::Dirt),
    ("furnace", PlanBlock::Furnace),
    ("glass", PlanBlock::Glass),
    ("grass", PlanBlock::Grass),
    ("gravel", PlanBlock::Gravel),
    ("iron_block", PlanBlock::IronBlock),
    ("leaves", PlanBlock::Leaves),
    ("light_block", PlanBlock::LightBlock),
    ("mossy_cobblestone", PlanBlock::MossyCobblestone),
    ("oak_log", PlanBlock::OakLog),
    ("oak_planks", PlanBlock::OakPlanks),
    ("roof_tile", PlanBlock::RoofTile),
    ("sand", PlanBlock::Sand),
    ("smooth_stone", PlanBlock::SmoothStone),
    ("snow_block", PlanBlock::SnowBlock),
    ("stone", PlanBlock::Stone),
    ("stone_brick", PlanBlock::StoneBrick),
    ("white_wool", PlanBlock::WhiteWool),
    ("workbench", PlanBlock::Workbench),
];
