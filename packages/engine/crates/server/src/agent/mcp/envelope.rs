use super::*;

pub(super) struct Envelope {
    pub(super) id_raw: String,
    pub(super) method: String,
    pub(super) params: Option<JsonVal>,
}

pub(super) fn parse_envelope(body: &[u8], protocol_headers: &[&str]) -> Result<Envelope, ()> {
    let trimmed = trim_json(body);
    if trimmed.is_empty() || trimmed[0] != b'{' {
        return Err(());
    }
    let value = JsonVal::parse(trimmed).map_err(|_| ())?;
    let entries = value.as_object().ok_or(())?;
    for (key, _) in entries {
        match key.as_str() {
            "jsonrpc" | "id" | "method" | "params" => {}
            _ => return Err(()),
        }
    }
    let get = |key: &str| {
        entries
            .iter()
            .find(|(known, _)| known == key)
            .map(|(_, value)| value)
    };
    let jsonrpc = get("jsonrpc").and_then(|value| value.as_str()).ok_or(())?;
    if jsonrpc != "2.0" {
        return Err(());
    }
    let method = get("method").and_then(|value| value.as_str()).ok_or(())?;
    if ![
        "initialize",
        "notifications/initialized",
        "tools/list",
        "tools/call",
    ]
    .contains(&method)
    {
        return Err(());
    }
    let id_raw = match get("id") {
        Some(id) => {
            if method == "notifications/initialized" {
                return Err(());
            }
            Some(canonical_id(id)?)
        }
        None => {
            if method != "notifications/initialized" {
                return Err(());
            }
            None
        }
    };
    let params = match get("params") {
        Some(params) => {
            if params.as_object().is_none() {
                return Err(());
            }
            Some(params.clone())
        }
        None => {
            if method == "initialize" || method == "tools/call" {
                return Err(());
            }
            None
        }
    };
    if method == "initialize" {
        if protocol_headers.len() > 1
            || (protocol_headers.len() == 1 && protocol_headers[0] != MCP_PROTOCOL_VERSION)
        {
            return Err(());
        }
        let version = params
            .as_ref()
            .and_then(|params| params.get("protocolVersion"))
            .and_then(|value| value.as_str())
            .ok_or(())?;
        if version != MCP_PROTOCOL_VERSION {
            return Err(());
        }
    } else if protocol_headers != [MCP_PROTOCOL_VERSION] {
        return Err(());
    }
    Ok(Envelope {
        id_raw: id_raw.unwrap_or_default(),
        method: method.to_owned(),
        params,
    })
}

/// Request ids are nonempty strings or JSON integers, echoed verbatim.
fn canonical_id(id: &JsonVal) -> Result<String, ()> {
    match id {
        JsonVal::Str(text) if !text.is_empty() => {
            let mut escaped = Vec::new();
            write_string(&mut escaped, text);
            String::from_utf8(escaped).map_err(|_| ())
        }
        JsonVal::Number(number) if number.int().is_some() => Ok(number.text().to_owned()),
        _ => Err(()),
    }
}

fn trim_json(body: &[u8]) -> &[u8] {
    let mut start = 0;
    while start < body.len() && matches!(body[start], b' ' | b'\t' | b'\n' | b'\r') {
        start += 1;
    }
    let mut end = body.len();
    while end > start && matches!(body[end - 1], b' ' | b'\t' | b'\n' | b'\r') {
        end -= 1;
    }
    &body[start..end]
}
