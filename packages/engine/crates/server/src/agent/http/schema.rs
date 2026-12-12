use super::*;

// ---------------------------------------------------------------------------
// Closed-schema decode
// ---------------------------------------------------------------------------

/// Checks the exact closed key set and returns the fields in schema order.
pub(super) fn object_keys<'a>(
    value: &'a Json,
    expected: &[&str],
) -> Result<Vec<(&'a str, &'a Json)>, ServerError> {
    let Json::Object(entries) = value else {
        return Err(invalid_schema());
    };
    if entries.len() != expected.len()
        || entries
            .iter()
            .any(|(key, _)| !expected.contains(&key.as_str()))
    {
        return Err(invalid_schema());
    }
    expected
        .iter()
        .map(|name| {
            entries
                .iter()
                .find(|(key, _)| key == name)
                .map(|(key, value)| (key.as_str(), value))
                .ok_or_else(invalid_schema)
        })
        .collect()
}

pub(super) fn field<'a>(
    fields: &[(&'a str, &'a Json)],
    name: &str,
) -> Result<&'a Json, ServerError> {
    fields
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| *value)
        .ok_or_else(invalid_schema)
}

pub(super) fn uuid_value(value: &Json) -> Result<[u8; 16], ServerError> {
    parse_canonical_uuid(value.as_str()).ok_or_else(invalid_schema)
}

