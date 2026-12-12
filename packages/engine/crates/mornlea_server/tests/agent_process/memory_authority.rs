//! Python HTTP settlement, shutdown, and recovery through the Rust executable.
use super::*;
use mornlea_domain::CompanionName;
use mornlea_server::{
    contracts::{MemoryFinalizer, SaveBudget, SaveKey, SaveMode, SaveValue, ServerLimits},
    state::AuthorityState,
};
use mornlea_storage::{
    CompanionBody, Inventory, PlayerId, StoredCompanionLifecycle, StoredCompanions,
};

#[test]
fn real_python_commit_and_fresh_final_drain_accept_complete_authority_before_confirmation() {
    let _serial = HELPER_SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let token = "authoritative-memory-token";
    let mut child = spawn_helper("memory", token);
    let (_, clock) = StepClock::start();
    let mut agent = acquire_lease(&clock, &child.endpoint(), token);
    let (lease, _) = agent.current_lease().unwrap();
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    state.enable_source_player_restoration(1).unwrap();
    state.enable_live_chunks().unwrap();
    state.enable_actor_saves().unwrap();
    state.enable_player_persistence().unwrap();
    let saved = PlayerId::from_bytes(companion_id().bytes());
    state
        .enable_companion_persistence(
            &[(
                companion_id(),
                CompanionName::try_from_canonical("Nova".into()).unwrap(),
            )],
            StoredCompanions {
                source_schema: 5,
                revision: 9,
                agent_namespace_id: PlayerId::from_bytes(namespace_id().bytes()),
                records: vec![CompanionBody {
                    id: saved,
                    dimension: 0,
                    position: [8.5, 65.0, 8.5],
                    yaw: 0.0,
                    pitch: 0.0,
                    inventory: Inventory::default(),
                }],
                lifecycles: vec![StoredCompanionLifecycle {
                    id: saved,
                    active: true,
                    memory_epoch: 1,
                    memory_revision: 0,
                    memory_operation_id: PlayerId::default(),
                    summary: String::new(),
                    tombstone_operation_id: PlayerId::default(),
                }],
                queues: Vec::new(),
            },
        )
        .unwrap();
    let mut owner = MemoryOwner::new(
        Box::new(agent.clone()),
        clock.clone(),
        client_id(),
        namespace_id(),
        lease,
    );
    owner.set_mirror(
        companion_id(),
        MemoryMirror {
            active: true,
            epoch: 1,
            revision: 0,
            operation: None,
            summary: String::new(),
            tombstone: None,
        },
    );
    owner.reconcile(companion_id(), request_id(50)).unwrap();
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        let settled = owner.poll_reconciles_authoritative(&mut state);
        if !settled.is_empty() {
            assert!(matches!(
                settled.as_slice(),
                [ReconcileSettled::Ready { .. }]
            ));
            break;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(1))
    }
    let proposal = CommitReservation::try_new(
        companion_id(),
        1,
        operation(60),
        0,
        "actual committed memory".into(),
        "Finished.".into(),
    )
    .unwrap();
    owner.reserve(proposal.clone()).unwrap();
    owner.commit(companion_id(), request_id(51)).unwrap();
    loop {
        let settled = owner.poll_commits_authoritative(&mut state);
        if !settled.is_empty() {
            assert_eq!(settled.len(), 1);
            assert!(matches!(
                settled[0].outcome,
                CommitSettled::Applied { revision: 1, .. }
            ));
            assert_eq!(settled[0].fulfilled, Some(proposal));
            break;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(1))
    }
    assert_eq!(
        state
            .companion_memory_lifecycle(companion_id())
            .unwrap()
            .memory_revision,
        1
    );
    assert!(owner.reservation(companion_id()).is_none());
    let frozen = agent.freeze(&*clock).unwrap();
    owner
        .reserve(
            CommitReservation::try_new(
                companion_id(),
                1,
                operation(61),
                1,
                "actual final memory".into(),
                "Saved.".into(),
            )
            .unwrap(),
        )
        .unwrap();
    state.begin_close();
    state
        .run_final(&mut mornlea_server::core::step::AuthoritativeFinalReducer)
        .unwrap();
    let deadline = Deadline::after(clock.monotonic(), Duration::from_secs(15)).unwrap();
    let until = Instant::now() + Duration::from_secs(15);
    {
        let mut finalizer = owner.authoritative_finalizer();
        finalizer.begin_attempt(deadline).unwrap();
        let mut completed = 0;
        loop {
            let report = finalizer.drain_authority(&mut state, deadline).unwrap();
            completed += report.completed;
            if report.outstanding == 0 {
                break;
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(1))
        }
        assert_eq!(completed, 1);
    }
    let lifecycle = state.companion_memory_lifecycle(companion_id()).unwrap();
    assert_eq!(lifecycle.memory_revision, 2);
    assert_eq!(lifecycle.summary, "actual final memory");
    assert_eq!(
        lifecycle.memory_operation_id.to_bytes(),
        operation(61).bytes()
    );
    let target = state.select(SaveMode::All, SaveBudget::default());
    assert_eq!(target.len(), 1);
    assert_eq!(target[0].revision, 10);
    let SaveValue::Companions(latest) = &target[0].value else {
        panic!("companions")
    };
    assert_eq!(latest.lifecycles[0].summary, "actual final memory");
    assert!(owner.reservation(companion_id()).is_none());
    assert_eq!(owner.mirror(companion_id()).unwrap().revision, 2);
    assert!(matches!(
        state.actor_save_current(&SaveKey::Companions).unwrap().1,
        SaveValue::Companions(_)
    ));
    agent.release(&frozen, deadline).unwrap();
    agent.close(deadline).unwrap();
    serve_recovers_newer_agent_memory(&child.endpoint(), token, latest);
    child.shutdown("memory");
}

