use super::*;

/// Every socket operation spends the same total deadline. Short syscall
/// slices also let owner close interrupt a blocked response without another
/// thread or a socket registry.
pub(super) struct RpcIo<'a> {
    pub(super) wire: &'a AgentHttpWire,
    pub(super) stream: &'a mut TcpStream,
    pub(super) deadline: Deadline,
    pub(super) cancellation: &'a RpcCancellation,
}

impl RpcIo<'_> {
    pub(super) fn timeout(&self) -> Result<Duration, ServerError> {
        if self.cancellation.is_cancelled() {
            return Err(unavailable());
        }
        Ok(self
            .wire
            .timeout_until(self.deadline)?
            .min(Duration::from_millis(20)))
    }

    fn read(&mut self, bytes: &mut [u8]) -> Result<usize, ServerError> {
        loop {
            self.stream
                .set_read_timeout(Some(self.timeout()?))
                .map_err(|_| unavailable())?;
            match self.stream.read(bytes) {
                Ok(count) => return Ok(count),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::Interrupted
                            | std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue;
                }
                Err(_) => return Err(unavailable()),
            }
        }
    }

    pub(super) fn write_all(&mut self, mut bytes: &[u8]) -> Result<(), ServerError> {
        while !bytes.is_empty() {
            self.stream
                .set_write_timeout(Some(self.timeout()?))
                .map_err(|_| unavailable())?;
            match self.stream.write(bytes) {
                Ok(0) => return Err(unavailable()),
                Ok(count) => bytes = &bytes[count..],
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::Interrupted
                            | std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue;
                }
                Err(_) => return Err(unavailable()),
            }
        }
        Ok(())
    }
}

pub(super) struct RawResponse {
    pub(super) status: u16,
    pub(super) headers: Vec<(String, String)>,
    pub(super) declared_content_length: Option<usize>,
    pub(super) body: Vec<u8>,
}

/// Reads one HTTP/1.1 response: the head bounded well past the header
/// ceiling, then the body capped one byte past the response ceiling.
pub(super) fn read_http_response(stream: &mut RpcIo<'_>) -> Result<RawResponse, ServerError> {
    let mut head = Vec::new();
    let mut buffer = [0u8; 1024];
    let head_end = loop {
        if let Some(position) = find_head_end(&head) {
            break position;
        }
        if head.len() > MAX_HEADER_BYTES * 4 {
            return Err(unavailable());
        }
        let read = stream.read(&mut buffer)?;
        if read == 0 {
            return Err(unavailable());
        }
        head.extend_from_slice(&buffer[..read]);
    };
    let head_text = std::str::from_utf8(&head[..head_end]).map_err(|_| unavailable())?;
    let mut lines = head_text.split("\r\n");
    let status_line = lines.next().ok_or_else(unavailable)?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(unavailable)?;
    let mut headers = Vec::new();
    let mut declared_content_length = None;
    let mut counted = 0usize;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(unavailable());
        };
        // The Go client counts the parsed header map, so trim first.
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim().to_owned();
        counted += name.len() + value.len() + 4;
        if name == "content-length" {
            declared_content_length = value.parse::<usize>().ok();
        }
        headers.push((name, value));
    }
    if counted > MAX_HEADER_BYTES {
        return Err(unavailable());
    }
    let mut body = head[head_end + 4..].to_vec();
    let cap = MAX_RESPONSE_BODY_BYTES + 1;
    while body.len() < cap {
        let read = stream.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buffer[..read]);
    }
    body.truncate(cap);
    Ok(RawResponse {
        status,
        headers,
        declared_content_length,
        body,
    })
}

fn find_head_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}
