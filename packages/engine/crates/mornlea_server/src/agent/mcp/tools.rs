use super::*;

// ---------------------------------------------------------------------------
// Tool execution.
// ---------------------------------------------------------------------------

/// Successful tool run: canonical bytes that serve as both the text content
/// and the structured content. `domain_failure` marks a normal
/// code-and-hint refusal, which still answers with `isError: false`.
pub struct ToolSuccess {
    pub canonical: Vec<u8>,
    pub domain_failure: bool,
}

/// Tool failure classes: invalid input and oversized results become
/// `isError: true` tool results, while unavailability aborts the request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolFault {
    InvalidInput,
    TooLarge,
    Unavailable,
}

/// Tool runner seam behind the MCP dispatcher. The production runner is
/// [`FrozenTools`]; tests inject counting, gated, or fixed doubles.
pub trait PlanningTools: Send + Sync {
    fn execute(
        &self,
        lease: &SnapshotLease,
        tool: &str,
        input: &[u8],
    ) -> Result<ToolSuccess, ToolFault>;
}

/// The six frozen planning tools over one lease's deep-copy snapshot.
pub struct FrozenTools;

impl PlanningTools for FrozenTools {
    fn execute(
        &self,
        lease: &SnapshotLease,
        tool: &str,
        input: &[u8],
    ) -> Result<ToolSuccess, ToolFault> {
        lease.checkpoint().map_err(|_| ToolFault::Unavailable)?;
        let outcome = match tool {
            "get_planning_context" => context_tool(lease, input),
            "list_affordances" => affordances_tool(lease, input),
            "inspect_inventory" => inventory_tool(lease, input),
            "find_visible_blocks" => find_blocks_tool(lease, input),
            "query_terrain" => terrain_tool(lease, input),
            "validate_plan" => validate_plan_tool(lease, input),
            _ => return Err(ToolFault::InvalidInput),
        }?;
        lease.checkpoint().map_err(|_| ToolFault::Unavailable)?;
        Ok(outcome)
    }
}

pub(super) fn tool_checkpoint(lease: &SnapshotLease) -> Result<(), ToolFault> {
    lease.checkpoint().map_err(|_| ToolFault::Unavailable)
}

fn finish_tool(
    lease: &SnapshotLease,
    name: &str,
    canonical: Vec<u8>,
    domain_failure: bool,
) -> Result<ToolSuccess, ToolFault> {
    let limit = tool_canonical_limit(name).ok_or(ToolFault::InvalidInput)?;
    if canonical.len() > limit {
        return Err(ToolFault::TooLarge);
    }
    tool_checkpoint(lease)?;
    Ok(ToolSuccess {
        canonical,
        domain_failure,
    })
}

pub(super) fn text_valid(value: &str, max_bytes: usize, require_non_empty: bool) -> bool {
    value.len() <= max_bytes
        && !value.chars().any(|ch| ch.is_control())
        && (!require_non_empty || !value.trim().is_empty())
}

pub(super) fn strict_object(
    input: &[u8],
    allowed: &[&str],
) -> Result<HashMap<String, JsonVal>, ToolFault> {
    let value = JsonVal::parse(input).map_err(|_| ToolFault::InvalidInput)?;
    let entries = value.as_object().ok_or(ToolFault::InvalidInput)?;
    let mut fields = HashMap::with_capacity(entries.len());
    for (key, item) in entries {
        if !allowed.contains(&key.as_str()) {
            return Err(ToolFault::InvalidInput);
        }
        if fields.insert(key.clone(), item.clone()).is_some() {
            return Err(ToolFault::InvalidInput);
        }
    }
    Ok(fields)
}

