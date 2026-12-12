use super::*;

/// Mirrors `knownAIFieldKeys`; anything else under `ai` only warns.
pub(super) const KNOWN_AI_FIELDS: [&str; 6] = [
    "companions",
    "agentService",
    "endpoint",
    "model",
    "apiKeyEnv",
    "taskTimeoutMinutes",
];
pub(super) const RETIRED_AI_FIELDS: [&str; 3] = ["endpoint", "model", "apiKeyEnv"];
/// Go `applyAI`. The group is only judged in depth when `companions` is a
/// non-empty array; otherwise everything but the object shape and key
/// collisions is ignored, retired keys included, and no [`AiConfig`] is
/// frozen. Acceptance is unchanged from validation-only decoding.
pub(in crate::runtime::config) fn validate_ai(
    raw: &JsonValue,
    env_is_set: &dyn Fn(&str) -> bool,
    warnings: &mut Vec<ConfigWarning>,
) -> Result<Option<AiConfig>, ConfigError> {
    let empty = JsonObject::default();
    let fields = match raw {
        JsonValue::Null => &empty,
        JsonValue::Object(fields) => fields,
        other => {
            return Err(invalid(
                "ai",
                format!("must be an object, got {}", other.kind()),
            ));
        }
    };
    reject_case_fold_collisions(fields, "ai")?;
    for (key, _) in fields.map_entries() {
        if !KNOWN_AI_FIELDS
            .iter()
            .any(|known| go_equal_fold(key, known))
        {
            warnings.push(ConfigWarning::UnknownField {
                field: format!("ai.{key}"),
            });
        }
    }
    let mut retired = Vec::new();
    for key in RETIRED_AI_FIELDS {
        if lookup(fields, key, "ai")?.is_some() {
            retired.push(format!("ai.{key}"));
        }
    }
    let warn_retired = |warnings: &mut Vec<ConfigWarning>| {
        for field in &retired {
            warnings.push(ConfigWarning::RetiredFieldIgnored {
                field: field.clone(),
            });
        }
    };
    let entries = match lookup(fields, "companions", "ai")? {
        None | Some(JsonValue::Null) => {
            warn_retired(warnings);
            return Ok(None);
        }
        Some(JsonValue::Array(entries)) => entries,
        Some(other) => {
            return Err(invalid(
                "ai.companions",
                format!("must be an array, got {}", other.kind()),
            ));
        }
    };
    if entries.is_empty() {
        warn_retired(warnings);
        return Ok(None);
    }

    let mut endpoint = String::new();
    let mut api_key_env = String::new();
    if let Some(raw) = lookup(fields, "agentService", "ai")? {
        let service = match raw {
            JsonValue::Null => &empty,
            JsonValue::Object(service) => service,
            other => {
                return Err(invalid(
                    "ai.agentService",
                    format!("must be an object, got {}", other.kind()),
                ));
            }
        };
        reject_case_fold_collisions(service, "ai.agentService")?;
        for (key, _) in service.map_entries() {
            if !go_equal_fold(key, "endpoint") && !go_equal_fold(key, "apiKeyEnv") {
                warnings.push(ConfigWarning::UnknownField {
                    field: format!("ai.agentService.{key}"),
                });
            }
        }
        if let Some(raw) = lookup(service, "endpoint", "ai.agentService")? {
            go_string_into(raw, "ai.agentService.endpoint", &mut endpoint)?;
        }
        if let Some(raw) = lookup(service, "apiKeyEnv", "ai.agentService")? {
            go_string_into(raw, "ai.agentService.apiKeyEnv", &mut api_key_env)?;
        }
    }
    // Mirrors `companion.TaskTimeoutDefaultMinutes`, used when the key is absent.
    let mut task_timeout_minutes = TaskTimeoutMinutes::DEFAULT;
    if let Some(raw) = lookup(fields, "taskTimeoutMinutes", "ai")? {
        // Null leaves the zero value, which the range check then refuses.
        let minutes = super::go_int(raw, "ai.taskTimeoutMinutes")?.unwrap_or(0);
        if !TASK_TIMEOUT_MINUTES.contains(&minutes) {
            return Err(invalid(
                "ai.taskTimeoutMinutes",
                format!("{minutes} is outside 1..60"),
            ));
        }
        task_timeout_minutes = u32::try_from(minutes)
            .ok()
            .and_then(|minutes| TaskTimeoutMinutes::try_new(minutes).ok())
            .ok_or_else(|| invalid("ai.taskTimeoutMinutes", "overflow"))?;
    }

    let mut definitions = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let path = format!("ai.companions[{index}]");
        let entry_fields = match entry {
            JsonValue::Null => &empty,
            JsonValue::Object(entry_fields) => entry_fields,
            other => {
                return Err(invalid(
                    path,
                    format!("must be an object, got {}", other.kind()),
                ));
            }
        };
        reject_case_fold_collisions(entry_fields, &path)?;
        for (key, _) in entry_fields.map_entries() {
            if !["id", "name", "persona"]
                .iter()
                .any(|known| go_equal_fold(key, known))
            {
                warnings.push(ConfigWarning::UnknownField {
                    field: format!("{path}.{key}"),
                });
            }
        }
        // `companion.ID` is a `TextUnmarshaler`: strings must parse, null
        // leaves the zero ID, and any other JSON kind is a type error.
        let mut id = None;
        if let Some(raw) = lookup(entry_fields, "id", &path)? {
            match raw {
                JsonValue::Null => {}
                JsonValue::String(text) => match parse_uuid_v4(text) {
                    Some(parsed) => id = Some(parsed),
                    None => {
                        return Err(invalid(
                            format!("{path}.id"),
                            "must be lowercase UUIDv4 text",
                        ));
                    }
                },
                other => {
                    return Err(invalid(
                        format!("{path}.id"),
                        format!("must be a string, got {}", other.kind()),
                    ));
                }
            }
        }
        let mut name = String::new();
        if let Some(raw) = lookup(entry_fields, "name", &path)? {
            go_string_into(raw, &format!("{path}.name"), &mut name)?;
        }
        let mut persona = String::new();
        if let Some(raw) = lookup(entry_fields, "persona", &path)? {
            go_string_into(raw, &format!("{path}.persona"), &mut persona)?;
        }
        definitions.push((id, name));
    }

    // `companion.ValidateDefinitions`.
    if definitions.len() > MAX_ACTIVE_COMPANIONS {
        return Err(invalid(
            "ai.companions",
            format!(
                "{} definitions exceed {MAX_ACTIVE_COMPANIONS}",
                definitions.len()
            ),
        ));
    }
    let mut seen_ids = Vec::new();
    let mut seen_names: Vec<&str> = Vec::new();
    let mut frozen = Vec::with_capacity(definitions.len());
    for (index, (id, name)) in definitions.iter().enumerate() {
        let Some(id) = id else {
            return Err(invalid(format!("ai.companions[{index}].id"), "invalid"));
        };
        if seen_ids.contains(id) {
            return Err(invalid(format!("ai.companions[{index}].id"), "duplicate"));
        }
        if !valid_companion_name(name) {
            return Err(invalid(
                format!("ai.companions[{index}].name"),
                "must be canonical, 1..32 runes, at most 128 bytes, no whitespace or control",
            ));
        }
        if seen_names.contains(&name.as_str()) {
            return Err(invalid(format!("ai.companions[{index}].name"), "duplicate"));
        }
        seen_ids.push(*id);
        seen_names.push(name);
        // Both constructors enforce the rules checked above, so refusal here
        // is an internal disagreement and stays a hard error.
        let id = CompanionId::try_from_bytes(*id)
            .map_err(|_| invalid(format!("ai.companions[{index}].id"), "invalid"))?;
        let name = CompanionName::try_from_canonical(name.clone())
            .map_err(|_| invalid(format!("ai.companions[{index}].name"), "invalid"))?;
        frozen.push((id, name));
    }
    if !retired.is_empty() {
        return Err(invalid(
            "ai",
            format!(
                "{} retired; move the Agent address and credentials to ai.agentService",
                retired.join(", ")
            ),
        ));
    }
    if !valid_agent_endpoint(&endpoint) {
        return Err(invalid(
            "ai.agentService.endpoint",
            "must be an http URL on a loopback IP literal without userinfo, query or fragment",
        ));
    }
    if api_key_env.is_empty() {
        return Err(invalid("ai.agentService.apiKeyEnv", "missing"));
    }
    if !env_is_set(&api_key_env) {
        return Err(invalid(
            "ai.agentService.apiKeyEnv",
            "names an empty environment variable",
        ));
    }
    Ok(Some(AiConfig {
        companions: frozen,
        endpoint,
        api_key_env,
        task_timeout_minutes,
    }))
}
/// Go `json.Unmarshal` into `string`: null keeps the previous value.
pub(super) fn go_string_into(
    raw: &JsonValue,
    field: &str,
    slot: &mut String,
) -> Result<(), ConfigError> {
    match raw {
        JsonValue::Null => Ok(()),
        JsonValue::String(text) => {
            slot.clone_from(text);
            Ok(())
        }
        other => Err(invalid(
            field,
            format!("must be a string, got {}", other.kind()),
        )),
    }
}
/// Go `rejectCaseFoldCollisions`: distinct map keys whose `strings.ToLower`
/// forms collide are refused, unknown keys included.
pub(super) fn reject_case_fold_collisions(
    fields: &JsonObject,
    path: &str,
) -> Result<(), ConfigError> {
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    for (key, _) in fields.map_entries() {
        if let Some(existing) = seen.insert(go_to_lower(key), key) {
            return Err(invalid(
                path,
                format!("keys {existing:?} and {key:?} collide by case"),
            ));
        }
    }
    Ok(())
}
/// Go `core.ParsePlayerID` plus `Valid`: canonical lowercase UUIDv4 text.
pub(super) fn parse_uuid_v4(text: &str) -> Option<[u8; 16]> {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return None;
    }
    let mut id = [0_u8; 16];
    let mut nibbles = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        if matches!(index, 8 | 13 | 18 | 23) {
            if byte != b'-' {
                return None;
            }
            continue;
        }
        let nibble = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            _ => return None,
        };
        id[nibbles / 2] |= nibble << if nibbles % 2 == 0 { 4 } else { 0 };
        nibbles += 1;
    }
    let valid = id != [0; 16] && id[6] >> 4 == 4 && id[8] & 0xc0 == 0x80;
    valid.then_some(id)
}
/// Go `companion.ValidateName`: the name must equal its trimmed form, so with
/// the whitespace ban it reduces to no whitespace, no control characters,
/// 1..32 runes and at most 128 bytes. The domain constructor owns that rule,
/// so the frozen definition and the accepted file can never disagree.
pub(super) fn valid_companion_name(name: &str) -> bool {
    CompanionName::try_from_canonical(name.to_owned()).is_ok()
}
/// Go `AgentServiceSettings.Validate` endpoint rules. The Agent wire owns
/// the one parser, so every endpoint this file accepts also constructs the
/// wire with Go's dial address, `Host` header, and request target.
pub(in crate::runtime::config) fn valid_agent_endpoint(endpoint: &str) -> bool {
    AgentEndpoint::parse(endpoint).is_ok()
}
