//! Agent service endpoint spellings and wire request targets.
//!
//! Acceptance follows strict HTTP loopback rules: scheme `http` in any case,
//! no userinfo, empty query and fragment, valid path escapes, optional port in
//! `1..65535` (leading zeros allowed), and a loopback IP literal host
//! (IPv4-mapped loopback included, zones excluded). Trailing slashes are
//! trimmed before appending the route, so a trailing `?` moves the route into
//! the query and an empty `#` drops it.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use server::agent::http::{AgentEndpoint, AgentHttpWire};
use server::agent::lease::{AgentWire, RpcCancellation};
use server::contracts::{
    AgentRequest, AgentRequestId, BaseIdentity, ClientInstanceId, Clock, Deadline, NamespaceId,
};

const ROUTE: &str = "/v1/namespaces/acquire";

/// Accepted endpoint spellings paired with expected `(dial_addr, request_line, host)`.
/// `{P}` is a live loopback port owned by the test.
const ACCEPTED_CASES: &[(&str, &str, &str, &str)] = &[
    (
        "http://127.0.0.1:{P}",
        "127.0.0.1:{P}",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "HTTP://127.0.0.1:{P}",
        "127.0.0.1:{P}",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "hTtP://[::1]:{P}/",
        "[::1]:{P}",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "[::1]:{P}",
    ),
    (
        "http://127.0.0.1:0{P}",
        "127.0.0.1:{P}",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:0{P}",
    ),
    (
        "http://127.0.0.1:00000{P}",
        "127.0.0.1:{P}",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:00000{P}",
    ),
    (
        "HTTP://[::1]:0{P}/agent/v1?",
        "[::1]:{P}",
        "POST /agent/v1?/v1/namespaces/acquire HTTP/1.1",
        "[::1]:0{P}",
    ),
    (
        "http://127.0.0.1:{P}/agent/v1/",
        "127.0.0.1:{P}",
        "POST /agent/v1/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}///",
        "127.0.0.1:{P}",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "HTTP://127.0.0.1:{P}/AGENT",
        "127.0.0.1:{P}",
        "POST /AGENT/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}?",
        "127.0.0.1:{P}",
        "POST /?/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/a?",
        "127.0.0.1:{P}",
        "POST /a?/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/a/?",
        "127.0.0.1:{P}",
        "POST /a/?/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/#",
        "127.0.0.1:{P}",
        "POST / HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://[::1]:{P}#",
        "[::1]:{P}",
        "POST / HTTP/1.1",
        "[::1]:{P}",
    ),
    (
        "http://127.0.0.1:{P}?#",
        "127.0.0.1:{P}",
        "POST /? HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://[::1]:{P}/agent/v1?#",
        "[::1]:{P}",
        "POST /agent/v1? HTTP/1.1",
        "[::1]:{P}",
    ),
    (
        "http://[0:0:0:0:0:0:0:1]:{P}",
        "[::1]:{P}",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "[0:0:0:0:0:0:0:1]:{P}",
    ),
    (
        "http://[::ffff:127.0.0.1]:{P}",
        "127.0.0.1:{P}",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "[::ffff:127.0.0.1]:{P}",
    ),
    (
        "http://127.0.0.1:{P}/agent%2Fv1",
        "127.0.0.1:{P}",
        "POST /agent%2Fv1/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/a%2f",
        "127.0.0.1:{P}",
        "POST /a%2f/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/a%41",
        "127.0.0.1:{P}",
        "POST /a%41/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/a%20b",
        "127.0.0.1:{P}",
        "POST /a%20b/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/a b",
        "127.0.0.1:{P}",
        "POST /a%20b/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/a%41 b",
        "127.0.0.1:{P}",
        "POST /aA%20b/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/ü",
        "127.0.0.1:{P}",
        "POST /%C3%BC/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}//double//",
        "127.0.0.1:{P}",
        "POST //double/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/a!$&'()*+,;=:@[]",
        "127.0.0.1:{P}",
        "POST /a!$&'()*+,;=:@[]/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/a\"b",
        "127.0.0.1:{P}",
        "POST /a%22b/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:{P}/a<b>{}|\\^`",
        "127.0.0.1:{P}",
        "POST /a%3Cb%3E%7B%7D%7C%5C%5E%60/v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1:{P}",
    ),
    (
        "http://127.0.0.1:/",
        "127.0.0.1:80",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1",
    ),
    (
        "http://127.0.0.1",
        "127.0.0.1:80",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "127.0.0.1",
    ),
    (
        "http://127.9.9.9",
        "127.9.9.9:80",
        "POST /v1/namespaces/acquire HTTP/1.1",
        "127.9.9.9",
    ),
    (
        "http://[::ffff:127.0.0.2]/#",
        "127.0.0.2:80",
        "POST / HTTP/1.1",
        "[::ffff:127.0.0.2]",
    ),
];