pub(super) fn uuid_text(bytes: [u8; 16]) -> String {
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// Canonical bytes of one already-shaped value with the tool bound applied.
pub(super) fn encode_tool(
    lease: &SnapshotLease,
    name: &str,
    body: &str,
    domain_failure: bool,
) -> Result<ToolSuccess, ToolFault> {
    tool_checkpoint(lease)?;
    let canonical = JsonVal::parse(body.as_bytes())
        .map(|value| value.write_sorted().into_bytes())
        .map_err(|_| ToolFault::Unavailable)?;
    finish_tool(lease, name, canonical, domain_failure)
}

fn go_float(value: f32) -> Result<String, ToolFault> {
    crate::agent::snapshot::go_float_text(value).map_err(|_| ToolFault::Unavailable)
}

fn context_tool(lease: &SnapshotLease, input: &[u8]) -> Result<ToolSuccess, ToolFault> {
    if !strict_object(input, &[])?.is_empty() {
        return Err(ToolFault::InvalidInput);
    }
    tool_checkpoint(lease)?;
    let snapshot = lease.snapshot();
    let mut out = String::from("{\"chunk_revisions\":[");
    for (index, revision) in snapshot.chunk_revisions.iter().enumerate() {
        tool_checkpoint(lease)?;
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"revision\":{},\"x\":{},\"z\":{}}}",
            revision.revision,
            revision.pos.x(),
            revision.pos.z()
        ));
    }
    let issuer = &snapshot.issuer;
    let issuer_position = issuer.position.get();
    let companion = &snapshot.companion;
    let companion_position = companion.position.get();
    out.push_str(&format!(
        "],\"companion\":{{\"companion_id\":\"{}\",\"pitch\":{},\"position\":[{},{},{}],\"task_status\":",
        uuid_text(companion.companion_id.bytes()),
        go_float(companion.look.pitch())?,
        go_float(companion_position[0])?,
        go_float(companion_position[1])?,
        go_float(companion_position[2])?,
    ));
    let mut escaped = Vec::new();
    write_string(&mut escaped, companion.task_status.as_str());
    out.push_str(std::str::from_utf8(&escaped).map_err(|_| ToolFault::Unavailable)?);
    out.push_str(&format!(
        ",\"yaw\":{}}},\"instruction\":",
        go_float(companion.look.yaw())?
    ));
    let mut escaped = Vec::new();
    write_string(&mut escaped, snapshot.instruction.as_str());
    out.push_str(std::str::from_utf8(&escaped).map_err(|_| ToolFault::Unavailable)?);
    out.push_str(&format!(
        ",\"issuer\":{{\"look_hit\":{}",
        match issuer.look_hit {
            Some(hit) => format!("{{\"x\":{},\"y\":{},\"z\":{}}}", hit.x(), hit.y(), hit.z()),
            None => "null".to_owned(),
        }
    ));
    out.push_str(&format!(
        ",\"pitch\":{},\"player_id\":\"{}\",\"position\":[{},{},{}],\"yaw\":{}}}",
        go_float(issuer.look.pitch())?,
        uuid_text(issuer.player_id.bytes()),
        go_float(issuer_position[0])?,
        go_float(issuer_position[1])?,
        go_float(issuer_position[2])?,
        go_float(issuer.look.yaw())?,
    ));
    out.push_str(&format!(
        ",\"snapshot_digest\":\"{}\",\"world_time_ticks\":{}}}",
        lease.digest_hex(),
        snapshot.world_time_ticks
    ));
    encode_tool(lease, "get_planning_context", &out, false)
}

