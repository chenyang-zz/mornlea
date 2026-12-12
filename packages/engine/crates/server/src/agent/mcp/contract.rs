use super::*;

/// One frozen tool advertisement with its resolved schemas.
pub struct McpToolContract {
    pub name: String,
    pub input_schema: String,
    pub output_schema: String,
    pub canonical_limit: usize,
    pub domain_codes: Vec<String>,
    pub model_visible: bool,
    pub max_calls_per_run: Option<u32>,
}

/// The parsed frozen contract backing `tools/list` and dispatch.
pub struct McpContract {
    pub protocol_version: String,
    pub app_version: String,
    pub endpoint_path: String,
    pub stateless: bool,
    pub json_response: bool,
    pub sse: bool,
    pub sessions: bool,
    pub request_limit: usize,
    pub response_limit: usize,
    pub plan_limit: usize,
    pub tools: Vec<McpToolContract>,
}

/// Manifest order of the six tools; the fixed graph also calls the first and
/// last without model visibility.
const TOOL_ORDER: [&str; 6] = [
    "get_planning_context",
    "list_affordances",
    "inspect_inventory",
    "find_visible_blocks",
    "query_terrain",
    "validate_plan",
];

/// Canonical result caps in manifest order.
const TOOL_LIMITS: [usize; 6] = [
    24 * 1024,
    24 * 1024,
    8 * 1024,
    16 * 1024,
    16 * 1024,
    72 * 1024,
];

/// Domain result codes in manifest order.
const TOOL_DOMAIN_CODES: [&[&str]; 6] = [
    &[],
    &[],
    &[],
    &["unknown_block"],
    &["out_of_bounds"],
    &[
        "invalid_schema",
        "out_of_bounds",
        "unknown_player",
        "unmineable_target",
        "unknown_block",
        "missing_item",
        "snapshot_mismatch",
    ],
];

/// Model visibility in manifest order: the context and validator tools are
/// fixed graph calls, never model-visible.
const TOOL_MODEL_VISIBLE: [bool; 6] = [false, true, true, true, true, false];

/// Maximum calls per run in manifest order. The host enforces the validator
/// budget; the service only advertises it.
const TOOL_MAX_CALLS: [Option<u32>; 6] = [None, None, None, None, None, Some(2)];

/// Canonical result cap of one tool, or `None` for an unknown name.
pub fn tool_canonical_limit(name: &str) -> Option<usize> {
    TOOL_ORDER
        .iter()
        .position(|known| *known == name)
        .map(|index| TOOL_LIMITS[index])
}

/// Domain result codes of one tool, or `None` for an unknown name.
pub fn tool_domain_codes(name: &str) -> Option<&'static [&'static str]> {
    TOOL_ORDER
        .iter()
        .position(|known| *known == name)
        .map(|index| TOOL_DOMAIN_CODES[index])
}

/// Model visibility of one tool, or `None` for an unknown name.
pub fn tool_model_visible(name: &str) -> Option<bool> {
    TOOL_ORDER
        .iter()
        .position(|known| *known == name)
        .map(|index| TOOL_MODEL_VISIBLE[index])
}

/// Maximum calls per run of one tool, or `None` when unbounded or unknown.
pub fn tool_max_calls_per_run(name: &str) -> Option<u32> {
    TOOL_ORDER
        .iter()
        .position(|known| *known == name)
        .and_then(|index| TOOL_MAX_CALLS[index])
}

