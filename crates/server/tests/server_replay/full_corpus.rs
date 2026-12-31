use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::io::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use domain::{BlockPos, ChunkPos, CommandText, CompanionId, FiniteVec3, LookAngles, PlayerId};
use protocol::{LoginStart, PlayIntent, admit_login};
use server::agent::host::{CurrentWorld, DrainReport, PlanDispatch, PlanHost};
use server::agent::http::{AgentHttpWire, parse_canonical_uuid};
use server::agent::lease::{ControlPhase, LeaseConfig, LeaseController};
use server::agent::mcp::{FrozenTools, MCP_ENDPOINT_PATH, McpService, PlanningTools};
use server::agent::snapshot::{SnapshotEntropy, SnapshotRegistry};
use server::contracts::{
    AgentHandle, Clock, CompanionAction, Deadline, ServerError, ServerLimits, SessionKey,
    SnapshotPort, TickBudget, TransportKind,
};
use server::core::companion_ingress::{
    CompanionIngress, CompanionTaskGate, CompanionTaskGateParts,
};
use server::state::AuthorityState;
use sha2::{Digest, Sha256};
use storage::ItemStack;

const INVENTORY_ROWS: usize = 71;

fn rows_array(text: &str) -> &str {
    let rows_at = text.find("\"rows\"").expect("rows");
    let start = text[rows_at..].find('[').expect("rows array") + rows_at;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escape = false;
    for (offset, ch) in text[start..].char_indices() {
        if in_string {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return &text[start..=start + offset];
                }
            }
            _ => {}
        }
    }
    panic!("unclosed rows array");
}

fn row_field<'a>(row: &'a str, field: &str) -> &'a str {
    let needle = format!("\"{field}\": \"");
    let start = row
        .find(&needle)
        .unwrap_or_else(|| panic!("row is missing {field}"))
        + needle.len();
    let end = row[start..].find('"').expect("field end");
    &row[start..start + end]
}

fn row_objects(rows: &str) -> Vec<&str> {
    let mut objects = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut in_string = false;
    let mut escape = false;
    for (offset, ch) in rows.char_indices() {
        if in_string {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => {
                if depth == 0 {
                    start = offset;
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    objects.push(&rows[start..=offset]);
                }
            }
            _ => {}
        }
    }
    objects
}

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("repository root")
        .to_path_buf()
}

#[test]
fn inventory_rows_and_active_fixtures_are_valid() {
    let root = repository_root();
    let path = root.join("testdata/runtime-migration/server/capability-inventory.json");
    let text = std::fs::read_to_string(&path).expect("capability inventory");
    let rows = row_objects(rows_array(&text));
    assert_eq!(rows.len(), INVENTORY_ROWS, "no inventory row is dropped");

    let mut ids = BTreeSet::new();
    let mut ranges = BTreeMap::new();
    for row in &rows {
        let id = row_field(row, "id");
        assert!(!id.is_empty(), "empty capability id");
        assert!(ids.insert(id.to_owned()), "duplicate capability {id}");
        for field in [
            "source",
            "source_sha256",
            "fixture",
            "rust_node",
            "rust_test",
        ] {
            let _ = row_field(row, field);
        }
        let source = row_field(row, "source");
        let (file, range) = source.split_once("#bytes[").expect("byte range source");
        let range = range.strip_suffix(']').expect("range end");
        let (start, end) = range.split_once(':').expect("range bounds");
        let start = start.parse::<usize>().expect("range start");
        let end = end.parse::<usize>().expect("range end");
        assert!(start < end, "non-empty byte range for {id}");
        let digest = row_field(row, "source_sha256");
        let hex = digest.strip_prefix("sha256:").expect("digest prefix");
        assert!(
            hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "valid sha256 digest for {id}"
        );
        ranges.insert((file.to_owned(), start, end), digest.to_owned());
        let fixture = row_field(row, "fixture");
        for part in fixture.split(';') {
            let file = part.split_once('#').map(|(file, _)| file).unwrap_or(part);
            if file.starts_with("packages/") {
                continue;
            }
            assert!(root.join(file).is_file(), "fixture file is missing: {file}");
        }
    }

    assert!(!ranges.is_empty(), "the corpus tracks provenance ranges");
    println!(
        "inventory digest: {INVENTORY_ROWS} rows, {} provenance ranges validated",
        ranges.len()
    );
}