fn affordances_tool(lease: &SnapshotLease, input: &[u8]) -> Result<ToolSuccess, ToolFault> {
    if !strict_object(input, &[])?.is_empty() {
        return Err(ToolFault::InvalidInput);
    }
    tool_checkpoint(lease)?;
    let snapshot = lease.snapshot();
    let mut players = String::from("[");
    for (index, player) in snapshot.online_players.iter().enumerate() {
        tool_checkpoint(lease)?;
        if index > 0 {
            players.push(',');
        }
        let position = player.position.get();
        players.push_str(&format!(
            "{{\"player_id\":\"{}\",\"position\":[{},{},{}]}}",
            uuid_text(player.player_id.bytes()),
            go_float(position[0])?,
            go_float(position[1])?,
            go_float(position[2])?,
        ));
    }
    players.push(']');
    let mut blocks: Vec<String> = Vec::with_capacity(snapshot.exposed_blocks.len());
    for block in &snapshot.exposed_blocks {
        tool_checkpoint(lease)?;
        let name = block_name(block.block_id).ok_or(ToolFault::Unavailable)?;
        let (semantics, drop) = mine_description(block.block_id);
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
        blocks.push(format!(
            "{{\"block_id\":{},\"block_name\":\"{name}\",\"drop_item\":{drop_text},\"mine_semantics\":\"{semantics}\",\"position\":{{\"x\":{},\"y\":{},\"z\":{}}}}}",
            block.block_id,
            block.position.x(),
            block.position.y(),
            block.position.z(),
        ));
    }
    // Longest coordinate-ordered complete prefix that fits the manifest cap;
    // an empty source still encodes, while a source whose first item alone
    // overflows is a hard failure.
    let prefix = bounded_prefix(lease, &players, &blocks)?;
    let mut out = String::from("{\"online_players\":");
    out.push_str(&players);
    out.push_str(",\"step_kinds\":[\"go_to\",\"follow\",\"mine\",\"place\"],\"visible_blocks\":[");
    out.push_str(&prefix.join(","));
    out.push_str("]}");
    encode_tool(lease, "list_affordances", &out, false)
}

fn bounded_prefix(
    lease: &SnapshotLease,
    players: &str,
    blocks: &[String],
) -> Result<Vec<String>, ToolFault> {
    let limit = tool_canonical_limit("list_affordances").ok_or(ToolFault::InvalidInput)?;
    let fits = |count: usize| -> Result<bool, ToolFault> {
        tool_checkpoint(lease)?;
        let mut candidate = String::from("{\"online_players\":");
        candidate.push_str(players);
        candidate.push_str(
            ",\"step_kinds\":[\"go_to\",\"follow\",\"mine\",\"place\"],\"visible_blocks\":[",
        );
        candidate.push_str(&blocks[..count].join(","));
        candidate.push_str("]}");
        let canonical = JsonVal::parse(candidate.as_bytes())
            .map(|value| value.write_sorted())
            .map_err(|_| ToolFault::Unavailable)?;
        tool_checkpoint(lease)?;
        Ok(canonical.len() <= limit)
    };
    if blocks.is_empty() {
        if !fits(0)? {
            return Err(ToolFault::TooLarge);
        }
        return Ok(Vec::new());
    }
    if !fits(1)? {
        return Err(ToolFault::TooLarge);
    }
    let (mut low, mut high) = (1usize, blocks.len() + 1);
    while low < high {
        let middle = low + (high - low) / 2;
        if fits(middle)? {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    Ok(blocks[..low - 1].to_vec())
}

fn inventory_tool(lease: &SnapshotLease, input: &[u8]) -> Result<ToolSuccess, ToolFault> {
    let fields = strict_object(input, &["offset", "limit"])?;
    let offset = fields
        .get("offset")
        .and_then(|value| value.as_i64())
        .ok_or(ToolFault::InvalidInput)?;
    let limit = fields
        .get("limit")
        .and_then(|value| value.as_i64())
        .ok_or(ToolFault::InvalidInput)?;
    if !(0..=35).contains(&offset) || !(1..=36).contains(&limit) {
        return Err(ToolFault::InvalidInput);
    }
    let end = (offset + limit).min(36);
    let mut slots = String::from("[");
    let mut first = true;
    for slot in offset..end {
        tool_checkpoint(lease)?;
        let stack = lease.snapshot().companion.inventory[slot as usize];
        if stack.item == 0 {
            continue;
        }
        let name = item_name(stack.item).ok_or(ToolFault::Unavailable)?;
        if !first {
            slots.push(',');
        }
        first = false;
        slots.push_str(&format!(
            "{{\"count\":{},\"item\":\"{name}\",\"slot\":{slot}}}",
            stack.count
        ));
    }
    slots.push(']');
    encode_tool(
        lease,
        "inspect_inventory",
        &format!("{{\"slots\":{slots}}}"),
        false,
    )
}
