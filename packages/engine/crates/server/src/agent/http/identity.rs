use super::*;

pub(super) fn decode_leased_with(
    fields: &[(&str, &Json)],
    lease_key: &str,
) -> Result<Json, ServerError> {
    let mut decoded = decode_base_ref(fields)?;
    uuid_value(field(fields, lease_key)?)?;
    decoded.extend_object(&[(lease_key, field(fields, lease_key)?.clone())]);
    Ok(decoded)
}

pub(super) fn decode_base_ref(fields: &[(&str, &Json)]) -> Result<Json, ServerError> {
    if field(fields, "contract_version")?.as_str() != AGENT_CONTRACT_VERSION {
        return Err(invalid_schema());
    }
    for name in ["request_id", "client_instance_id", "namespace_id"] {
        uuid_value(field(fields, name)?)?;
    }
    Ok(canonical(vec![
        (
            "contract_version",
            field(fields, "contract_version")?.clone(),
        ),
        ("request_id", field(fields, "request_id")?.clone()),
        (
            "client_instance_id",
            field(fields, "client_instance_id")?.clone(),
        ),
        ("namespace_id", field(fields, "namespace_id")?.clone()),
    ]))
}

pub(super) fn decode_leased_companion(fields: &[(&str, &Json)]) -> Result<Json, ServerError> {
    let mut decoded = decode_leased_with(fields, "lease_id")?;
    uuid_value(field(fields, "companion_id")?)?;
    positive_u64(field(fields, "memory_epoch")?)?;
    decoded.extend_object(&[
        ("companion_id", field(fields, "companion_id")?.clone()),
        ("memory_epoch", field(fields, "memory_epoch")?.clone()),
    ]);
    Ok(decoded)
}

pub(super) fn decode_plan_identity(fields: &[(&str, &Json)]) -> Result<Json, ServerError> {
    let mut decoded = decode_leased_with(fields, "lease_id")?;
    for name in ["run_id", "companion_id", "snapshot_id"] {
        uuid_value(field(fields, name)?)?;
    }
    positive_u64(field(fields, "generation")?)?;
    if !valid_sha256(field(fields, "snapshot_digest")?.as_str()) {
        return Err(invalid_schema());
    }
    for name in [
        "run_id",
        "companion_id",
        "generation",
        "snapshot_id",
        "snapshot_digest",
    ] {
        decoded.extend_object(&[(name, field(fields, name)?.clone())]);
    }
    Ok(decoded)
}

pub(super) fn decode_nonterminal_fact(value: &Json) -> Result<Json, ServerError> {
    let kind = value.get("kind").map(Json::as_str).unwrap_or_default();
    match kind {
        "start" | "first_arrival" | "idle" => {
            object_keys(value, &["kind"])?;
            Ok(value.clone())
        }
        "progress" => {
            object_keys(value, &["kind", "step_kind"])?;
            let step = value.get("step_kind").map(Json::as_str).unwrap_or_default();
            if step == "go_to" || step == "mine" || step == "place" {
                Ok(value.clone())
            } else {
                Err(invalid_schema())
            }
        }
        _ => Err(invalid_schema()),
    }
}

pub(super) fn decode_terminal_fact(value: &Json) -> Result<Json, ServerError> {
    let fields = object_keys(value, &["kind", "state", "reason"])?;
    if field(&fields, "kind")?.as_str() != "terminal" {
        return Err(invalid_schema());
    }
    let state = field(&fields, "state")?.as_str();
    let reason = field(&fields, "reason")?.as_str();
    let valid = match state {
        "completed" | "timed_out" | "stopped" => reason == "none",
        "failed" => matches!(
            reason,
            "planner_unavailable"
                | "invalid_plan"
                | "path_unreachable"
                | "world_changed"
                | "inventory_full"
        ),
        _ => false,
    };
    if valid {
        Ok(value.clone())
    } else {
        Err(invalid_schema())
    }
}

pub(super) const DIALOGUE_REQUEST_KEYS: &[&str] = &[
    "contract_version",
    "request_id",
    "client_instance_id",
    "namespace_id",
    "lease_id",
    "run_id",
    "companion_id",
    "generation",
    "memory_epoch",
    "deadline_unix_ms",
    "persona",
    "fact_node",
    "environment",
    "terminal",
];