fn authority(seed: i64) -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        seed,
    )
    .unwrap()
}

fn admitted(tag: u8, name: &str) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = PlayerId::try_from_bytes(bytes).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    admit_login(inbound).expect("admitted login")
}

fn sequenced(sequence: u64) -> PlayIntent {
    PlayIntent::Sequenced {
        sequence,
        command: domain::Command::CloseContainer,
    }
}

fn logical_digest(
    state: &AuthorityState,
    sessions: &[SessionKey],
    events: &[Vec<String>],
    tick: u64,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(tick.to_be_bytes());
    for session in sessions {
        let facts = state.session(*session).expect("transcript session");
        hasher.update(session.get().to_be_bytes());
        hasher.update([facts.phase as u8]);
        hasher.update(facts.next_arrival.to_be_bytes());
        hasher.update(facts.last_applied_sequence.to_be_bytes());
    }
    for tick_events in events {
        hasher.update((tick_events.len() as u64).to_be_bytes());
        for event in tick_events {
            hasher.update((event.len() as u64).to_be_bytes());
            hasher.update(event.as_bytes());
        }
    }
    hasher.finalize().into()
}

fn replay_transcript() -> ([u8; 32], Vec<Vec<String>>) {
    let mut state = authority(7);
    let ada = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let bea = state
        .admit(admitted(2, "Bea"), TransportKind::Memory)
        .unwrap();
    state.submit(ada, sequenced(5)).unwrap();
    state.submit(ada, sequenced(6)).unwrap();
    state.submit(bea, sequenced(1)).unwrap();
    let first = state.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(first.tick, 0);
    assert_eq!(first.counters.stale, 0);
    let mut events = vec![
        first
            .events
            .iter()
            .map(|event| format!("{event:?}"))
            .collect::<Vec<_>>(),
    ];
    state.publish(first).unwrap();
    state.submit(ada, sequenced(4)).unwrap();
    state.submit(bea, sequenced(2)).unwrap();
    let second = state.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(second.tick, 1);
    assert_eq!(
        (second.counters.commands, second.counters.stale),
        (2, 1),
        "the older sequence refuses below the applied watermark"
    );
    events.push(
        second
            .events
            .iter()
            .map(|event| format!("{event:?}"))
            .collect::<Vec<_>>(),
    );
    state.publish(second).unwrap();
    let digest = logical_digest(&state, &[ada, bea], &events, state.next_tick());
    assert_eq!(state.next_tick(), 2);
    (digest, events)
}

#[test]
fn logical_state_and_events_match_across_runs() {
    let (first_digest, first_events) = replay_transcript();
    let (second_digest, second_events) = replay_transcript();
    assert_eq!(
        first_digest, second_digest,
        "logical replay is deterministic"
    );
    assert_eq!(
        first_events, second_events,
        "ordered events replay identically"
    );
    println!(
        "logical replay: 2 ticks, {} + {} ordered events, digest {:x?}",
        first_events[0].len(),
        first_events[1].len(),
        &first_digest[..8]
    );
}

const ISSUER_ID: &str = "99999999-9999-4999-8999-999999999999";
const COMPANION_ID: &str = "66666666-6666-4666-8666-666666666666";
const CLIENT_ID: &str = "22222222-2222-4222-8222-222222222222";
const NAMESPACE_ID: &str = "4d5e6f70-8192-4aa3-8b4f-3a4b5c6d7e8f";
const READY_LINE: &str = r#"{"status":"ready"}"#;
const READINESS_TIMEOUT: Duration = Duration::from_secs(15);
const TEARDOWN_TIMEOUT: Duration = Duration::from_secs(5);

