use super::*;

fn validator_failure(
    lease: &SnapshotLease,
    code: &str,
    hint: &str,
) -> Result<ToolSuccess, ToolFault> {
    let hint = if hint.is_empty() || hint.len() > 256 {
        "candidate plan was rejected"
    } else {
        hint
    };
    let mut escaped = Vec::new();
    write_string(&mut escaped, hint);
    let hint_text = std::str::from_utf8(&escaped).map_err(|_| ToolFault::Unavailable)?;
    encode_tool(
        lease,
        "validate_plan",
        &format!("{{\"accepted\":false,\"code\":\"{code}\",\"hint\":{hint_text}}}"),
        true,
    )
}

struct WireStep {
    kind: String,
    x: Option<i64>,
    y: Option<i64>,
    z: Option<i64>,
    block: Option<String>,
    player_id: Option<String>,
    appeared: Vec<String>,
}

impl WireStep {
    fn has(&self, field: &str) -> bool {
        self.appeared.iter().any(|known| known == field)
    }
}

enum DecodedStep {
    GoTo { x: i32, y: i32, z: i32 },
    Mine { x: i32, y: i32, z: i32 },
    Place { x: i32, y: i32, z: i32, block: u16 },
    Follow { player: [u8; 16] },
}

fn decode_wire_step(step: &JsonVal) -> Result<WireStep, ToolFault> {
    let entries = step.as_object().ok_or(ToolFault::InvalidInput)?;
    let mut wire = WireStep {
        kind: String::new(),
        x: None,
        y: None,
        z: None,
        block: None,
        player_id: None,
        appeared: Vec::with_capacity(entries.len()),
    };
    for (key, value) in entries {
        wire.appeared.push(key.clone());
        match key.as_str() {
            "kind" => {
                if !value.is_null() {
                    wire.kind = value.as_str().ok_or(ToolFault::InvalidInput)?.to_owned();
                }
            }
            "x" => wire.x = decode_wire_int(value)?,
            "y" => wire.y = decode_wire_int(value)?,
            "z" => wire.z = decode_wire_int(value)?,
            "block" => {
                wire.block = if value.is_null() {
                    None
                } else {
                    Some(value.as_str().ok_or(ToolFault::InvalidInput)?.to_owned())
                };
            }
            "player_id" => {
                wire.player_id = if value.is_null() {
                    None
                } else {
                    Some(value.as_str().ok_or(ToolFault::InvalidInput)?.to_owned())
                };
            }
            _ => return Err(ToolFault::InvalidInput),
        }
    }
    Ok(wire)
}

fn decode_wire_int(value: &JsonVal) -> Result<Option<i64>, ToolFault> {
    if value.is_null() {
        return Ok(None);
    }
    value.as_i64().map(Some).ok_or(ToolFault::InvalidInput)
}

fn narrow_position(value: i64) -> Result<i32, ToolFault> {
    i32::try_from(value).map_err(|_| ToolFault::InvalidInput)
}

fn decode_plan_step(step: &WireStep) -> Result<DecodedStep, ToolFault> {
    match step.kind.as_str() {
        "go_to" | "mine" => {
            if step.has("block") || step.has("player_id") {
                return Err(ToolFault::InvalidInput);
            }
            let (x, y, z) = (
                step.x.ok_or(ToolFault::InvalidInput)?,
                step.y.ok_or(ToolFault::InvalidInput)?,
                step.z.ok_or(ToolFault::InvalidInput)?,
            );
            let (x, y, z) = (
                narrow_position(x)?,
                narrow_position(y)?,
                narrow_position(z)?,
            );
            if step.kind == "mine" {
                Ok(DecodedStep::Mine { x, y, z })
            } else {
                Ok(DecodedStep::GoTo { x, y, z })
            }
        }
        "place" => {
            if step.has("player_id") {
                return Err(ToolFault::InvalidInput);
            }
            let (x, y, z) = (
                narrow_position(step.x.ok_or(ToolFault::InvalidInput)?)?,
                narrow_position(step.y.ok_or(ToolFault::InvalidInput)?)?,
                narrow_position(step.z.ok_or(ToolFault::InvalidInput)?)?,
            );
            if !step.has("block") || step.block.is_none() {
                return Err(ToolFault::InvalidInput);
            }
            let (block, _) = place_entry(step.block.as_deref().unwrap_or_default())
                .ok_or(ToolFault::InvalidInput)?;
            Ok(DecodedStep::Place { x, y, z, block })
        }
        "follow" => {
            if step.has("x") || step.has("y") || step.has("z") || step.has("block") {
                return Err(ToolFault::InvalidInput);
            }
            if !step.has("player_id") || step.player_id.is_none() {
                return Err(ToolFault::InvalidInput);
            }
            let bytes = crate::agent::http::parse_canonical_uuid(
                step.player_id.as_deref().unwrap_or_default(),
            )
            .ok_or(ToolFault::InvalidInput)?;
            Ok(DecodedStep::Follow { player: bytes })
        }
        _ => Err(ToolFault::InvalidInput),
    }
}