/// Loads the embedded manifest and schema, pins the frozen metadata, and
/// resolves every tool schema to a `$ref`-free object. Any drift fails
/// service construction instead of serving a partial contract.
pub fn load_contract() -> Result<McpContract, ServerError> {
    let manifest = JsonVal::parse(MANIFEST_JSON.as_bytes()).map_err(|_| invalid("mcp_manifest"))?;
    let schema = JsonVal::parse(SCHEMA_JSON.as_bytes()).map_err(|_| invalid("mcp_schema"))?;
    let string_field = |value: &JsonVal, key: &str| -> Result<String, ServerError> {
        value
            .get(key)
            .and_then(|field| field.as_str())
            .map(str::to_owned)
            .ok_or_else(|| invalid("mcp_manifest"))
    };
    if string_field(&manifest, "application_contract_version")? != MCP_APP_VERSION
        || string_field(&manifest, "mcp_protocol_version")? != MCP_PROTOCOL_VERSION
        || string_field(&manifest, "endpoint_path")? != MCP_ENDPOINT_PATH
    {
        return Err(invalid("mcp_manifest"));
    }
    let bool_field = |value: &JsonVal, key: &str| -> Result<bool, ServerError> {
        value
            .get(key)
            .and_then(|field| field.as_bool())
            .ok_or_else(|| invalid("mcp_manifest"))
    };
    let stateless = bool_field(&manifest, "stateless")?;
    let json_response = bool_field(&manifest, "json_response")?;
    let sse = bool_field(&manifest, "sse")?;
    let sessions = bool_field(&manifest, "sessions")?;
    if !stateless || !json_response || sse || sessions {
        return Err(invalid("mcp_manifest"));
    }
    let limits = manifest
        .get("limits")
        .ok_or_else(|| invalid("mcp_manifest"))?;
    let limit = |key: &str| -> Result<usize, ServerError> {
        limits
            .get(key)
            .and_then(|field| field.as_usize())
            .ok_or_else(|| invalid("mcp_manifest"))
    };
    let request_limit = limit("request_body_bytes")?;
    let response_limit = limit("wire_response_bytes")?;
    let plan_limit = limit("plan_input_bytes")?;
    if request_limit != MAX_MCP_REQUEST_BYTES
        || response_limit != MAX_MCP_RESPONSE_BYTES
        || plan_limit != MAX_PLAN_INPUT_BYTES
    {
        return Err(invalid("mcp_manifest"));
    }
    let defs = schema.get("$defs").ok_or_else(|| invalid("mcp_schema"))?;
    let manifest_tools = manifest
        .get("tools")
        .and_then(|tools| tools.as_array())
        .ok_or_else(|| invalid("mcp_manifest"))?;
    if manifest_tools.len() != TOOL_ORDER.len() {
        return Err(invalid("mcp_manifest"));
    }
    let mut tools = Vec::with_capacity(TOOL_ORDER.len());
    for (index, entry) in manifest_tools.iter().enumerate() {
        let name = string_field(entry, "name")?;
        if name != TOOL_ORDER[index] {
            return Err(invalid("mcp_manifest"));
        }
        let input_name = string_field(entry, "input_schema")?;
        let output_name = string_field(entry, "result_schema")?;
        let manifest_codes = entry
            .get("domain_result_codes")
            .and_then(|codes| codes.as_array())
            .ok_or_else(|| invalid("mcp_manifest"))?;
        let mut codes_text = Vec::with_capacity(manifest_codes.len());
        for code in manifest_codes {
            codes_text.push(
                code.as_str()
                    .ok_or_else(|| invalid("mcp_manifest"))?
                    .to_owned(),
            );
        }
        if codes_text != tool_domain_codes(&name).unwrap_or(&[]) {
            return Err(invalid("mcp_manifest"));
        }
        let canonical_limit = entry
            .get("canonical_result_bytes")
            .and_then(|field| field.as_usize())
            .ok_or_else(|| invalid("mcp_manifest"))?;
        if Some(canonical_limit) != tool_canonical_limit(&name) {
            return Err(invalid("mcp_manifest"));
        }
        let input_schema = resolve_schema(defs, &input_name)?;
        let output_schema = resolve_schema(defs, &output_name)?;
        if input_schema.get("type").and_then(|kind| kind.as_str()) != Some("object") {
            return Err(invalid("mcp_schema"));
        }
        tools.push(McpToolContract {
            input_schema: input_schema.write_sorted(),
            output_schema: output_schema.write_sorted(),
            canonical_limit,
            domain_codes: codes_text,
            model_visible: tool_model_visible(&name).unwrap_or(false),
            max_calls_per_run: tool_max_calls_per_run(&name),
            name,
        });
    }
    validate_place_enum(&tools)?;
    Ok(McpContract {
        protocol_version: MCP_PROTOCOL_VERSION.to_owned(),
        app_version: MCP_APP_VERSION.to_owned(),
        endpoint_path: MCP_ENDPOINT_PATH.to_owned(),
        stateless,
        json_response,
        sse,
        sessions,
        request_limit,
        response_limit,
        plan_limit,
        tools,
    })
}

