use super::{
    Args, AtomicFiles, CONTROL_TIMEOUT, ControlSocket, MAX_CONTROL_REQUEST_BYTES,
    MAX_SHUTDOWN_DEADLINE_MS, fail, load_manifest, store_manifest,
};
use std::fs;
use std::time::Instant;

pub(super) fn manifest_field<'a>(manifest: &'a serde_json::Value, field: &str) -> &'a str {
    manifest
        .get(field)
        .and_then(|value| value.as_str())
        .unwrap_or_else(|| fail("invalid_manifest", &format!("missing {field}")))
}
pub(super) fn reply_status(
    stream: &mut impl ControlSocket,
    deadline: Instant,
    nonce: &str,
    phase: &str,
    world_closed: bool,
) {
    let line = serde_json::json!({
        "nonce": nonce,
        "phase": phase,
        "final_tick": 0,
        "world_closed": world_closed,
    });
    let mut text = serde_json::to_string(&line).expect("status renders");
    text.push('\n');
    write_control_reply(stream, deadline, text.as_bytes());
}
pub(super) fn reply_error(stream: &mut impl ControlSocket, deadline: Instant, code: &str) {
    let line = serde_json::json!({ "error": code });
    let mut text = serde_json::to_string(&line).expect("error renders");
    text.push('\n');
    write_control_reply(stream, deadline, text.as_bytes());
}
pub(super) fn write_control_reply(
    stream: &mut impl ControlSocket,
    deadline: Instant,
    mut bytes: &[u8],
) {
    while !bytes.is_empty() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return;
        };
        if remaining.is_zero() || stream.set_write_timeout(Some(remaining)).is_err() {
            return;
        }
        match stream.write(bytes) {
            Ok(0) => return,
            Ok(count) => bytes = &bytes[count..],
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
    }
    // Both adapters are unbuffered sockets, so completion needs no flush
    // that could perform another operation after the deadline.
}
/// Accepts local control connections until an orderly `shutdown` quiesces
/// the store and exits the process, releasing the world lock exactly once.
pub(super) fn serve_control(args: &Args, nonce: &str, files: &mut AtomicFiles) {
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixListener;
        if let Some(parent) = args.control_socket.parent()
            && !parent.as_os_str().is_empty()
            && fs::create_dir_all(parent).is_err()
        {
            fail("invalid_manifest", "control socket parent not writable");
        }
        let _ = fs::remove_file(&args.control_socket);
        let listener = UnixListener::bind(&args.control_socket)
            .unwrap_or_else(|_| fail("activation_failed", "control socket is not bindable"));
        for incoming in listener.incoming() {
            let stream = match incoming {
                Ok(stream) => stream,
                Err(_) => continue,
            };
            if handle_connection(stream, args, nonce, files) {
                return;
            }
        }
    }
    #[cfg(not(unix))]
    {
        serve_control_tcp(args, nonce, files);
    }
}
/// Returns true once the process must exit after an orderly shutdown.
pub(super) fn handle_connection(
    mut stream: impl ControlSocket,
    args: &Args,
    nonce: &str,
    files: &mut AtomicFiles,
) -> bool {
    let deadline = Instant::now() + CONTROL_TIMEOUT;
    // The extra byte detects an oversized request without waiting for its
    // newline or allocating storage from a client-controlled length.
    let mut bytes = [0; MAX_CONTROL_REQUEST_BYTES + 1];
    let mut used = 0;
    let line_end = loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return false;
        };
        if remaining.is_zero() || stream.set_read_timeout(Some(remaining)).is_err() {
            return false;
        }
        match stream.read(&mut bytes[used..]) {
            Ok(0) => {
                reply_error(&mut stream, deadline, "malformed");
                return false;
            }
            Ok(count) => {
                used += count;
                if let Some(end) = bytes[..used].iter().position(|byte| *byte == b'\n') {
                    break end;
                }
                if used > MAX_CONTROL_REQUEST_BYTES {
                    reply_error(&mut stream, deadline, "malformed");
                    return false;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        }
    };
    let request: serde_json::Value = match serde_json::from_slice(&bytes[..line_end]) {
        Ok(request) => request,
        Err(_) => {
            reply_error(&mut stream, deadline, "malformed");
            return false;
        }
    };
    match request.get("op").and_then(|op| op.as_str()) {
        Some("status") => {
            reply_status(&mut stream, deadline, nonce, current_phase(args), false);
            false
        }
        Some("shutdown") => {
            let requested_ms = request.get("deadline_ms").and_then(|value| value.as_u64());
            match requested_ms {
                Some(ms) if (1..=MAX_SHUTDOWN_DEADLINE_MS).contains(&ms) => {
                    orderly_shutdown(args, nonce, files, &mut stream, deadline)
                }
                _ => {
                    reply_error(&mut stream, deadline, "deadline_exceeds_max");
                    false
                }
            }
        }
        _ => {
            reply_error(&mut stream, deadline, "unknown_op");
            false
        }
    }
}
pub(super) fn current_phase(args: &Args) -> &'static str {
    let text = fs::read_to_string(&args.manifest).unwrap_or_default();
    let manifest: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    match manifest.get("phase").and_then(|phase| phase.as_str()) {
        Some("StopRequested") => "StopRequested",
        _ => "RustRunning",
    }
}
/// Marks `StopRequested`, closes the store without releasing the process
/// lock, reports `Quiescent`, records the manifest, and exits. A close
/// failure retains `StopRequested` with the named error and a nonzero exit
/// so rollback refuses to start the previous writer.
pub(super) fn orderly_shutdown(
    args: &Args,
    nonce: &str,
    files: &mut AtomicFiles,
    stream: &mut impl ControlSocket,
    deadline: Instant,
) -> bool {
    let mut manifest = load_manifest(&args.manifest);
    manifest["phase"] = serde_json::Value::from("StopRequested");
    store_manifest(&args.manifest, &manifest);
    match files.close() {
        Ok(()) => {
            reply_status(stream, deadline, nonce, "Quiescent", true);
            manifest["phase"] = serde_json::Value::from("Quiescent");
            manifest["last_error"] = serde_json::Value::Null;
            store_manifest(&args.manifest, &manifest);
            std::process::exit(0);
        }
        Err(_) => {
            manifest["last_error"] =
                serde_json::json!({ "code": "shutdown_failed", "detail": "store close refused" });
            store_manifest(&args.manifest, &manifest);
            reply_error(stream, deadline, "shutdown_failed");
            eprintln!("FAIL shutdown_failed store close refused");
            std::process::exit(1);
        }
    }
}
#[cfg(not(unix))]
pub(super) fn serve_control_tcp(args: &Args, nonce: &str, files: &mut AtomicFiles) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap_or_else(|_| fail("writer_live", "control socket is already owned"));
    let port = listener.local_addr().expect("control addr").port();
    fs::write(&args.control_socket, port.to_string())
        .unwrap_or_else(|_| fail("invalid_manifest", "control socket path not writable"));
    for incoming in listener.incoming() {
        let stream = match incoming {
            Ok(stream) => stream,
            Err(_) => continue,
        };
        if handle_connection(stream, args, nonce, files) {
            return;
        }
    }
}
