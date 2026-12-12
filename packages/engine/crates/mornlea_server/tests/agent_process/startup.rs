//! Configured companion startup against the actual Python Agent gateway: the
//! runtime's own lease controller acquires the namespace lease on its control
//! worker while the authority already holds both configured companions.
//! Spellings follow Go's real request: an uppercase scheme with trailing
//! slashes sends the canonical request and acquires; a leading-zero port is
//! sent verbatim in `Host`, as Go does, so the gateway refuses it and startup
//! stays on the lease-failure path.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mornlea_server::agent::lease::ControlPhase;
use mornlea_server::contracts::{Deadline, DiskBackend, ServerError, ServerLimits};
use mornlea_server::runtime::RuntimeConfig;
use mornlea_server::runtime::companion::{
    CompanionRuntime, CompanionStartupPorts, SystemClock, start_companions, system_identity,
};
use mornlea_server::state::AuthorityState;
use mornlea_server::store::disk::{DiskOptions, DiskStore};

use super::integration::HELPER_SERIAL;
use super::process::{TempDir, spawn_helper};

fn options() -> DiskOptions {
    DiskOptions {
        region_handle_cap: 1,
        create: mornlea_storage::Metadata {
            format_version: mornlea_storage::METADATA_CURRENT_VERSION,
            seed: 42,
            spawn_dimension: 0,
            spawn_anchor: mornlea_storage::MetadataChunkPos { x: 0, z: 0 },
            world_time_ticks: 1000,
            day_phase_offset: 0,
            weather_kind: 0,
            weather_ticks_remaining: 0,
            depths_spawn_anchor: mornlea_storage::MetadataChunkPos { x: 0, z: 0 },
            depths_seed_salt: 0,
            difficulty: 0,
        },
    }
}

/// Rewrites the helper endpoint `http://127.0.0.1:<port>` into another
/// Go-accepted spelling.
fn respelled(endpoint: &str, scheme: &str, port_prefix: &str, suffix: &str) -> String {
    let rest = endpoint.strip_prefix("http://").expect("helper endpoint");
    let (host, port) = rest.rsplit_once(':').expect("helper port");
    format!("{scheme}://{host}:{port_prefix}{port}{suffix}")
}

#[test]
fn configured_startup_acquires_real_namespace_lease() {
    let _serial = HELPER_SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let token = "startup-child-token";
    let mut child = spawn_helper("startup", token);
    let canonical = child.endpoint();
    let cases = [
        (canonical.clone(), true),
        (respelled(&canonical, "HTTP", "", "//"), true),
        (respelled(&canonical, "http", "0", ""), false),
    ];
    for (index, (endpoint, acquires)) in cases.iter().enumerate() {
        let (_world, mut disk, _state, mut runtime) = start_and_acquire(
            &format!("startup-world-{index}"),
            endpoint,
            token,
            *acquires,
        );
        {
            use mornlea_server::contracts::{AgentHandle, McpLifecycle};
            let deadline = Deadline::after(Instant::now(), Duration::from_secs(5)).unwrap();
            let clock = SystemClock;
            let agent = runtime.agent_mut();
            if let Some(lease) = agent.freeze(&clock) {
                agent
                    .release(&lease, deadline)
                    .expect("agent lease release");
            }
            AgentHandle::close(agent, deadline).expect("agent lease close");
            McpLifecycle::close(agent, deadline).expect("mcp close");
        }
        assert_eq!(runtime.agent().lease_phase(), ControlPhase::Closed);
        disk.close().expect("disk closes");
    }
    child.shutdown("startup");
}