struct StepClock {
    now: Mutex<Instant>,
}

impl StepClock {
    fn start() -> (Instant, Arc<Self>) {
        let now = Instant::now();
        (
            now,
            Arc::new(Self {
                now: Mutex::new(now),
            }),
        )
    }
}

impl Clock for StepClock {
    fn monotonic(&self) -> Instant {
        *self.now.lock().expect("clock")
    }

    fn unix_ms(&self) -> i64 {
        1_800_000_000_000
    }
}

struct CycleEntropy {
    next: Mutex<u8>,
}

impl CycleEntropy {
    fn zero() -> Arc<Self> {
        Arc::new(Self {
            next: Mutex::new(0),
        })
    }
}

impl SnapshotEntropy for CycleEntropy {
    fn fill(&self, out: &mut [u8; 32]) -> Result<(), ServerError> {
        let mut next = self.next.lock().expect("entropy");
        for slot in out.iter_mut() {
            *slot = *next;
            *next = next.wrapping_add(1);
        }
        Ok(())
    }
}

fn uuid_bytes(text: &str, what: &str) -> [u8; 16] {
    parse_canonical_uuid(text).unwrap_or_else(|| panic!("fixture identity parses: {what}"))
}

fn issuer_id() -> PlayerId {
    PlayerId::try_from_bytes(uuid_bytes(ISSUER_ID, "issuer")).expect("issuer id")
}

fn companion_id() -> CompanionId {
    CompanionId::try_from_bytes(uuid_bytes(COMPANION_ID, "companion")).expect("companion id")
}

fn client_id() -> server::contracts::ClientInstanceId {
    server::contracts::ClientInstanceId::try_from_bytes(uuid_bytes(CLIENT_ID, "client"))
        .expect("client id")
}

fn namespace_id() -> server::contracts::NamespaceId {
    server::contracts::NamespaceId::try_from_bytes(uuid_bytes(NAMESPACE_ID, "namespace"))
        .expect("namespace id")
}