pub(super) fn canonical(entries: Vec<(&str, Json)>) -> Json {
    Json::Object(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

pub(super) fn positive_u64(value: &Json) -> Result<u64, ServerError> {
    match value {
        Json::U64(value) if *value > 0 => Ok(*value),
        _ => Err(invalid_schema()),
    }
}

/// Decodes one schema value with the closed-schema rules and returns the
/// canonical form: keys in schema order with every leaf validated. Unknown
/// keys, missing keys, and value-rule violations are refused.
pub fn schema_decode(schema: &str, value: &Json) -> Result<Json, ServerError> {
    const BASE: &[&str] = &[
        "contract_version",
        "request_id",
        "client_instance_id",
        "namespace_id",
    ];
    const BASE_WITH_LEASE: &[&str] = &[
        "contract_version",
        "request_id",
        "client_instance_id",
        "namespace_id",
        "lease_id",
    ];
    let result = match schema {
        "live_response" => {
            let fields = object_keys(value, &["status"])?;
            if field(&fields, "status")?.as_str() != "live" {
                return Err(invalid_schema());
            }
            canonical(vec![("status", field(&fields, "status")?.clone())])
        }
        "ready_response" => {
            let fields = object_keys(value, &["status"])?;
            let status = field(&fields, "status")?.as_str();
            if status != "ready" && status != "not_ready" {
                return Err(invalid_schema());
            }
            canonical(vec![("status", field(&fields, "status")?.clone())])
        }
        "acquire_request" => {
            let fields = object_keys(value, BASE)?;
            decode_base_ref(&fields)?
        }
        "lease_request" => {
            let fields = object_keys(value, BASE_WITH_LEASE)?;
            decode_leased_with(&fields, "lease_id")?
        }
        "cancel_request" => {
            let fields = object_keys(
                value,
                &[
                    "contract_version",
                    "request_id",
                    "client_instance_id",
                    "namespace_id",
                    "lease_id",
                    "run_id",
                ],
            )?;
            let mut decoded = decode_leased_with(&fields, "lease_id")?;
            uuid_value(field(&fields, "run_id")?)?;
            decoded.extend_object(&[("run_id", field(&fields, "run_id")?.clone())]);
            decoded
        }
        "acquire_response" | "heartbeat_response" => {
            let fields = object_keys(
                value,
                &[
                    "contract_version",
                    "request_id",
                    "client_instance_id",
                    "namespace_id",
                    "lease_id",
                    "lease_expires_in_ms",
                ],
            )?;
            let mut decoded = decode_base_ref(&fields)?;
            uuid_value(field(&fields, "lease_id")?)?;
            if field(&fields, "lease_expires_in_ms")?.as_u64() != Some(LEASE_EXPIRES_IN_MS) {
                return Err(invalid_schema());
            }
            decoded.extend_object(&[
                ("lease_id", field(&fields, "lease_id")?.clone()),
                (
                    "lease_expires_in_ms",
                    field(&fields, "lease_expires_in_ms")?.clone(),
                ),
            ]);
            decoded
        }
        "release_response" => {
            let fields = object_keys(
                value,
                &[
                    "contract_version",
                    "request_id",
                    "client_instance_id",
                    "namespace_id",
                    "lease_id",
                    "released",
                ],
            )?;
            let mut decoded = decode_base_ref(&fields)?;
            uuid_value(field(&fields, "lease_id")?)?;
            if field(&fields, "released")? != &Json::Bool(true) {
                return Err(invalid_schema());
            }
            decoded.extend_object(&[
                ("lease_id", field(&fields, "lease_id")?.clone()),
                ("released", Json::Bool(true)),
            ]);
            decoded
        }
        "plan_request" => {
            let fields = object_keys(
                value,
                &[
                    "contract_version",
                    "request_id",
                    "client_instance_id",
                    "namespace_id",
                    "lease_id",
                    "run_id",
                    "companion_id",
                    "generation",
                    "snapshot_id",
                    "snapshot_digest",
                    "deadline_unix_ms",
                    "mcp_endpoint",
                    "mcp_capability",
                    "instruction",
                ],
            )?;
            let mut decoded = decode_plan_identity(&fields)?;
            match field(&fields, "deadline_unix_ms")? {
                Json::I64(value) if *value >= 1 => {}
                Json::U64(value) if *value >= 1 && *value <= i64::MAX as u64 => {}
                _ => return Err(invalid_schema()),
            }
            if !valid_mcp_endpoint(field(&fields, "mcp_endpoint")?.as_str())
                || !valid_text(field(&fields, "mcp_capability")?.as_str(), 512, true)
                || !valid_non_blank_text(field(&fields, "instruction")?.as_str(), 1024)
            {
                return Err(invalid_schema());
            }
            for name in [
                "deadline_unix_ms",
                "mcp_endpoint",
                "mcp_capability",
                "instruction",
            ] {
                decoded.extend_object(&[(name, field(&fields, name)?.clone())]);
            }
            decoded
        }
        "plan_response" => {
            let fields = object_keys(
                value,
                &[
                    "contract_version",
                    "request_id",
                    "client_instance_id",
                    "namespace_id",
                    "lease_id",
                    "run_id",
                    "companion_id",
                    "generation",
                    "snapshot_id",
                    "snapshot_digest",
                    "plan",
                ],
            )?;
            let mut decoded = decode_plan_identity(&fields)?;
            let plan = decode_plan(field(&fields, "plan")?)?;
            decoded.extend_object(&[("plan", plan)]);
            decoded
        }
        "plan_summary" => {
            if !valid_non_blank_text(value.as_str(), 512) {
                return Err(invalid_schema());
            }
            value.clone()
        }
        "dialogue_nonterminal_fact_node" => decode_nonterminal_fact(value)?,
        "dialogue_terminal_fact_node"
        | "dialogue_terminal_nonfailed_fact_node"
        | "dialogue_terminal_failed_fact_node" => decode_terminal_fact(value)?,
        "dialogue_fact_node" => {
            decode_nonterminal_fact(value).or_else(|_| decode_terminal_fact(value))?
        }
        "dialogue_request" => decode_dialogue_request(value)?,
        "dialogue_response" => decode_dialogue_response(value)?,
        "dialogue_line" => {
            if !valid_dialogue_line(value.as_str()) {
                return Err(invalid_schema());
            }
            value.clone()
        }
        "persona_text" => {
            if !valid_memory_text(value.as_str(), 4096) {
                return Err(invalid_schema());
            }
            value.clone()
        }
        "memory_summary" => {
            if !valid_memory_text(value.as_str(), 2048) {
                return Err(invalid_schema());
            }
            value.clone()
        }
        "mcp_endpoint" => {
            if !valid_mcp_endpoint(value.as_str()) {
                return Err(invalid_schema());
            }
            value.clone()
        }
        "instruction_text" => {
            if !valid_non_blank_text(value.as_str(), 1024) {
                return Err(invalid_schema());
            }
            value.clone()
        }
        "mcp_capability" => {
            if !valid_text(value.as_str(), 512, true) {
                return Err(invalid_schema());
            }
            value.clone()
        }
        "memory_state" | "memory_state_zero" | "memory_state_nonzero" => {
            decode_memory_state(value)?
        }
        "memory_reconcile_request" => decode_reconcile(
            value,
            "mirror",
            &[
                "contract_version",
                "request_id",
                "client_instance_id",
                "namespace_id",
                "lease_id",
                "companion_id",
                "memory_epoch",
                "active",
                "tombstone_operation_id",
                "mirror",
            ],
        )?,
        "memory_reconcile_response" => decode_reconcile(
            value,
            "memory",
            &[
                "contract_version",
                "request_id",
                "client_instance_id",
                "namespace_id",
                "lease_id",
                "companion_id",
                "memory_epoch",
                "active",
                "tombstone_operation_id",
                "memory",
            ],
        )?,
        "memory_commit_request" => {
            let fields = object_keys(
                value,
                &[
                    "contract_version",
                    "request_id",
                    "client_instance_id",
                    "namespace_id",
                    "lease_id",
                    "companion_id",
                    "memory_epoch",
                    "base_revision",
                    "operation_id",
                    "summary",
                ],
            )?;
            let mut decoded = decode_leased_companion(&fields)?;
            field(&fields, "base_revision")?
                .as_u64()
                .ok_or_else(invalid_schema)?;
            uuid_value(field(&fields, "operation_id")?)?;
            if !valid_memory_text(field(&fields, "summary")?.as_str(), 2048) {
                return Err(invalid_schema());
            }
            for name in ["base_revision", "operation_id", "summary"] {
                decoded.extend_object(&[(name, field(&fields, name)?.clone())]);
            }
            decoded
        }
        "memory_commit_response" => {
            let fields = object_keys(
                value,
                &[
                    "contract_version",
                    "request_id",
                    "client_instance_id",
                    "namespace_id",
                    "lease_id",
                    "companion_id",
                    "memory_epoch",
                    "operation_id",
                    "committed_revision",
                ],
            )?;
            let mut decoded = decode_leased_companion(&fields)?;
            uuid_value(field(&fields, "operation_id")?)?;
            positive_u64(field(&fields, "committed_revision")?)?;
            for name in ["operation_id", "committed_revision"] {
                decoded.extend_object(&[(name, field(&fields, name)?.clone())]);
            }
            decoded
        }
        "memory_delete_request" => {
            let fields = object_keys(
                value,
                &[
                    "contract_version",
                    "request_id",
                    "client_instance_id",
                    "namespace_id",
                    "lease_id",
                    "companion_id",
                    "old_memory_epoch",
                    "new_memory_epoch",
                    "tombstone_operation_id",
                ],
            )?;
            let mut decoded = decode_leased_with(&fields, "lease_id")?;
            uuid_value(field(&fields, "companion_id")?)?;
            positive_u64(field(&fields, "old_memory_epoch")?)?;
            positive_u64(field(&fields, "new_memory_epoch")?)?;
            uuid_value(field(&fields, "tombstone_operation_id")?)?;
            for name in [
                "companion_id",
                "old_memory_epoch",
                "new_memory_epoch",
                "tombstone_operation_id",
            ] {
                decoded.extend_object(&[(name, field(&fields, name)?.clone())]);
            }
            decoded
        }
        "memory_delete_response" => {
            let fields = object_keys(
                value,
                &[
                    "contract_version",
                    "request_id",
                    "client_instance_id",
                    "namespace_id",
                    "lease_id",
                    "companion_id",
                    "memory_epoch",
                    "tombstone_operation_id",
                ],
            )?;
            let mut decoded = decode_leased_companion(&fields)?;
            uuid_value(field(&fields, "tombstone_operation_id")?)?;
            decoded.extend_object(&[(
                "tombstone_operation_id",
                field(&fields, "tombstone_operation_id")?.clone(),
            )]);
            decoded
        }
        "cancel_response" => {
            let fields = object_keys(
                value,
                &[
                    "contract_version",
                    "request_id",
                    "client_instance_id",
                    "namespace_id",
                    "lease_id",
                    "run_id",
                    "cancelled",
                ],
            )?;
            let mut decoded = decode_leased_with(&fields, "lease_id")?;
            uuid_value(field(&fields, "run_id")?)?;
            if !matches!(field(&fields, "cancelled")?, Json::Bool(_)) {
                return Err(invalid_schema());
            }
            decoded.extend_object(&[
                ("run_id", field(&fields, "run_id")?.clone()),
                ("cancelled", field(&fields, "cancelled")?.clone()),
            ]);
            decoded
        }
        "error_response" => {
            let fields = object_keys(value, &["contract_version", "request_id", "error"])?;
            if field(&fields, "contract_version")?.as_str() != AGENT_CONTRACT_VERSION {
                return Err(invalid_schema());
            }
            let request_id = field(&fields, "request_id")?;
            if request_id != &Json::Null {
                uuid_value(request_id)?;
            }
            let error = field(&fields, "error")?;
            let error_fields = object_keys(error, &["code"])?;
            if !stable_error_code(field(&error_fields, "code")?.as_str()) {
                return Err(invalid_schema());
            }
            canonical(vec![
                (
                    "contract_version",
                    field(&fields, "contract_version")?.clone(),
                ),
                ("request_id", request_id.clone()),
                (
                    "error",
                    canonical(vec![("code", field(&error_fields, "code")?.clone())]),
                ),
            ])
        }
        _ => return Err(invalid_schema()),
    };
    Ok(result)
}
