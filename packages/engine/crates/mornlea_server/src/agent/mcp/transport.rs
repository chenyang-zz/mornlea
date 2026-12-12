use super::*;

pub(super) fn serve_loop(inner: Arc<ServiceInner>, listener: TcpListener) {
    listener.set_nonblocking(true).unwrap_or_default();
    loop {
        // Retained shutdown clones keep the socket alive after a worker exits;
        // idle collection restores ordinary peer EOF without a new admission.
        inner.retire_connections();
        if inner.closing.load(Ordering::SeqCst) {
            let _ = inner.done.send(Ok(()));
            return;
        }
        match listener.accept() {
            Ok((stream, _)) => inner.admit(stream),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                let _ = inner.done.send(Err(error.to_string()));
                return;
            }
        }
    }
}

pub(super) struct RequestHead {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) query: String,
    pub(super) headers: Vec<(String, String)>,
}

pub(super) fn header_values<'a>(headers: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
        .collect()
}

pub(super) fn read_head(stream: &mut TcpStream) -> Result<RequestHead, OuterError> {
    stream
        .set_read_timeout(Some(MCP_READ_HEADER_TIMEOUT))
        .map_err(|_| OuterError::unavailable(503))?;
    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if raw.len() > MAX_MCP_HEADER_BYTES {
            return Err(OuterError::shaped(431, "invalid_request"));
        }
        match stream.read(&mut byte) {
            Ok(0) => return Err(OuterError::shaped(400, "invalid_request")),
            Ok(_) => {
                raw.push(byte[0]);
                if raw.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Err(OuterError::unavailable(503));
            }
            Err(_) => return Err(OuterError::unavailable(503)),
        }
    }
    let text = String::from_utf8(raw).map_err(|_| OuterError::shaped(400, "invalid_request"))?;
    let mut lines = text.lines();
    let request_line = lines
        .next()
        .ok_or_else(|| OuterError::shaped(400, "invalid_request"))?;
    let mut parts = request_line.split_whitespace();
    let (method, target, version) = (
        parts
            .next()
            .ok_or_else(|| OuterError::shaped(400, "invalid_request"))?
            .to_owned(),
        parts
            .next()
            .ok_or_else(|| OuterError::shaped(400, "invalid_request"))?
            .to_owned(),
        parts
            .next()
            .ok_or_else(|| OuterError::shaped(400, "invalid_request"))?,
    );
    if parts.next().is_some() || (version != "HTTP/1.1" && version != "HTTP/1.0") {
        return Err(OuterError::shaped(400, "invalid_request"));
    }
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_owned(), query.to_owned()),
        None => (target, String::new()),
    };
    // Origin-form targets carry the path directly; absolute-form targets
    // name the same loopback authority the Host check pins below.
    let path = match path.strip_prefix("http://") {
        Some(rest) => rest
            .split_once('/')
            .map(|(_, tail)| format!("/{tail}"))
            .unwrap_or_default(),
        None => path,
    };
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| OuterError::shaped(400, "invalid_request"))?;
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    Ok(RequestHead {
        method,
        path,
        query,
        headers,
    })
}

pub(super) struct OuterError {
    status: u16,
    code: &'static str,
}

impl OuterError {
    pub(super) fn shaped(status: u16, code: &'static str) -> Self {
        Self { status, code }
    }

    pub(super) fn unavailable(status: u16) -> Self {
        Self {
            status,
            code: "unavailable",
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Request Entity Too Large",
        415 => "Unsupported Media Type",
        431 => "Request Header Fields Too Large",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

pub(super) fn respond(
    stream: &mut TcpStream,
    status: u16,
    extra: &[(String, String)],
    body: &[u8],
) {
    let _ = stream.set_write_timeout(Some(MCP_WRITE_TIMEOUT));
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        reason(status),
        body.len()
    );
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

pub(super) fn respond_error(stream: &mut TcpStream, error: &OuterError) {
    let mut extra = Vec::new();
    if error.status == 405 {
        extra.push(("Allow".to_owned(), "POST".to_owned()));
    }
    respond(
        stream,
        error.status,
        &extra,
        format!("{{\"error\":{{\"code\":\"{}\"}}}}", error.code).as_bytes(),
    );
}

/// Reads exactly the declared body, or discards up to one byte past the cap
/// and reports over-limit without consuming an unbounded sender.
pub(super) fn read_body_limited(
    stream: &mut TcpStream,
    declared: usize,
) -> Result<Option<Vec<u8>>, OuterError> {
    if declared > MAX_MCP_REQUEST_BYTES {
        let mut discard = vec![0u8; 4096];
        let mut remaining = MAX_MCP_REQUEST_BYTES + 1;
        while remaining > 0 {
            let want = remaining.min(discard.len());
            match stream.read(&mut discard[..want]) {
                Ok(0) => break,
                Ok(read) => remaining -= read,
                Err(_) => break,
            }
        }
        return Ok(None);
    }
    let mut body = vec![0u8; declared];
    stream
        .read_exact(&mut body)
        .map_err(|_| OuterError::shaped(400, "invalid_request"))?;
    Ok(Some(body))
}

pub(super) fn content_type_is_json(headers: &[(String, String)]) -> bool {
    let values = header_values(headers, "Content-Type");
    if values.len() != 1 {
        return false;
    }
    let media = values[0].split(';').next().unwrap_or_default().trim();
    media.eq_ignore_ascii_case("application/json")
}
