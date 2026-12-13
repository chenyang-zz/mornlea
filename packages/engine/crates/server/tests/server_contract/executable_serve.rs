#![cfg(unix)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use domain::{CompanionId, Identities};
use protocol::{
    ClientHello, ClientPacket, LoginStart, LoginSuccess, ProtocolCodec, ServerPacket, State,
    encode_uvarint, read_frame_ref,
};
use server::contracts::{
    DiskBackend, OwnedSnapshot, SaveKey, SaveRequest, SaveTicket, SaveUrgency, SaveValue,
    ServerError,
};
use server::store::disk::{DiskOptions, DiskStore};
use server::transport::memory::MemoryTransport;
use storage::{
    COMPANION_TASK_RUNNING, CompanionBody, CompanionSave, Inventory, Metadata, MetadataChunkPos,
    PlanStep, PlayerId, StoredCompanionQueue, StoredCompanionTask,
};

fn service_command(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mornlea-server"));
    cmd.env("HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .env("MORNLEA_TEST_AGENT_KEY", "test-token")
        .args(["--serve", "--world"])
        .arg(root)
        .args(["--listen", "127.0.0.1:0"]);
    cmd
}

struct Server {
    child: Child,
    stdout: PathBuf,
    stderr: PathBuf,
    addr: std::net::SocketAddr,
}

impl Server {
    fn start(root: &Path, flags: &[&str]) -> Self {
        let stdout = root.join("serve.stdout");
        let stderr = root.join("serve.stderr");
        let child = service_command(root)
            .args(flags)
            .stdout(fs::File::create(&stdout).unwrap())
            .stderr(fs::File::create(&stderr).unwrap())
            .spawn()
            .unwrap();
        let mut server = Self {
            child,
            stdout,
            stderr,
            addr: "127.0.0.1:0".parse().unwrap(),
        };
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            let output = server.output();
            if let Some(line) = output
                .split_terminator('\n')
                .find(|line| line.contains("serve ready"))
                && output.ends_with('\n')
            {
                server.addr = line.rsplit_once(" listen=").unwrap().1.parse().unwrap();
                return server;
            }
            if server.child.try_wait().unwrap().is_some() || Instant::now() >= until {
                panic!(
                    "server did not start: {output} {}",
                    fs::read_to_string(&server.stderr).unwrap()
                );
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect_timeout(&self.addr, Duration::from_secs(5)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
    }

    fn output(&self) -> String {
        fs::read_to_string(&self.stdout).unwrap()
    }

    fn stop(mut self) -> String {
        let status = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
        let until = Instant::now() + Duration::from_secs(35);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(
                    status.success(),
                    "shutdown failed: {}",
                    fs::read_to_string(&self.stderr).unwrap()
                );
                let output = self.output();
                assert!(output.contains("serve stopped ticks="), "{output}");
                return output;
            }
            assert!(Instant::now() < until, "shutdown deadline");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.child.try_wait().is_ok_and(|status| status.is_none()) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn serve_once(root: &Path) -> std::process::Output {
    service_command(root)
        .args(["--max-ticks", "1"])
        .output()
        .unwrap()
}

#[test]
fn serve_restarts_without_unscheduled_warmup_ticks() {
    let root = tempfile_world("restart");
    for expected in [2, 4] {
        let output = serve_once(&root);
        assert!(output.status.success(), "{output:?}");
        let metadata =
            storage::decode_world_metadata(&fs::read(root.join("world.meta")).unwrap()).unwrap();
        assert_eq!(metadata.world_time_ticks, expected);
    }
}

#[test]
fn serve_persists_new_overworld_spawn_anchor_and_keeps_loaded_anchors() {
    let root = tempfile_world("spawn-anchor");
    let path = root.join("world.meta");
    let output = serve_once(&root);
    assert!(output.status.success(), "{output:?}");
    let mut metadata = storage::decode_world_metadata(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(metadata.seed, 42);
    assert_ne!(metadata.spawn_anchor, MetadataChunkPos { x: 0, z: 0 });
    assert_eq!(
        metadata.depths_spawn_anchor,
        MetadataChunkPos { x: 0, z: 0 }
    );

    metadata.spawn_anchor = MetadataChunkPos { x: 0, z: 0 };
    metadata.depths_spawn_anchor = MetadataChunkPos { x: -3, z: 7 };
    fs::write(&path, storage::encode_world_metadata(&metadata).unwrap()).unwrap();
    let output = serve_once(&root);
    assert!(output.status.success(), "{output:?}");
    let loaded = storage::decode_world_metadata(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(loaded.spawn_anchor, metadata.spawn_anchor);
    assert_eq!(loaded.depths_spawn_anchor, metadata.depths_spawn_anchor);
}

#[test]
fn serve_refuses_corrupt_mob_families_before_writing() {
    for file in ["hostile_mobs.bin", "passive_mobs.bin"] {
        let root = tempfile_world(file);
        fs::write(root.join(file), b"corrupt").unwrap();
        let output = serve_once(&root);
        assert!(!output.status.success(), "{output:?}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("serve ready"));
        assert_eq!(fs::read(root.join(file)).unwrap(), b"corrupt");
    }
}

#[test]
fn serve_resolves_default_config_before_opening_the_world() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile_world("default-config");
    let config = if cfg!(target_vendor = "apple") {
        root.join("Library/Application Support/mornlea")
    } else {
        root.join("mornlea")
    };
    fs::create_dir_all(&config).unwrap();
    fs::set_permissions(&config, fs::Permissions::from_mode(0o700)).unwrap();
    let path = config.join("config.json");
    fs::write(&path, br#"{"version":999}"#).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let output = serve_once(&root);
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("unsupported version"));
    assert!(!root.join("world.meta").exists());
    assert_eq!(fs::read(path).unwrap(), br#"{"version":999}"#);
}

#[test]
fn serve_mode_runs_max_ticks_and_exits() {
    let root = tempfile_world("max-ticks");
    let config = root.join("config.json");
    fs::write(
        &config,
        br#"{"sim":{"fluidUpdatesPerTick":65536,"fluidRescanCellsPerTick":1048576}}"#,
    )
    .unwrap();
    let started = Instant::now();
    let output = service_command(&root)
        .arg("--config")
        .arg(&config)
        .args(["--max-ticks", "3"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "status={} stdout={stdout} stderr={stderr}",
        output.status
    );
    assert!(
        stdout.contains("serve ready"),
        "missing ready banner: {stdout}"
    );
    assert!(
        stdout.contains("serve stopped ticks=3"),
        "missing stop line: {stdout}"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(100),
        "finished too fast for 20 TPS pacing: {:?}",
        started.elapsed()
    );
}

#[test]
fn serve_mode_without_max_ticks_stops_on_sigterm() {
    let root = tempfile_world("sigterm-stop");
    Server::start(&root, &[]).stop();
}

#[test]
fn serve_cross_peer_remote_player_despawn() {
    let root = tempfile_world("cross-peer-despawn");
    let passives = storage::PassiveMobs {
        revision: 5,
        records: vec![storage::PassiveMob {
            id: 701,
            dimension: 0,
            position: [8.5, 72.0, 8.5],
            velocity: [0.0; 3],
            on_ground: false,
            yaw: 0.5,
            health: 17,
        }],
    };
    fs::write(
        root.join("passive_mobs.bin"),
        storage::encode_passive_mobs(&passives).unwrap(),
    )
    .unwrap();
    let server = Server::start(&root, &[]);
    let mut keeper = server.connect();
    handshake_login_as(&mut keeper, 0x31, "Keeper");
    let mut leaver = server.connect();
    let leaving_id = domain::PlayerId::try_from_bytes(raw_id(0x32)).unwrap();
    handshake_login_as(&mut leaver, 0x32, "Leaver");

    let mut buffer = Vec::new();
    let mut saw_neighbor = false;
    let mut saw_spawn = false;
    let mut saw_passive = false;
    let spawn_until = Instant::now() + Duration::from_secs(15);
    while Instant::now() < spawn_until && !(saw_spawn && saw_neighbor && saw_passive) {
        let mut chunk = [0u8; 4096];
        match keeper.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("keeper read: {error}"),
        }
        while let Ok(frame) = read_frame_ref(&buffer) {
            let consumed = frame.consumed;
            let packet = ProtocolCodec::new().unwrap().decode_server(
                State::Play,
                frame.packet_id,
                frame.payload,
            );
            buffer.drain(..consumed);
            if let Ok(ServerPacket::ChunkSnapshot(snapshot)) = &packet
                && (snapshot.chunk_x, snapshot.chunk_z) != (0, 0)
                && snapshot.revision > 0
                && !snapshot.sections.is_empty()
            {
                saw_neighbor = true;
            }
            if let Ok(ServerPacket::PassiveSpawn(batch)) = &packet {
                saw_passive |= batch.spawns.iter().any(|mob| mob.id.get() == 701);
            }
            if let Ok(ServerPacket::RemotePlayerSpawn(spawn)) = packet
                && spawn.player_id.bytes() == leaving_id.bytes()
            {
                saw_spawn = true;
            }
        }
    }
    assert!(
        saw_spawn,
        "keeper never saw RemotePlayerSpawn for leaver; stdout={}",
        server.output()
    );

    assert!(saw_neighbor, "no generated neighbor reached the TCP player");
    assert!(
        saw_passive,
        "the saved passive never reached the TCP player"
    );

    // Drop the leaver socket: serve pump_in EOF retires the session.
    drop(leaver);

    let mut saw_despawn = false;
    let despawn_until = Instant::now() + Duration::from_secs(15);
    while Instant::now() < despawn_until && !saw_despawn {
        let mut chunk = [0u8; 4096];
        match keeper.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("keeper read after leave: {error}"),
        }
        while let Ok(frame) = read_frame_ref(&buffer) {
            let consumed = frame.consumed;
            let packet = ProtocolCodec::new().unwrap().decode_server(
                State::Play,
                frame.packet_id,
                frame.payload,
            );
            buffer.drain(..consumed);
            if let Ok(ServerPacket::RemotePlayerDespawn(despawn)) = packet
                && despawn.player.bytes() == leaving_id.bytes()
            {
                saw_despawn = true;
            }
        }
    }

    let stdout = server.stop();
    let mut disk = open_world(&root);
    let Ok(server::contracts::LoadedValue::Passives(saved)) = disk.load(SaveKey::Passives) else {
        panic!("could not reopen passive roster");
    };
    assert!(saved.revision > passives.revision);
    assert!(saved.records.iter().any(|mob| mob.id == 701));
    for tag in [0x31, 0x32] {
        let player = domain::PlayerId::try_from_bytes(raw_id(tag)).unwrap();
        assert!(matches!(
            disk.load(SaveKey::Player(player)),
            Ok(server::contracts::LoadedValue::Player(_))
        ));
    }
    disk.close().unwrap();
    let restart = serve_once(&root);
    assert!(restart.status.success(), "{restart:?}");
    assert!(
        saw_despawn,
        "keeper never saw RemotePlayerDespawn for leaver; stdout={}",
        stdout
    );
}

#[test]
fn serve_companion_moves_and_state_reaches_client() {
    let root = tempfile_world("companion-client");
    let config_path = root.join("server.json");
    let endpoint = dead_endpoint();
    let mira = uuid_text(1);
    fs::write(
        &config_path,
        format!(
            r#"{{"ai":{{"agentService":{{"endpoint":"{endpoint}","apiKeyEnv":"MORNLEA_TEST_AGENT_KEY"}},"companions":[{{"id":"{mira}","name":"Mira"}}],"taskTimeoutMinutes":10}}}}"#
        ),
    )
    .unwrap();
    seed_companion_running_goto(&root);

    let server = Server::start(&root, &["--config", config_path.to_str().unwrap()]);
    let mut stream = server.connect();
    handshake_login(&mut stream);

    let mira_id = CompanionId::try_from_bytes(raw_id(1)).unwrap();
    let mut buffer = Vec::new();
    let mut saw_spawn = false;
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let observe_until = Instant::now() + Duration::from_secs(12);
    while Instant::now() < observe_until {
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {}
            Err(error) => panic!("client read: {error}"),
        }
        while let Ok(frame) = read_frame_ref(&buffer) {
            let consumed = frame.consumed;
            let packet = ProtocolCodec::new().unwrap().decode_server(
                State::Play,
                frame.packet_id,
                frame.payload,
            );
            buffer.drain(..consumed);
            let Ok(packet) = packet else {
                continue;
            };
            match packet {
                ServerPacket::CompanionSpawn(spawn) if spawn.companion_id == mira_id => {
                    saw_spawn = true;
                    positions.push(spawn.position);
                }
                ServerPacket::CompanionStates(batch) => {
                    for record in batch.states {
                        if record.companion_id == mira_id {
                            positions.push(record.position);
                        }
                    }
                }
                _ => {}
            }
        }
        if saw_spawn && positions_moved(&positions) {
            break;
        }
    }
    let stdout = server.stop();
    let mut disk = open_world(&root);
    let server::contracts::LoadedValue::Companions(saved) = disk.load(SaveKey::Companions).unwrap()
    else {
        panic!("missing companion save");
    };
    assert!(positions_moved(&[
        [8.5, 72.0, 8.5],
        saved.records[0].position
    ]));
    disk.close().unwrap();

    assert!(
        saw_spawn,
        "client never saw CompanionSpawn for Mira; positions={positions:?} stdout={stdout}"
    );
    assert!(
        positions_moved(&positions),
        "companion position never changed on the wire; positions={positions:?} stdout={stdout}"
    );
}

fn positions_moved(positions: &[[f32; 3]]) -> bool {
    let Some(first) = positions.first() else {
        return false;
    };
    positions.iter().any(|p| {
        (p[0] - first[0]).abs() > 0.05
            || (p[1] - first[1]).abs() > 0.05
            || (p[2] - first[2]).abs() > 0.05
    })
}

fn handshake_login(stream: &mut TcpStream) {
    handshake_login_as(stream, 0x21, "Ada");
}

fn handshake_login_as(stream: &mut TcpStream, tag: u8, name: &str) {
    let version = Identities::current().protocol;
    let hello =
        ClientPacket::ClientHello(ClientHello::decode_inbound(&encode_uvarint(version)).unwrap());
    stream
        .write_all(&MemoryTransport::encode_frame(&hello).unwrap())
        .unwrap();
    let frame = read_one_frame(stream, Duration::from_secs(5));
    let packet = decode_server(State::Handshake, &frame);
    assert!(
        matches!(packet, ServerPacket::ServerHello(_)),
        "expected ServerHello, got {packet:?}"
    );

    let player = domain::PlayerId::try_from_bytes(raw_id(tag)).unwrap();
    let start = ClientPacket::LoginStart(
        LoginStart::decode_inbound(&LoginStart::new(player, name, 8).unwrap().encode().unwrap())
            .unwrap(),
    );
    stream
        .write_all(&MemoryTransport::encode_frame(&start).unwrap())
        .unwrap();
    let frame = read_one_frame(stream, Duration::from_secs(10));
    let packet = decode_server(State::Login, &frame);
    assert!(
        matches!(packet, ServerPacket::LoginSuccess(LoginSuccess { .. })),
        "expected LoginSuccess, got {packet:?}"
    );
}

fn decode_server(state: State, frame: &[u8]) -> ServerPacket {
    let wire = read_frame_ref(frame).unwrap();
    ProtocolCodec::new()
        .unwrap()
        .decode_server(state, wire.packet_id, wire.payload)
        .unwrap()
}

fn read_one_frame(stream: &mut TcpStream, bound: Duration) -> Vec<u8> {
    let until = Instant::now() + bound;
    let mut buffer = Vec::new();
    loop {
        assert!(Instant::now() < until, "frame deadline");
        let mut chunk = [0u8; 4096];
        // A login reply and the first Play packet can share a TCP read.
        let remaining = match protocol::decode_uvarint(&buffer) {
            Ok((len, prefix)) => {
                assert!((1..=protocol::MAX_FRAME_BYTES).contains(&len));
                prefix + len as usize - buffer.len()
            }
            Err(protocol::ProtocolError::Truncated) => 1,
            Err(error) => panic!("invalid frame length: {error:?}"),
        };
        if remaining == 0 {
            return buffer;
        }
        let count = remaining.min(chunk.len());
        match stream.read(&mut chunk[..count]) {
            Ok(0) => panic!("eof before frame"),
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            Err(error) => panic!("read: {error}"),
        }
    }
}

fn open_world(world: &Path) -> DiskStore {
    DiskStore::open(
        world,
        DiskOptions {
            region_handle_cap: 1,
            create: Metadata {
                seed: 42,
                spawn_dimension: 0,
                spawn_anchor: MetadataChunkPos { x: 0, z: 0 },
                world_time_ticks: 1000,
                day_phase_offset: 0,
                weather_kind: 0,
                weather_ticks_remaining: 0,
                depths_spawn_anchor: MetadataChunkPos { x: 0, z: 0 },
                depths_seed_salt: 0,
                difficulty: 0,
            },
        },
    )
    .unwrap()
}

fn seed_companion_running_goto(world: &Path) {
    let mut disk = open_world(world);
    let body = CompanionBody {
        id: PlayerId::from_bytes(raw_id(1)),
        dimension: 0,
        position: [8.5, 72.0, 8.5],
        yaw: 0.0,
        pitch: 0.0,
        inventory: Inventory::default(),
    };
    let mut generate = || Ok::<_, ServerError>(PlayerId::from_bytes(raw_id(0xa0)));
    let (mut save, _) =
        storage::merge_companions(&CompanionSave::default(), &[body], Some(&mut generate)).unwrap();
    save.queues = vec![StoredCompanionQueue {
        id: PlayerId::from_bytes(raw_id(1)),
        has_current: true,
        current: StoredCompanionTask {
            command: "walk".into(),
            state: COMPANION_TASK_RUNNING,
            plan_steps: vec![PlanStep::GoTo(domain::BlockPos::new(14, 72, 8))],
            start_tick: 1,
            deadline_ticks: 50_000,
            ..Default::default()
        },
        pending: Vec::new(),
    }];
    let bytes = storage::companions_encoded_len(&save).unwrap();
    let snapshot = OwnedSnapshot::try_new(
        SaveKey::Companions,
        save.revision,
        bytes,
        SaveUrgency::Autosave,
        SaveValue::Companions(save),
    )
    .unwrap();
    let completion = disk.write(
        SaveTicket::try_from_raw(1).unwrap(),
        SaveRequest {
            snapshots: vec![snapshot],
        },
    );
    assert_eq!(completion.error, None);
    disk.close().unwrap();
}

#[test]
fn serve_trusted_observer_attach_center_close_on_tcp_accept() {
    let root = tempfile_world("trusted-observer");
    let mut disk = open_world(&root);
    let key = server::contracts::ChunkKey {
        dimension: domain::Dimension::OVERWORLD,
        pos: domain::ChunkPos::new(0, 0),
    };
    let chunk = server::core::generation::ChunkGenerator::try_new(42, false)
        .unwrap()
        .generate(key)
        .unwrap();
    let snapshot = OwnedSnapshot::try_new(
        SaveKey::Chunk(key),
        9,
        1,
        SaveUrgency::Autosave,
        SaveValue::Chunk(storage::ChunkSave {
            key: storage::ChunkKey {
                dimension: 0,
                x: 0,
                z: 0,
            },
            revision: 9,
            chunk,
        }),
    )
    .unwrap();
    let completion = disk.write(
        SaveTicket::try_from_raw(1).unwrap(),
        SaveRequest {
            snapshots: vec![snapshot],
        },
    );
    assert_eq!(completion.error, None);
    disk.close().unwrap();

    let server = Server::start(&root, &["--trusted-observer"]);
    let mut peer = server.connect();
    let frame = read_one_frame(&mut peer, Duration::from_secs(8));
    let ServerPacket::ChunkSnapshot(chunk) = decode_server(State::Play, &frame) else {
        panic!("expected a read-only observer snapshot");
    };
    assert_eq!((chunk.chunk_x, chunk.chunk_z, chunk.revision), (0, 0, 9));

    let captured = server.stop();
    assert!(captured.contains("trusted-observer attached"), "{captured}");
    assert!(
        captured.contains("trusted-observer center applied"),
        "{captured}"
    );
    assert!(captured.contains("trusted-observer closed"), "{captured}");
}

fn dead_endpoint() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    format!("http://127.0.0.1:{port}")
}

fn raw_id(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn uuid_text(tag: u8) -> String {
    let hex: String = raw_id(tag).iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn tempfile_world(tag: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!(
        "mornlea-serve-smoke-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&path).unwrap();
    path
}