/// Resolves one named definition, inlining `#/$defs/` references with cycle
/// detection. External references fail closed.
fn resolve_schema(defs: &JsonVal, name: &str) -> Result<JsonVal, ServerError> {
    let mut stack = vec![name.to_owned()];
    resolve_value(
        defs.get(name).ok_or_else(|| invalid("mcp_schema"))?,
        defs,
        &mut stack,
    )
}

fn resolve_value(
    value: &JsonVal,
    defs: &JsonVal,
    stack: &mut Vec<String>,
) -> Result<JsonVal, ServerError> {
    match value {
        JsonVal::Object(entries) if entries.len() == 1 && entries[0].0 == "$ref" => {
            let target = entries[0].1.as_str().ok_or_else(|| invalid("mcp_schema"))?;
            let name = target
                .strip_prefix("#/$defs/")
                .ok_or_else(|| invalid("mcp_schema"))?;
            if stack.contains(&name.to_owned()) {
                return Err(invalid("mcp_schema"));
            }
            stack.push(name.to_owned());
            let resolved = resolve_value(
                defs.get(name).ok_or_else(|| invalid("mcp_schema"))?,
                defs,
                stack,
            )?;
            stack.pop();
            Ok(resolved)
        }
        JsonVal::Object(entries) => {
            let mut resolved = Vec::with_capacity(entries.len());
            for (key, item) in entries {
                resolved.push((key.clone(), resolve_value(item, defs, stack)?));
            }
            Ok(JsonVal::Object(resolved))
        }
        JsonVal::Array(items) => {
            let mut resolved = Vec::with_capacity(items.len());
            for item in items {
                resolved.push(resolve_value(item, defs, stack)?);
            }
            Ok(JsonVal::Array(resolved))
        }
        JsonVal::Null | JsonVal::Bool(_) | JsonVal::Number(_) | JsonVal::Str(_) => {
            Ok(value.clone())
        }
    }
}

/// The `validate_plan` place enum must stay the fixed 23-name delivery set in
/// manifest order, matching the core canonical registry.
fn validate_place_enum(tools: &[McpToolContract]) -> Result<(), ServerError> {
    let validator = tools
        .iter()
        .find(|tool| tool.name == "validate_plan")
        .ok_or_else(|| invalid("mcp_schema"))?;
    let parsed =
        JsonVal::parse(validator.input_schema.as_bytes()).map_err(|_| invalid("mcp_schema"))?;
    let steps = parsed
        .get("properties")
        .and_then(|properties| properties.get("plan"))
        .and_then(|plan| plan.get("properties"))
        .and_then(|properties| properties.get("steps"))
        .and_then(|steps| steps.get("items"))
        .and_then(|items| items.get("oneOf"))
        .and_then(|one| one.as_array())
        .ok_or_else(|| invalid("mcp_schema"))?;
    let mut names = Vec::new();
    for branch in steps {
        let Some(values) = branch
            .get("properties")
            .and_then(|properties| properties.get("block"))
            .and_then(|block| block.get("enum"))
            .and_then(|values| values.as_array())
        else {
            continue;
        };
        for value in values {
            names.push(
                value
                    .as_str()
                    .ok_or_else(|| invalid("mcp_schema"))?
                    .to_owned(),
            );
        }
    }
    let want: Vec<String> = PLACE_TABLE
        .iter()
        .map(|(name, _, _)| (*name).to_owned())
        .collect();
    if names != want {
        return Err(invalid("mcp_schema"));
    }
    Ok(())
}