fn tag_bytes(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn request_id(tag: u8) -> server::contracts::AgentRequestId {
    server::contracts::AgentRequestId::try_from_bytes(tag_bytes(tag)).expect("request id")
}

fn run_id(tag: u8) -> server::contracts::RunId {
    server::contracts::RunId::try_from_bytes(tag_bytes(tag)).expect("run id")
}

fn wall_deadline_ms() -> i64 {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("wall clock")
        .as_millis();
    i64::try_from(now_ms).expect("wall millis") + 60_000
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("mornlea-full-corpus-{}-{tag}", std::process::id()));
        if path.exists() {
            std::fs::remove_dir_all(&path).expect("clear stale temp dir");
        }
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn json_string(value: &str) -> String {
    let mut text = String::with_capacity(value.len() + 2);
    text.push('"');
    for unit in value.encode_utf16() {
        match unit {
            0x22 => text.push_str("\\\""),
            0x5C => text.push_str("\\\\"),
            0x0A => text.push_str("\\n"),
            0x0D => text.push_str("\\r"),
            0x09 => text.push_str("\\t"),
            0x00..=0x1F => text.push_str(&format!("\\u{unit:04x}")),
            _ => text.push(char::from_u32(u32::from(unit)).expect("string fragment")),
        }
    }
    text.push('"');
    text
}

fn sha256_file(path: &Path, what: &str) -> String {
    let bytes = std::fs::read(path).unwrap_or_else(|_| panic!("rebuild identity reads {what}"));
    format!("{:x}", Sha256::digest(bytes))
}

fn python_fixture() -> PathBuf {
    let text = std::env::var("MORNLEA_AGENT_PYTHON")
        .expect("explicit MORNLEA_AGENT_PYTHON fixture names the helper interpreter");
    let path = PathBuf::from(text);
    assert!(
        path.is_file(),
        "helper interpreter is missing: {}",
        path.display()
    );
    path
}

struct ChildOwner {
    child: Child,
    pid: u32,
    port: u16,
    stderr: Option<std::thread::JoinHandle<Vec<u8>>>,
    _temp: TempDir,
    source_sha: String,
    executable_sha: String,
    started: Instant,
    reaped: bool,
}

impl ChildOwner {
    fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn shutdown(&mut self, what: &str) {
        let stopwatch = Instant::now();
        let _ = self.child.kill();
        let mut status = None;
        while status.is_none() && stopwatch.elapsed() < TEARDOWN_TIMEOUT {
            match self.child.try_wait() {
                Ok(done) => status = done,
                Err(_) => break,
            }
            if status.is_none() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let stderr_bytes = if status.is_some() {
            self.stderr
                .take()
                .map(|reader| reader.join().unwrap_or_default())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        self.reaped = status.is_some();
        if !stderr_bytes.is_empty() {
            eprintln!(
                "agent child {what} stderr: {}",
                String::from_utf8_lossy(&stderr_bytes)
            );
        }
        println!(
            "agent child {what} stop: pid={} status={:?} stop_ms={} uptime_ms={} stderr_bytes={} source_sha256={} executable_sha256={}",
            self.pid,
            status,
            stopwatch.elapsed().as_millis(),
            self.started.elapsed().as_millis(),
            stderr_bytes.len(),
            self.source_sha,
            self.executable_sha,
        );
        assert!(
            status.is_some(),
            "helper child was not reaped within five seconds"
        );
    }
}

impl Drop for ChildOwner {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.try_wait();
        }
    }
}

fn parse_response(raw: &[u8]) -> Option<(u16, Vec<u8>)> {
    let split = raw.windows(4).position(|window| window == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let status = head
        .lines()
        .next()?
        .split_whitespace()
        .nth(1)?
        .parse::<u16>()
        .ok()?;
    Some((status, raw[split + 4..].to_vec()))
}

fn probe_once(addr: &str, path: &str, token: Option<&str>) -> Option<(u16, Vec<u8>)> {
    let mut stream = std::net::TcpStream::connect(addr).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\n");
    if let Some(token) = token {
        request.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    request.push_str("Connection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => raw.extend_from_slice(&chunk[..read]),
            Err(_) => break,
        }
    }
    parse_response(&raw)
}

fn await_probe(
    deadline: Instant,
    addr: &str,
    path: &str,
    token: Option<&str>,
    marker: &str,
    want: &str,
) {
    loop {
        if let Some((status, body)) = probe_once(addr, path, token)
            && status == 200
            && String::from_utf8_lossy(&body).contains(want)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{marker} probe never settled on {addr}{path}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn spawn_helper(tag: &str, token: &str) -> ChildOwner {
    let started = Instant::now();
    let deadline = started + READINESS_TIMEOUT;
    let python = python_fixture();
    let root = repository_root();
    let helper = root.join("agent/tests/integration/process.py");
    assert!(helper.is_file(), "helper source is missing");
    let source_sha = sha256_file(&helper, "helper source");
    let executable_sha = sha256_file(&python, "helper interpreter");

    let temp = TempDir::new(tag);
    let sqlite = temp.join("memory.sqlite3");
    let marker = temp.join("model-ready");
    let agent_dir = root.join("agent");

    let gateway = TcpListener::bind("127.0.0.1:0").expect("gateway listener");
    let port = gateway.local_addr().expect("gateway addr").port();
    let stdin = format!(
        "{{\"block_ready_path\":{},\"http_bearer_token\":{},\"port\":{},\"sqlite_path\":{}}}",
        json_string(&marker.to_string_lossy()),
        json_string(token),
        port,
        json_string(&sqlite.to_string_lossy()),
    );

    let raw = gateway.as_raw_fd();
    let mut command = Command::new(&python);
    command
        .arg(&helper)
        .arg("http-server")
        .current_dir(&agent_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PYTHONUNBUFFERED", "1")
        .env("HTTP_PROXY", "")
        .env("HTTPS_PROXY", "")
        .env("ALL_PROXY", "")
        .env("NO_PROXY", "*");
    unsafe {
        command.pre_exec(move || {
            if raw != 3 {
                if libc::dup2(raw, 3) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                libc::close(raw);
            }
            // A no-op self duplication keeps the close-on-exec flag, so
            // clear it explicitly: descriptor three must survive `exec`.
            let flags = libc::fcntl(3, libc::F_GETFD);
            if flags == -1 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::fcntl(3, libc::F_SETFD, flags & !libc::FD_CLOEXEC) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().expect("spawn helper child");
    drop(gateway);
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(stdin.as_bytes())
        .expect("helper stdin");
    let pid = child.id();

    let stdout = child.stdout.take().expect("piped stdout");
    let (ready_tx, ready_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let result = reader.read_line(&mut line).map(|_| line);
        let _ = ready_tx.send(result);
    });
    let remaining = deadline.saturating_duration_since(Instant::now());
    let line = ready_rx
        .recv_timeout(remaining)
        .expect("helper ready line")
        .expect("helper stdout");
    assert_eq!(
        line.trim_end(),
        READY_LINE,
        "helper readiness line names the exact status"
    );

    let addr = format!("127.0.0.1:{port}");
    await_probe(
        deadline,
        &addr,
        "/livez",
        None,
        "live",
        r#""status":"live""#,
    );
    await_probe(
        deadline,
        &addr,
        "/readyz",
        Some(token),
        "ready",
        r#""status":"ready""#,
    );

    let stderr = child.stderr.take().expect("piped stderr");
    let stderr_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut locked = stderr;
        let _ = locked.read_to_end(&mut bytes);
        bytes
    });

    println!(
        "agent child {tag} start: pid={pid} port={port} source_sha256={source_sha} executable_sha256={executable_sha}",
    );
    ChildOwner {
        child,
        pid,
        port,
        stderr: Some(stderr_reader),
        _temp: temp,
        source_sha,
        executable_sha,
        started,
        reaped: false,
    }
}

fn serve_mcp(clock: &Arc<StepClock>) -> (SnapshotRegistry, McpService) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("mcp listener");
    let endpoint = format!(
        "http://{}{MCP_ENDPOINT_PATH}",
        listener.local_addr().expect("mcp addr")
    );
    let registry = SnapshotRegistry::try_new(clock.clone(), CycleEntropy::zero(), endpoint)
        .expect("snapshot registry");
    let tools: Arc<dyn PlanningTools> = Arc::new(FrozenTools);
    let service = McpService::try_new_with(registry.clone(), tools, listener).expect("mcp service");
    (registry, service)
}

fn acquire_lease(clock: &Arc<StepClock>, endpoint: &str, token: &str) -> LeaseController {
    let wire = AgentHttpWire::try_new(endpoint, token, clock.clone()).expect("loopback wire");
    let agent = LeaseController::try_new(
        LeaseConfig {
            client_instance_id: client_id(),
            namespace_id: namespace_id(),
        },
        Arc::new(wire),
        clock.clone(),
    )
    .expect("lease controller");
    agent.refresh();
    assert!(
        agent.current_lease().is_some(),
        "helper gateway admits the acquire"
    );
    agent
}

fn target_pos() -> BlockPos {
    BlockPos::new(8, 63, -2)
}

fn target_chunk() -> ChunkPos {
    ChunkPos::new(0, -1)
}

fn finite(values: [f32; 3]) -> FiniteVec3 {
    FiniteVec3::try_new(values).expect("fixture position")
}

fn angles(yaw: f32, pitch: f32) -> LookAngles {
    LookAngles::try_new(yaw, pitch).expect("fixture look")
}

fn fixture_inventory() -> [ItemStack; 36] {
    let mut inventory = std::array::from_fn(|_| ItemStack {
        item: 0,
        count: 0,
        durability: 0,
        components: None,
    });
    inventory[0] = ItemStack {
        item: 1,
        count: 64,
        durability: 0,
        components: None,
    };
    inventory[4] = ItemStack {
        item: 14,
        count: 1,
        durability: 0,
        components: None,
    };
    inventory
}

fn plan_snapshot(instruction: &str, source_tick: u64) -> server::contracts::PlanningSnapshot {
    let origin = BlockPos::new(-11, 56, -18);
    let mut ready = vec![0u8; 137];
    for bit in 0..1089 {
        ready[bit / 8] |= 1 << (bit % 8);
    }
    let heights = vec![63i16; 1089];
    let mut blocks = vec![0u16; 18_513];
    let dx = (target_pos().x() - origin.x()) as usize;
    let dy = (target_pos().y() - origin.y()) as usize;
    let dz = (target_pos().z() - origin.z()) as usize;
    blocks[(dx * 17 + dy) * 33 + dz] = 2;
    server::contracts::PlanningSnapshot::try_new(server::contracts::PlanningSnapshotParts {
        source_tick,
        world_time_ticks: 1200,
        instruction: CommandText::try_from_canonical(instruction.to_owned())
            .expect("snapshot instruction"),
        issuer: server::contracts::SnapshotIssuer {
            player_id: issuer_id(),
            position: finite([4.5, 64.0, -1.5]),
            look: angles(90.0, 0.0),
            look_hit: Some(target_pos()),
        },
        companion: server::contracts::SnapshotCompanion {
            companion_id: companion_id(),
            position: finite([5.5, 64.0, -1.5]),
            look: angles(0.0, 0.0),
            task_status: server::contracts::SnapshotTaskStatusText::try_new("规划中".to_owned())
                .expect("task status"),
            inventory: fixture_inventory(),
        },
        online_players: vec![server::contracts::SnapshotPlayer {
            player_id: issuer_id(),
            position: finite([4.5, 64.0, -1.5]),
            look: angles(90.0, 0.0),
            look_hit: Some(target_pos()),
        }],
        chunk_revisions: vec![server::contracts::SnapshotChunkRevision {
            pos: target_chunk(),
            revision: 17,
        }],
        exposed_blocks: vec![server::contracts::SnapshotBlock {
            position: target_pos(),
            block_id: 2,
        }],
        terrain: server::contracts::SnapshotTerrain::try_new(
            origin,
            [33, 17, 33],
            ready,
            heights,
            blocks,
        )
        .expect("fixture terrain"),
    })
    .expect("fixture snapshot")
}

fn plan_world(tick: u64) -> CurrentWorld {
    let mut blocks = BTreeMap::new();
    blocks.insert(target_pos(), 2);
    let mut chunk_revisions = BTreeMap::new();
    chunk_revisions.insert(target_chunk(), 17);
    let mut online_players = BTreeMap::new();
    online_players.insert(issuer_id(), [4.5, 64.0, -1.5]);
    CurrentWorld {
        tick,
        blocks,
        chunk_revisions,
        inventory: fixture_inventory(),
        online_players,
    }
}

fn drain_plan_until(
    host: &mut PlanHost,
    agent: &mut LeaseController,
    snapshots: &mut SnapshotRegistry,
    clock: &Arc<StepClock>,
    timeout: Duration,
) -> DrainReport {
    let deadline = Instant::now() + timeout;
    loop {
        let report = host
            .drain_outcomes(agent, snapshots, &**clock)
            .expect("drain polls");
        if report.completed > 0 || report.failed > 0 {
            return report;
        }
        assert!(Instant::now() < deadline, "plan outcome never settled");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn real_agent_candidate_admitted_and_stale_refused() {
    let token = "corpus-child-token";
    let mut child = spawn_helper("corpus-agent", token);
    let (_start, clock) = StepClock::start();
    let (mut snapshots, mcp) = serve_mcp(&clock);
    let mut agent = acquire_lease(&clock, &child.endpoint(), token);
    let (lease_id, fence) = agent.current_lease().expect("acquire admitted");
    let mut host = PlanHost::new();

    let ticket = host
        .dispatch_plan(
            &mut agent,
            &mut snapshots,
            &*clock,
            PlanDispatch {
                companion: companion_id(),
                generation: 7,
                request_id: request_id(40),
                run_id: run_id(41),
                client: client_id(),
                namespace: namespace_id(),
                lease: lease_id,
                lease_fence: fence,
                snapshot: plan_snapshot("采一块石头", 99),
                source_tick: 99,
                deadline_unix_ms: wall_deadline_ms(),
            },
        )
        .expect("dispatch admits");
    assert_eq!(ticket.attempt, 1);

    let drained = drain_plan_until(
        &mut host,
        &mut agent,
        &mut snapshots,
        &clock,
        Duration::from_secs(20),
    );
    if drained.completed != 1 {
        panic!(
            "plan outcome missing: report={drained:?} failures={:?}",
            host.take_failures()
        );
    }
    assert_eq!(drained.failed, 0);

    let installed = host.install(99, fence, &plan_world(99));
    assert_eq!(installed.installed, 1);
    assert_eq!(installed.envelopes.len(), 1);
    assert!(installed.rejected.is_empty());
    let envelope = installed
        .envelopes
        .into_iter()
        .next()
        .expect("one permitted effect");
    assert_eq!(envelope.companion_id, companion_id());
    assert_eq!(envelope.source_tick, 99);
    assert_ne!(envelope.snapshot_digest, [0u8; 32]);
    match envelope.action {
        CompanionAction::MineHold { target } => assert_eq!(target, target_pos()),
        other => panic!("expected mine hold, got {other:?}"),
    }

    let mut ingress = CompanionIngress::try_new().expect("ingress");
    let gate = CompanionTaskGate::try_new(CompanionTaskGateParts {
        companion_id: envelope.companion_id,
        request_id: envelope.request_id,
        run_id: envelope.run_id,
        snapshot_id: envelope.snapshot_id,
        snapshot_digest: envelope.snapshot_digest,
        generation: envelope.generation,
        attempt: envelope.attempt,
    })
    .expect("task gate");
    let receipt = ingress
        .admit(&gate, 99, envelope.clone())
        .expect("live candidate admits");
    assert_eq!(receipt.tick(), 99);
    let mut state = authority(7);
    let authority_receipt = state
        .submit_companion(envelope.clone())
        .expect("authority queues");
    assert_eq!(authority_receipt.tick(), state.next_tick());
    assert_eq!(
        state.submit_companion(envelope.clone()),
        Err(ServerError::InvalidInput {
            field: "companion_action"
        }),
        "duplicate authority submission reports its refusal"
    );
    let publication = state.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(publication.tick, state.next_tick() - 1);
    state.publish(publication).unwrap();

    assert_eq!(
        ingress.admit(&gate, 99, envelope.clone()),
        Err(ServerError::InvalidInput {
            field: "companion_action"
        }),
        "duplicate candidate reports its refusal"
    );

    let superseded = CompanionTaskGate::try_new(CompanionTaskGateParts {
        companion_id: envelope.companion_id,
        request_id: envelope.request_id,
        run_id: envelope.run_id,
        snapshot_id: envelope.snapshot_id,
        snapshot_digest: envelope.snapshot_digest,
        generation: envelope.generation + 1,
        attempt: envelope.attempt,
    })
    .expect("superseding gate");
    assert_eq!(
        ingress.admit(&superseded, 99, envelope),
        Err(ServerError::InvalidInput {
            field: "companion_generation"
        }),
        "stale generation reports its refusal"
    );

    snapshots.close().expect("registry closes");
    mcp.close_until(Deadline::at(Instant::now() + Duration::from_secs(5)))
        .expect("mcp closes");
    assert!(
        mcp.wait_done(Duration::from_secs(5)).is_some(),
        "model serve loop settles"
    );
    agent
        .close(Deadline::after(clock.monotonic(), Duration::from_secs(5)).expect("close deadline"))
        .expect("agent closes");
    assert_eq!(agent.control_phase(), ControlPhase::Closed);
    child.shutdown("corpus-agent");
}
