use super::*;

/// Maps a non-200 response to the typed Agent error when the envelope, the
/// stable code, the route/status pair, and the optional request echo all
/// validate; any other failure is AgentUnavailable.
pub fn error_failure(
    route: &str,
    status: u16,
    expected_request_id: &AgentRequestId,
    body: &[u8],
) -> ServerError {
    let value = match Json::parse(body) {
        Ok(value) => value,
        Err(_) => return unavailable(),
    };
    let decoded = match schema_decode("error_response", &value) {
        Ok(decoded) => decoded,
        Err(_) => return unavailable(),
    };
    let code_text = decoded
        .get("error")
        .and_then(|error| error.get("code"))
        .map(Json::as_str)
        .unwrap_or_default();
    let Some(code) = stable_error_code_value(code_text) else {
        return unavailable();
    };
    if !route_allows_error(route, code) || code.status() != status {
        return unavailable();
    }
    // A present request id must echo the exact expected value.
    let request_id = decoded.get("request_id").unwrap_or(&Json::Null);
    if *request_id != Json::Null {
        match parse_canonical_uuid(request_id.as_str()) {
            Some(bytes) if bytes == expected_request_id.bytes() => {}
            _ => return unavailable(),
        }
    }
    ServerError::Agent {
        code,
        status: code.status(),
    }
}

pub(super) fn stable_error_code(code: &str) -> bool {
    stable_error_code_value(code).is_some()
}

fn stable_error_code_value(code: &str) -> Option<AgentErrorCode> {
    Some(match code {
        "invalid_request" => AgentErrorCode::InvalidRequest,
        "unauthorized" => AgentErrorCode::Unauthorized,
        "unsupported_version" => AgentErrorCode::UnsupportedVersion,
        "namespace_conflict" => AgentErrorCode::NamespaceConflict,
        "overloaded" => AgentErrorCode::Overloaded,
        "deadline_exceeded" => AgentErrorCode::DeadlineExceeded,
        "agent_unavailable" => AgentErrorCode::AgentUnavailable,
        "invalid_model_output" => AgentErrorCode::InvalidModelOutput,
        "memory_conflict" => AgentErrorCode::MemoryConflict,
        "not_found" => AgentErrorCode::NotFound,
        "internal_error" => AgentErrorCode::InternalError,
        _ => return None,
    })
}

/// The manifest route error tables: only these route/code pairs exist.
fn route_allows_error(route: &str, code: AgentErrorCode) -> bool {
    let allowed: &[AgentErrorCode] = match route {
        "/v1/namespaces/acquire" => &[
            AgentErrorCode::InvalidRequest,
            AgentErrorCode::Unauthorized,
            AgentErrorCode::UnsupportedVersion,
            AgentErrorCode::NamespaceConflict,
            AgentErrorCode::InternalError,
        ],
        "/v1/namespaces/heartbeat" | "/v1/namespaces/release" | "/v1/runs/cancel" => &[
            AgentErrorCode::InvalidRequest,
            AgentErrorCode::Unauthorized,
            AgentErrorCode::UnsupportedVersion,
            AgentErrorCode::NotFound,
            AgentErrorCode::InternalError,
        ],
        "/v1/plan" => &[
            AgentErrorCode::InvalidRequest,
            AgentErrorCode::Unauthorized,
            AgentErrorCode::UnsupportedVersion,
            AgentErrorCode::Overloaded,
            AgentErrorCode::DeadlineExceeded,
            AgentErrorCode::AgentUnavailable,
            AgentErrorCode::InvalidModelOutput,
            AgentErrorCode::NotFound,
            AgentErrorCode::InternalError,
        ],
        "/v1/dialogue" => &[
            AgentErrorCode::InvalidRequest,
            AgentErrorCode::Unauthorized,
            AgentErrorCode::UnsupportedVersion,
            AgentErrorCode::Overloaded,
            AgentErrorCode::DeadlineExceeded,
            AgentErrorCode::AgentUnavailable,
            AgentErrorCode::InvalidModelOutput,
            AgentErrorCode::MemoryConflict,
            AgentErrorCode::NotFound,
            AgentErrorCode::InternalError,
        ],
        "/v1/memory/reconcile" | "/v1/memory/commit" | "/v1/memory/delete" => &[
            AgentErrorCode::InvalidRequest,
            AgentErrorCode::Unauthorized,
            AgentErrorCode::UnsupportedVersion,
            AgentErrorCode::MemoryConflict,
            AgentErrorCode::NotFound,
            AgentErrorCode::InternalError,
        ],
        _ => return false,
    };
    allowed.contains(&code)
}

/// A success body that is oversized or undecodable is invalid model output
/// only for an accepted `/v1/plan` success; every other route reports the
/// Agent protocol as unavailable.
pub(super) fn plan_success_body_failure(route: &str, status: u16) -> ServerError {
    if route == "/v1/plan" && status == 200 {
        ServerError::Agent {
            code: AgentErrorCode::InvalidModelOutput,
            status: AgentErrorCode::InvalidModelOutput.status(),
        }
    } else {
        unavailable()
    }
}
