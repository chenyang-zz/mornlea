use super::*;

pub(super) fn serve_connection(inner: &Arc<ServiceInner>, mut stream: TcpStream) {
    // Accepted sockets inherit the listener nonblocking mode, while the
    // request path assumes blocking reads with timeouts. Restore blocking
    // mode so an early read waits for bytes instead of surfacing
    // `WouldBlock` as a bogus 503 or 400.
    if stream.set_nonblocking(false).is_err() {
        let refused = OuterError::unavailable(503);
        respond_error(&mut stream, &refused);
        return;
    }
    let result = serve_request(inner, &mut stream);
    if let Err(error) = result {
        respond_error(&mut stream, &error);
    }
}

fn serve_request(inner: &Arc<ServiceInner>, stream: &mut TcpStream) -> Result<(), OuterError> {
    let head = read_head(stream)?;
    // The body is consumed (up to the cap) before any refusal so a refused
    // connection still closes cleanly instead of resetting with unread
    // bytes. Check order below is unchanged, so every status is identical.
    let lengths = header_values(&head.headers, "Content-Length");
    if lengths.len() != 1 {
        return Err(OuterError::shaped(400, "invalid_request"));
    }
    let declared = lengths[0]
        .parse::<usize>()
        .map_err(|_| OuterError::shaped(400, "invalid_request"))?;
    stream
        .set_read_timeout(Some(MCP_READ_TIMEOUT))
        .map_err(|_| OuterError::unavailable(503))?;
    let body = read_body_limited(stream, declared)?;
    let Some(body) = body else {
        return Err(OuterError::shaped(413, "request_too_large"));
    };
    if head.path != MCP_ENDPOINT_PATH || !head.query.is_empty() {
        return Err(OuterError::shaped(404, "not_found"));
    }
    if head.method != "POST" {
        return Err(OuterError::shaped(405, "method_not_allowed"));
    }
    let hosts = header_values(&head.headers, "Host");
    if hosts.len() != 1 || hosts[0] != inner.authority {
        return Err(OuterError::shaped(403, "forbidden"));
    }
    let origins = header_values(&head.headers, "Origin");
    if origins.len() > 1 || (origins.len() == 1 && origins[0] != inner.origin) {
        return Err(OuterError::shaped(403, "forbidden"));
    }
    let authorizations = header_values(&head.headers, "Authorization");
    if authorizations.len() != 1 || !authorizations[0].starts_with("Bearer ") {
        return Err(OuterError::shaped(401, "unauthorized"));
    }
    let capability = authorizations[0].trim_start_matches("Bearer ");
    if capability.is_empty()
        || capability.len() > 512
        || capability.contains([' ', '\t', '\r', '\n'])
    {
        return Err(OuterError::shaped(401, "unauthorized"));
    }
    let auth = inner
        .registry
        .authorize(capability)
        .map_err(|_| OuterError::shaped(401, "unauthorized"))?;
    if !content_type_is_json(&head.headers) {
        return Err(OuterError::shaped(415, "invalid_content_type"));
    }
    std::str::from_utf8(&body).map_err(|_| OuterError::shaped(400, "invalid_request"))?;
    let protocols = header_values(&head.headers, "Mcp-Protocol-Version");
    let envelope = parse_envelope(&body, &protocols)
        .map_err(|_| OuterError::shaped(400, "invalid_request"))?;
    if inner.closing.load(Ordering::SeqCst) {
        return Err(OuterError::unavailable(503));
    }
    let lease = inner
        .registry
        .materialize(&auth)
        .map_err(|_| OuterError::unavailable(503))?;
    if lease.checkpoint().is_err() || inner.closing.load(Ordering::SeqCst) {
        return Err(OuterError::unavailable(503));
    }
    // The SDK-equivalent layer: Accept first, then method dispatch.
    let accepts: Vec<&str> = header_values(&head.headers, "Accept");
    let accepted = accepts
        .iter()
        .any(|value| value.contains("text/event-stream"));
    if !accepted {
        return Err(OuterError::shaped(400, "invalid_request"));
    }
    match envelope.method.as_str() {
        "initialize" => {
            let body = format!(
                "{{\"id\":{},\"jsonrpc\":\"2.0\",\"result\":{{\"capabilities\":{{\"tools\":{{\"listChanged\":false}}}},\"protocolVersion\":\"{MCP_PROTOCOL_VERSION}\",\"serverInfo\":{{\"name\":\"mornlea-companion-agent-mcp\",\"version\":\"{MCP_APP_VERSION}\"}}}}}}",
                envelope.id_raw
            );
            commit(inner, &lease, stream, 200, body.as_bytes())
        }
        "notifications/initialized" => {
            let _ = stream.set_write_timeout(Some(MCP_WRITE_TIMEOUT));
            let _ = stream.write_all(
                b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            let _ = stream.flush();
            Ok(())
        }
        "tools/list" => {
            let mut tools_json = String::from("[");
            for (index, tool) in inner.contract.tools.iter().enumerate() {
                if index > 0 {
                    tools_json.push(',');
                }
                tools_json.push_str(&format!(
                    "{{\"inputSchema\":{},\"name\":\"{}\",\"outputSchema\":{}}}",
                    tool.input_schema, tool.name, tool.output_schema
                ));
            }
            tools_json.push(']');
            let body = format!(
                "{{\"id\":{},\"jsonrpc\":\"2.0\",\"result\":{{\"tools\":{tools_json}}}}}",
                envelope.id_raw
            );
            commit(inner, &lease, stream, 200, body.as_bytes())
        }
        "tools/call" => {
            let params = envelope
                .params
                .as_ref()
                .ok_or_else(|| OuterError::shaped(400, "invalid_request"))?;
            // A missing, mistyped, or unknown tool name is a controlled
            // method error, never an outer refusal or an input echo.
            let name = params
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            if tool_canonical_limit(name).is_none() {
                return method_error(stream, &envelope.id_raw);
            }
            call_tool(inner, &lease, stream, &envelope.id_raw, name, params)
        }
        _ => Err(OuterError::shaped(400, "invalid_request")),
    }
}

/// JSON-RPC method error with the controlled payload: no input echo.
fn method_error(stream: &mut TcpStream, id_raw: &str) -> Result<(), OuterError> {
    let body = format!(
        "{{\"error\":{{\"code\":-32603,\"message\":\"unavailable\"}},\"id\":{id_raw},\"jsonrpc\":\"2.0\"}}"
    );
    if body.len() > MAX_MCP_RESPONSE_BYTES {
        return Err(OuterError::unavailable(502));
    }
    respond(stream, 200, &[], body.as_bytes());
    Ok(())
}

fn call_tool(
    inner: &Arc<ServiceInner>,
    lease: &SnapshotLease,
    stream: &mut TcpStream,
    id_raw: &str,
    name: &str,
    params: &JsonVal,
) -> Result<(), OuterError> {
    let Some(arguments) = params.get("arguments") else {
        return tool_result_error(stream, id_raw);
    };
    if arguments.as_object().is_none() {
        return tool_result_error(stream, id_raw);
    }
    let raw = arguments.write_sorted();
    match inner.tools.execute(lease, name, raw.as_bytes()) {
        Ok(outcome) => {
            // Structured content and text carry the same canonical value; the
            // error flag is omitted when false.
            let canonical =
                String::from_utf8(outcome.canonical).map_err(|_| OuterError::unavailable(502))?;
            let mut text = Vec::new();
            write_string(&mut text, &canonical);
            let text = String::from_utf8(text).map_err(|_| OuterError::unavailable(502))?;
            let body = format!(
                "{{\"id\":{id_raw},\"jsonrpc\":\"2.0\",\"result\":{{\"content\":[{{\"text\":{text},\"type\":\"text\"}}],\"structuredContent\":{canonical}}}}}"
            );
            commit(inner, lease, stream, 200, body.as_bytes())
        }
        Err(ToolFault::InvalidInput | ToolFault::TooLarge) => tool_result_error(stream, id_raw),
        Err(ToolFault::Unavailable) => Err(OuterError::unavailable(502)),
    }
}

/// Tool-level failure: the result carries `isError: true` with the fixed
/// payload and no structured content.
fn tool_result_error(stream: &mut TcpStream, id_raw: &str) -> Result<(), OuterError> {
    let body = format!(
        "{{\"id\":{id_raw},\"jsonrpc\":\"2.0\",\"result\":{{\"content\":[{{\"text\":\"{{\\\"code\\\":\\\"unavailable\\\"}}\",\"type\":\"text\"}}],\"isError\":true}}}}"
    );
    // The fixed payload is tiny; the bound below only guards the envelope.
    if body.len() > MAX_MCP_RESPONSE_BYTES {
        return Err(OuterError::unavailable(502));
    }
    respond(stream, 200, &[], body.as_bytes());
    Ok(())
}

/// Commits a response body after rechecking validity, the wire cap, and
/// cancellation. The body is fully buffered before this point, matching the
/// Go recorder: nothing commits after a cancellation.
fn commit(
    inner: &Arc<ServiceInner>,
    lease: &SnapshotLease,
    stream: &mut TcpStream,
    status: u16,
    body: &[u8],
) -> Result<(), OuterError> {
    if JsonVal::parse(body).is_err() {
        return Err(OuterError::unavailable(502));
    }
    if body.len() > MAX_MCP_RESPONSE_BYTES {
        return Err(OuterError::unavailable(502));
    }
    if lease.checkpoint().is_err() || inner.closing.load(Ordering::SeqCst) {
        return Err(OuterError::unavailable(502));
    }
    respond(stream, status, &[], body);
    Ok(())
}