fn start_and_acquire(
    name: &str,
    endpoint: &str,
    token: &str,
    acquires: bool,
) -> (TempDir, DiskStore, AuthorityState, CompanionRuntime) {
    let world = TempDir::new(name);
    let root = world.join("world");
    std::fs::create_dir(&root).expect("world dir");
    let mut disk = DiskStore::open(&root, options()).expect("disk store");
    let mut state = AuthorityState::try_new_with_metadata(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        disk.metadata().clone(),
    )
    .unwrap();
    state.enable_source_player_restoration(1).unwrap();
    state.enable_live_chunks().unwrap();
    state.enable_actor_saves().unwrap();
    state.enable_player_persistence().unwrap();
    // `apiKeyEnv` names `PATH` so Go's non-empty check passes; the injected
    // lookup supplies the helper token instead of the variable's value.
    let config = RuntimeConfig::decode(
        format!(
            r#"{{"ai":{{"agentService":{{"endpoint":"{endpoint}","apiKeyEnv":"PATH"}},"companions":[{{"id":"3f2b8c1e-4a5d-4e6f-8a7b-9c0d1e2f3a4b","name":"Mira"}},{{"id":"7d9e1f20-3b4c-4d5e-9f60-718293a4b5c6","name":"Tove"}}]}}}}"#
        )
        .as_bytes(),
    )
    .expect("config decodes");
    let credential = |_: &str| Some(token.to_owned());
    let mut identity = || -> Result<[u8; 16], ServerError> { system_identity() };
    let runtime = start_companions(
        config.ai(),
        &mut disk,
        &mut state,
        CompanionStartupPorts {
            clock: Arc::new(SystemClock),
            credential: &credential,
            identity: &mut identity,
        },
    )
    .expect("startup succeeds")
    .expect("configured runtime");
    assert!(state.companion_persistence_enabled());
    assert_eq!(state.residents().actors.len(), 2);
    assert_eq!(runtime.task_timeout_minutes().get(), 10);

    if acquires {
        let until = Instant::now() + Duration::from_secs(15);
        while runtime.agent().current_lease().is_none() {
            assert!(
                Instant::now() < until,
                "{endpoint}: control worker never acquired the namespace lease: phase={:?}",
                runtime.agent().lease_phase()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(runtime.agent().lease_phase(), ControlPhase::Active);
    } else {
        // The canonical spelling acquires within milliseconds; this one
        // keeps retrying without a lease while startup stays complete.
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(runtime.agent().current_lease(), None, "{endpoint}");
        assert_eq!(runtime.agent().lease_phase(), ControlPhase::Absent);
        assert!(state.companion_persistence_enabled());
    }
    assert!(runtime.agent().lease_worker_running());

    (world, disk, state, runtime)
}

#[test]
fn configured_shutdown_commits_pending_memory_to_python_and_disk() {
    use super::process::operation;
    use mornlea_server::agent::memory::CommitReservation;
    use mornlea_server::contracts::{LoadedValue, SaveKey, StoreLimits};
    use mornlea_server::core::{
        generation_worker::GenerationPool, step::AuthoritativeFinalReducer,
    };
    use mornlea_server::runtime::shutdown::{RuntimeShutdownPorts, run_shutdown};
    use mornlea_server::store::mailbox::StoreMailbox;
    use mornlea_server::store::scheduler::{AutosaveScheduler, SchedulerConfig};
    use mornlea_server::store::shutdown::SharedScheduler;

    let _serial = HELPER_SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let token = "shutdown-child-token";
    let mut child = spawn_helper("startup-commit", token);
    let (world, disk, mut state, mut runtime) =
        start_and_acquire("shutdown-world", &child.endpoint(), token, true);
    let id = runtime.definitions()[0].0;
    let lifecycle = state.companion_memory_lifecycle(id).unwrap();
    let commit = CommitReservation::try_new(
        id,
        lifecycle.memory_epoch,
        operation(63),
        lifecycle.memory_revision,
        "Mira reached the orchard.".into(),
        "Done.".into(),
    )
    .unwrap();
    runtime
        .prepare_shutdown_memory(vec![(commit, None)])
        .unwrap();
    let limits = StoreLimits::try_new(2, 16, 3, 3, 3, 1, 8, 4_194_304).unwrap();
    let mailbox = StoreMailbox::try_new_background(limits, disk).unwrap();
    let shared = SharedScheduler::new(
        AutosaveScheduler::try_new(SchedulerConfig::default(), mailbox).unwrap(),
    );
    let (owner, agent, mcp) = runtime.shutdown_handles_with_memory();
    let mut ports = RuntimeShutdownPorts {
        reducer: &mut AuthoritativeFinalReducer,
        workers: &mut GenerationPool::try_new(42, false, 1).unwrap(),
        actors: &mut shared.actors(&SystemClock),
        memory: &mut owner.authoritative_finalizer(),
        store: &mut shared.store(),
        agent,
        mcp,
        clock: &SystemClock,
    };
    let deadline = Deadline::after(Instant::now(), Duration::from_secs(10)).unwrap();
    run_shutdown(&mut state, &mut ports, deadline, None).unwrap();
    assert_eq!(runtime.agent().lease_phase(), ControlPhase::Closed);
    let mut disk = DiskStore::open(&world.join("world"), options()).unwrap();
    let LoadedValue::Companions(saved) = disk.load(SaveKey::Companions).unwrap() else {
        panic!("missing companion save");
    };
    let life = saved
        .lifecycles
        .iter()
        .find(|entry| entry.id.to_bytes() == id.bytes())
        .unwrap();
    assert_eq!(life.memory_revision, 1);
    assert_eq!(life.memory_operation_id.to_bytes(), operation(63).bytes());
    assert_eq!(life.summary, "Mira reached the orchard.");
    disk.close().unwrap();
    child.shutdown("startup-commit");
}
