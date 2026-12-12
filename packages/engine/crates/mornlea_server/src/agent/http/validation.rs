use super::*;

// ---------------------------------------------------------------------------
// Canonical identifiers and text rules
// ---------------------------------------------------------------------------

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

/// Parses the canonical lowercase UUIDv4 text form into bytes.
pub fn parse_canonical_uuid(text: &str) -> Option<[u8; 16]> {
    if text.len() != 36 {
        return None;
    }
    let hex: String = text.chars().filter(|character| *character != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let raw: [u8; 16] = (0..16)
        .map(|index| u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok())
        .collect::<Option<Vec<u8>>>()?
        .try_into()
        .ok()?;
    // Round-trip through the canonical text enforces the lowercase v4 layout
    // the schema pattern pins.
    if text != uuid_text(raw) {
        return None;
    }
    Some(raw)
}

pub(super) fn invalid_schema() -> ServerError {
    ServerError::InvalidInput {
        field: "agent_schema",
    }
}

pub(super) fn unavailable() -> ServerError {
    ServerError::Agent {
        code: AgentErrorCode::AgentUnavailable,
        status: AgentErrorCode::AgentUnavailable.status(),
    }
}

/// The Go `validAgentText` rule: byte-bounded, no NUL, no Unicode controls.
pub(super) fn valid_text(value: &str, maximum: usize, required: bool) -> bool {
    !(required && value.is_empty())
        && value.len() <= maximum
        && !value.contains('\u{0000}')
        && !value.chars().any(char::is_control)
}

/// The Go `validAgentNonBlankText` rule.
pub(super) fn valid_non_blank_text(value: &str, maximum: usize) -> bool {
    valid_text(value, maximum, true) && !value.trim().is_empty()
}

/// The Go `validAgentMemoryText` rule: byte-bounded, no NUL, controls allowed.
pub(super) fn valid_memory_text(value: &str, maximum: usize) -> bool {
    value.len() <= maximum && !value.contains('\u{0000}')
}

/// The Go `validDialogueLine` rule: bounded text with no edge whitespace.
pub(super) fn valid_dialogue_line(value: &str) -> bool {
    valid_text(value, 256, true)
        && value
            .chars()
            .next()
            .is_some_and(|first| !first.is_whitespace())
        && value
            .chars()
            .next_back()
            .is_some_and(|last| !last.is_whitespace())
}

pub(super) fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The Go `validMCPEndpoint` rule: `http://loopback-literal:port/mcp` with a
/// required port and no userinfo, query, or fragment.
pub(super) fn valid_mcp_endpoint(value: &str) -> bool {
    valid_text(value, 256, true) && parse_http_loopback_url(value, true).is_some()
}

/// Parses `http://<loopback-ip-literal>[:port][/path]` into a socket address.
/// With `require_mcp_path` (the plan-request MCP endpoint field) the exact
/// `/mcp` path and an explicit nonzero port are required, mirroring the Go
/// `validMCPEndpoint` rejection of `parsed.Port() == ""`; without it (the
/// service endpoint) any or no path is allowed and a missing port defaults to
/// 80, mirroring `AgentServiceSettings.Validate`.
fn parse_http_loopback_url(value: &str, require_mcp_path: bool) -> Option<SocketAddr> {
    let rest = value.strip_prefix("http://")?;
    if value.contains('?') || value.contains('#') {
        return None;
    }
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, format!("/{path}")),
        None => (rest, String::new()),
    };
    if authority.contains('@') {
        return None;
    }
    let (host, port) = split_host_port(authority)?;
    if require_mcp_path {
        if path != "/mcp" {
            return None;
        }
        // The MCP gate has no port default: the Go contract refuses a
        // portless MCP endpoint before send.
        port?;
    }
    let ip: IpAddr = if host.starts_with('[') {
        host.strip_prefix('[')?.strip_suffix(']')?.parse().ok()?
    } else {
        host.parse().ok()?
    };
    if !ip.is_loopback() {
        return None;
    }
    Some(SocketAddr::new(ip, port.unwrap_or(80)))
}

/// Splits the authority into host and explicit port. A missing port is
/// reported as `None` so each caller applies its own default; an explicit
/// port must be nonzero in both endpoint contexts.
fn split_host_port(authority: &str) -> Option<(&str, Option<u16>)> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        return match tail.strip_prefix(':') {
            Some(port) => {
                let port: u16 = port.parse().ok()?;
                if port == 0 {
                    return None;
                }
                Some((host, Some(port)))
            }
            None => Some((host, None)),
        };
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => {
            let port: u16 = port.parse().ok()?;
            if port == 0 {
                return None;
            }
            Some((host, Some(port)))
        }
        None => Some((authority, None)),
    }
}