fn serve_recovers_newer_agent_memory(
    endpoint: &str,
    token: &str,
    latest: &mornlea_storage::CompanionSave,
) {
    use crate::process::{COMPANION_ID, TempDir};
    use std::{fs, process::Command};

    let home = TempDir::new("serve-memory");
    let world = home.join("world");
    fs::create_dir(&world).unwrap();
    let path = world.join("companions.ai");
    let mut older = latest.clone();
    older.lifecycles[0].memory_revision = 0;
    older.lifecycles[0].memory_operation_id = PlayerId::default();
    older.lifecycles[0].summary.clear();
    fs::write(&path, mornlea_storage::encode_companions(&older).unwrap()).unwrap();
    let config = home.join("server.json");
    fs::write(&config, format!(
        r#"{{"ai":{{"agentService":{{"endpoint":"{endpoint}","apiKeyEnv":"MORNLEA_TEST_AGENT_KEY"}},"companions":[{{"id":"{COMPANION_ID}","name":"Nova"}}]}}}}"#
    )).unwrap();
    let server = |ticks: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mornlea-server"));
        command
            .env("MORNLEA_TEST_AGENT_KEY", token)
            .args(["--serve", "--world"])
            .arg(&world)
            .arg("--config")
            .arg(&config)
            .args(["--listen", "127.0.0.1:0", "--max-ticks", ticks]);
        command
    };
    let output = server("20").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let saved = mornlea_storage::decode_companions(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved.agent_namespace_id, latest.agent_namespace_id);
    assert_eq!(saved.lifecycles, latest.lifecycles, "{output:?}");

    let speech = command_over_tcp(&mut server("70"));
    let saved = mornlea_storage::decode_companions(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved.agent_namespace_id, latest.agent_namespace_id);
    assert_eq!(saved.lifecycles[0].memory_revision, 3, "{speech:?}");
    assert_eq!(saved.lifecycles[0].summary, "为玩家采集并交付了石料。");
    assert_eq!(speech, ["石料已经送到。"]);
}

fn command_over_tcp(command: &mut std::process::Command) -> Vec<String> {
    use crate::serve_tcp::{decode_server, handshake_login_with_view, read_one_frame};
    use mornlea_protocol::{ChatCommand, ClientPacket, ServerPacket, State, read_frame_ref};
    use mornlea_server::transport::memory::MemoryTransport;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::Stdio;

    let mut child = command.stdout(Stdio::piped()).spawn().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut ready = String::new();
    output.read_line(&mut ready).unwrap();
    let addr = ready.trim().split_once(" listen=").expect("server ready").1;
    let mut stream = TcpStream::connect(addr).unwrap();
    handshake_login_with_view(&mut stream, 0x21, "Ada", 2);
    loop {
        let wire = read_one_frame(&mut stream, Duration::from_secs(10));
        if matches!(decode_server(State::Play, &wire), ServerPacket::PlayerState(player) if player.ready)
        {
            break;
        }
    }
    let chat = ClientPacket::ChatCommand(ChatCommand::new("@Nova mine stone".to_owned()).unwrap());
    stream
        .write_all(&MemoryTransport::encode_frame(&chat).unwrap())
        .unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let mut wire = Vec::new();
    stream.read_to_end(&mut wire).unwrap();
    assert!(child.wait().unwrap().success());
    let mut frames = wire.as_slice();
    let mut speech = Vec::new();
    let mut events = Vec::new();
    while !frames.is_empty() {
        let frame = read_frame_ref(frames).unwrap();
        if let ServerPacket::ChatEvent(event) = decode_server(State::Play, frames) {
            events.push(event.kind);
            if event.kind == mornlea_protocol::CHAT_EVENT_COMPANION_SPEECH {
                speech.push(event.speech);
            }
        }
        frames = &frames[frame.consumed..];
    }
    assert!(
        events.contains(&mornlea_protocol::CHAT_EVENT_ACCEPTED),
        "{events:?}"
    );
    assert!(!speech.is_empty(), "chat kinds: {events:?}");
    speech
}