pub(super) fn validate_plan_tool(
    lease: &SnapshotLease,
    input: &[u8],
) -> Result<ToolSuccess, ToolFault> {
    if input.len() > MAX_PLAN_INPUT_BYTES {
        return validator_failure(lease, "invalid_schema", HINT_INVALID_SCHEMA);
    }
    let fields = strict_object(input, &["plan"])?;
    let Some(plan) = fields.get("plan").filter(|value| !value.is_null()) else {
        return validator_failure(lease, "invalid_schema", HINT_INVALID_SCHEMA);
    };
    tool_checkpoint(lease)?;
    let canonical = JsonVal::parse(input).map_err(|_| ToolFault::InvalidInput)?;
    if canonical.write_sorted().len() > MAX_PLAN_INPUT_BYTES {
        return validator_failure(lease, "invalid_schema", HINT_INVALID_SCHEMA);
    }
    tool_checkpoint(lease)?;
    let Some(entries) = plan.as_object() else {
        return validator_failure(lease, "invalid_schema", HINT_INVALID_SCHEMA);
    };
    if entries
        .iter()
        .any(|(key, _)| key != "summary" && key != "steps")
    {
        return validator_failure(lease, "invalid_schema", HINT_INVALID_SCHEMA);
    }
    let summary = plan
        .get("summary")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if !text_valid(summary, 512, true) {
        return validator_failure(lease, "invalid_schema", HINT_INVALID_SCHEMA);
    }
    let steps = plan
        .get("steps")
        .and_then(|value| value.as_array())
        .unwrap_or(&[]);
    if steps.is_empty() || steps.len() > 5000 {
        return validator_failure(lease, "invalid_schema", HINT_INVALID_SCHEMA);
    }
    let mut decoded = Vec::with_capacity(steps.len());
    for step in steps {
        tool_checkpoint(lease)?;
        let wire = match decode_wire_step(step) {
            Ok(wire) => wire,
            Err(_) => return validator_failure(lease, "invalid_schema", HINT_INVALID_SCHEMA),
        };
        // A fully addressed place step with an unknown block name is a domain
        // refusal; every other place shape error is a schema violation.
        if wire.kind == "place"
            && wire.x.is_some()
            && wire.y.is_some()
            && wire.z.is_some()
            && wire.block.is_some()
            && !wire.has("player_id")
            && place_entry(wire.block.as_deref().unwrap_or_default()).is_none()
        {
            return validator_failure(lease, "unknown_block", HINT_UNKNOWN_BLOCK);
        }
        match decode_plan_step(&wire) {
            Ok(step) => {
                // Coordinate steps outside the world span are domain
                // refusals, matching the planner's out-of-bounds code.
                let y = match step {
                    DecodedStep::GoTo { y, .. }
                    | DecodedStep::Mine { y, .. }
                    | DecodedStep::Place { y, .. } => Some(y),
                    DecodedStep::Follow { .. } => None,
                };
                if y.is_some_and(|y| !(BLOCK_Y_MIN..BLOCK_Y_MAX).contains(&y)) {
                    return validator_failure(lease, "out_of_bounds", HINT_OUT_OF_BOUNDS);
                }
                decoded.push(step);
            }
            Err(_) => return validator_failure(lease, "invalid_schema", HINT_INVALID_SCHEMA),
        }
    }
    // Structural sequence check: follow may only close the plan.
    for (index, step) in decoded.iter().enumerate() {
        tool_checkpoint(lease)?;
        if matches!(step, DecodedStep::Follow { .. }) && index + 1 != decoded.len() {
            return validator_failure(lease, "invalid_schema", HINT_INVALID_SCHEMA);
        }
    }
    tool_checkpoint(lease)?;
    // A corrupt frozen view reports a mismatch; cancellation aborts through
    // the checkpoints above instead.
    let expected = lease.digest();
    let actual = match canonical_snapshot_digest(lease.snapshot()) {
        Ok((_, digest)) => digest,
        Err(_) => return validator_failure(lease, "snapshot_mismatch", HINT_SNAPSHOT_MISMATCH),
    };
    if !constant_time_eq(&expected, &actual) {
        return validator_failure(lease, "snapshot_mismatch", HINT_SNAPSHOT_MISMATCH);
    }
    tool_checkpoint(lease)?;
    let snapshot = lease.snapshot();
    for step in &decoded {
        tool_checkpoint(lease)?;
        match step {
            DecodedStep::Follow { player } => {
                let online = snapshot
                    .online_players
                    .iter()
                    .any(|entry| entry.player_id.bytes() == *player);
                if !online {
                    return validator_failure(lease, "unknown_player", HINT_UNKNOWN_PLAYER);
                }
            }
            DecodedStep::Mine { x, y, z } => {
                let Some((block, _)) = terrain_lookup(lease, *x, *y, *z) else {
                    return validator_failure(lease, "out_of_bounds", HINT_OUT_OF_BOUNDS);
                };
                if !mineable_block(block) {
                    return validator_failure(lease, "unmineable_target", HINT_UNMINEABLE);
                }
            }
            DecodedStep::Place { block, .. } => {
                let name = block_name(*block).ok_or(ToolFault::Unavailable)?;
                let (_, item) = place_entry(name).ok_or(ToolFault::Unavailable)?;
                let holds = snapshot
                    .companion
                    .inventory
                    .iter()
                    .any(|stack| stack.item == item && stack.count >= 1);
                if !holds {
                    return validator_failure(lease, "missing_item", HINT_MISSING_ITEM);
                }
            }
            DecodedStep::GoTo { .. } => {}
        }
    }
    let mut plan_out = String::from("{\"accepted\":true,\"plan\":{\"steps\":[");
    for (index, step) in decoded.iter().enumerate() {
        tool_checkpoint(lease)?;
        if index > 0 {
            plan_out.push(',');
        }
        match step {
            DecodedStep::GoTo { x, y, z } => {
                plan_out.push_str(&format!(
                    "{{\"kind\":\"go_to\",\"x\":{x},\"y\":{y},\"z\":{z}}}"
                ));
            }
            DecodedStep::Mine { x, y, z } => {
                plan_out.push_str(&format!(
                    "{{\"kind\":\"mine\",\"x\":{x},\"y\":{y},\"z\":{z}}}"
                ));
            }
            DecodedStep::Place { x, y, z, block } => {
                let name = block_name(*block).ok_or(ToolFault::Unavailable)?;
                plan_out.push_str(&format!(
                    "{{\"block\":\"{name}\",\"kind\":\"place\",\"x\":{x},\"y\":{y},\"z\":{z}}}"
                ));
            }
            DecodedStep::Follow { player } => {
                plan_out.push_str(&format!(
                    "{{\"kind\":\"follow\",\"player_id\":\"{}\"}}",
                    uuid_text(*player)
                ));
            }
        }
    }
    let mut escaped = Vec::new();
    write_string(&mut escaped, summary);
    let summary_text = std::str::from_utf8(&escaped).map_err(|_| ToolFault::Unavailable)?;
    plan_out.push_str(&format!(
        "],\"summary\":{summary_text}}},\"snapshot_digest\":\"{}\"}}",
        lease.digest_hex()
    ));
    encode_tool(lease, "validate_plan", &plan_out, false)
}