/// Spellings refused by both `AgentEndpoint::parse` and `AgentHttpWire::try_new`.
const REFUSED_CASES: &[&str] = &[
    "",
    "https://127.0.0.1",
    "http://localhost:1",
    "http://192.168.0.1:1",
    "http://user@127.0.0.1",
    "http://127.0.0.1/?a",
    "http://127.0.0.1/#a",
    "http://127.0.0.1:{P}/#/",
    "http://127.0.0.1:0",
    "http://127.0.0.1:65536",
    "http://127.0.0.1/%zz",
    "http://::1:80",
    "http://[127.0.0.1]:80",
    "http://[::1%25lo]:80",
    "http://127.0.0.01",
    "http:127.0.0.1",
    "http:/127.0.0.1",
    "http://x[::1]:{P}",
    "http://abc[::1]:{P}/agent",
    "http://x[::1]:80",
    "http://[[::1]:80",
];

struct WallClock;

impl Clock for WallClock {
    fn monotonic(&self) -> Instant {
        Instant::now()
    }

    fn unix_ms(&self) -> i64 {
        1_800_000_000_000
    }
}

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn acquire() -> AgentRequest {
    AgentRequest::Acquire(BaseIdentity {
        request_id: AgentRequestId::try_from_bytes(uuid(1)).unwrap(),
        client_instance_id: ClientInstanceId::try_from_bytes(uuid(2)).unwrap(),
        namespace_id: NamespaceId::try_from_bytes(uuid(3)).unwrap(),
    })
}

/// One loopback port listening on both IPv4 and IPv6 loopback.
struct DualListener {
    port: u16,
    v4: TcpListener,
    v6: TcpListener,
}

impl DualListener {
    fn bind() -> Self {
        for _ in 0..64 {
            let v4 = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = v4.local_addr().unwrap().port();
            if let Ok(v6) = TcpListener::bind(("::1", port)) {
                return Self { port, v4, v6 };
            }
        }
        panic!("no loopback port free on both families");
    }

    fn for_address(&self, address: SocketAddr) -> &TcpListener {
        if address.is_ipv4() {
            &self.v4
        } else {
            &self.v6
        }
    }
}

fn with_port(form: &str, port: u16) -> String {
    form.replace("{P}", &port.to_string())
}

/// Sends one acquire through the real Rust wire and returns the request line
/// and `Host` header the listener received.
fn rust_capture(wire: &AgentHttpWire, listener: &TcpListener) -> (String, String) {
    let listener = listener.try_clone().unwrap();
    let peer = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            assert_eq!(stream.read(&mut byte).unwrap(), 1, "request head ended");
            head.push(byte[0]);
            assert!(head.len() <= 16_384, "request head bounded");
        }
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let text = String::from_utf8(head).unwrap();
        let mut lines = text.split("\r\n");
        let line = lines.next().unwrap().to_owned();
        let host = lines
            .filter_map(|header| header.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("host"))
            .map(|(_, value)| value.trim().to_owned())
            .unwrap_or_default();
        (line, host)
    });
    let deadline = Deadline::after(Instant::now(), Duration::from_secs(5)).unwrap();
    assert!(
        wire.rpc_cancellable(acquire(), deadline, &RpcCancellation::default())
            .is_err(),
        "a 404 never publishes a response"
    );
    peer.join().unwrap()
}

/// Every accepted spelling yields the expected dial address, request target, and
/// `Host` header; the live-port spellings are also checked on the real wire.
#[test]
fn accepted_endpoint_spellings_send_expected_request() {
    let listener = DualListener::bind();
    let clock: Arc<dyn Clock + Send + Sync> = Arc::new(WallClock);
    for &(form, dial_template, request_line, host_template) in ACCEPTED_CASES {
        let endpoint = with_port(form, listener.port);
        let expected_dial = with_port(dial_template, listener.port);
        let expected_host = with_port(host_template, listener.port);
        let parsed = AgentEndpoint::parse(&endpoint)
            .unwrap_or_else(|error| panic!("{form}: Rust refused an accepted endpoint: {error:?}"));
        let target = parsed.request_target(ROUTE);
        assert_eq!(
            (
                parsed.socket_address().to_string(),
                format!("POST {target} HTTP/1.1"),
                parsed.host_header().to_owned(),
            ),
            (
                expected_dial,
                request_line.to_owned(),
                expected_host.clone()
            ),
            "{form}"
        );
        if form.contains("{P}") {
            let wire = AgentHttpWire::try_new(&endpoint, "secret", clock.clone())
                .unwrap_or_else(|error| panic!("{form}: wire refused: {error:?}"));
            let captured = rust_capture(&wire, listener.for_address(parsed.socket_address()));
            assert_eq!(
                captured,
                (request_line.to_owned(), expected_host),
                "{form}: real wire bytes"
            );
        }
    }
}

/// Refused spellings construct no Rust endpoint and no wire.
#[test]
fn refused_endpoint_spellings_refuse_typed() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let clock: Arc<dyn Clock + Send + Sync> = Arc::new(WallClock);
    for &form in REFUSED_CASES {
        let endpoint = with_port(form, port);
        assert!(AgentEndpoint::parse(&endpoint).is_err(), "{form}");
        assert!(
            AgentHttpWire::try_new(&endpoint, "secret", clock.clone()).is_err(),
            "{form}"
        );
    }
}
