use super::*;

pub(super) fn decode_dialogue_request(value: &Json) -> Result<Json, ServerError> {
    let fields = object_keys(value, DIALOGUE_REQUEST_KEYS)?;
    let mut decoded = decode_leased_with(&fields, "lease_id")?;
    for name in ["run_id", "companion_id"] {
        uuid_value(field(&fields, name)?)?;
    }
    positive_u64(field(&fields, "generation")?)?;
    positive_u64(field(&fields, "memory_epoch")?)?;
    match field(&fields, "deadline_unix_ms")? {
        Json::I64(value) if *value >= 1 => {}
        Json::U64(value) if *value >= 1 && *value <= i64::MAX as u64 => {}
        _ => return Err(invalid_schema()),
    }
    if !valid_memory_text(field(&fields, "persona")?.as_str(), 4096) {
        return Err(invalid_schema());
    }
    let terminal = match field(&fields, "terminal")? {
        Json::Bool(flag) => *flag,
        _ => return Err(invalid_schema()),
    };
    decode_environment(field(&fields, "environment")?)?;
    let fact = field(&fields, "fact_node")?;
    if terminal {
        decode_terminal_fact(fact)?;
    } else {
        decode_nonterminal_fact(fact)?;
    }
    for name in [
        "run_id",
        "companion_id",
        "generation",
        "memory_epoch",
        "deadline_unix_ms",
        "persona",
        "fact_node",
        "environment",
        "terminal",
    ] {
        decoded.extend_object(&[(name, field(&fields, name)?.clone())]);
    }
    Ok(decoded)
}

pub(super) fn decode_dialogue_response(value: &Json) -> Result<Json, ServerError> {
    let proposal = value.get("memory_proposal");
    let keys: &[&str] = if proposal.is_some() {
        &[
            "contract_version",
            "request_id",
            "client_instance_id",
            "namespace_id",
            "lease_id",
            "run_id",
            "companion_id",
            "generation",
            "memory_epoch",
            "line",
            "memory_proposal",
        ]
    } else {
        &[
            "contract_version",
            "request_id",
            "client_instance_id",
            "namespace_id",
            "lease_id",
            "run_id",
            "companion_id",
            "generation",
            "memory_epoch",
            "line",
        ]
    };
    let fields = object_keys(value, keys)?;
    let mut decoded = decode_leased_with(&fields, "lease_id")?;
    for name in ["run_id", "companion_id"] {
        uuid_value(field(&fields, name)?)?;
    }
    positive_u64(field(&fields, "generation")?)?;
    positive_u64(field(&fields, "memory_epoch")?)?;
    if !valid_dialogue_line(field(&fields, "line")?.as_str()) {
        return Err(invalid_schema());
    }
    for name in [
        "run_id",
        "companion_id",
        "generation",
        "memory_epoch",
        "line",
    ] {
        decoded.extend_object(&[(name, field(&fields, name)?.clone())]);
    }
    if let Some(proposal) = proposal {
        let proposal_fields = object_keys(proposal, &["operation_id", "base_revision", "summary"])?;
        uuid_value(field(&proposal_fields, "operation_id")?)?;
        field(&proposal_fields, "base_revision")?
            .as_u64()
            .ok_or_else(invalid_schema)?;
        if !valid_memory_text(field(&proposal_fields, "summary")?.as_str(), 2048) {
            return Err(invalid_schema());
        }
        decoded.extend_object(&[("memory_proposal", proposal.clone())]);
    }
    Ok(decoded)
}
