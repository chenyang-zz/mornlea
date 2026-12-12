//! Gameplay host assembly: DiskStore, companions, ServerTick, TCP, and pacing.

use std::fmt;
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use mornlea_domain::{ChunkPos, CompanionId, Dimension};
use mornlea_storage::{HostileMobs, METADATA_CURRENT_VERSION, Metadata, PassiveMobs};

use crate::contracts::{
    AgentHandle, AgentPoll, AgentRequest, AgentRequestId, ClientInstanceId, Clock, ConnectionId,
    ConnectionProgress, Deadline, DiskBackend, LoadedValue, NamespaceId, Operation, SaveBudget,
    SaveKey, ServerError, ServerLimits, SnapshotPort, StoreHandle, StoreLimits, TickBudget,
    TickPublication, WorkerLifecycle,
};
use crate::core::chunk_retirement::{ChunkRetirementPort, MAX_CHUNK_RETIREMENTS};
use crate::core::generation_worker::GenerationPool;
use crate::core::retirement_worker::BackgroundChunkRetirement;
use crate::core::source_acquisition::{SourceAcquisition, SourceAcquisitionPoll};
use crate::core::source_encoding::SourceSnapshotEncoding;
use crate::core::step::ConfiguredFinalReducer;
use crate::runtime::companion::{
    CompanionRuntime, CompanionStartupPorts, SystemClock, env_credential, start_companions,
    system_identity,
};
use crate::runtime::companion_planning::CompanionPlanningPorts;
use crate::runtime::host_tick::{HostClock, HostTickScheduler, WallClock};
use crate::runtime::shutdown::{
    RuntimeShutdownPorts, TickOutcome, TickShutdownTrigger, outcome_from_step, run_shutdown,
};
use crate::runtime::tick_loop::{ServerTick, TickStartup};
use crate::runtime::trusted_observer::TrustedObserverHost;
use crate::runtime::{LogLevel, RuntimeConfig};
use crate::state::AuthorityState;
use crate::store::disk::{DiskOptions, DiskStore};
use crate::store::mailbox::StoreMailbox;
use crate::store::scheduler::{AutosaveScheduler, SchedulerConfig};
use crate::store::shutdown::SharedScheduler;
use crate::transport::live::LoginDriver;
use crate::transport::tcp::TcpTransport;

/// Install SIGINT/SIGTERM handlers that set `stop`, so production `--serve`
/// without `--max-ticks` exits on operator / control-plane shutdown (Go parity).
/// Call once from the binary before [`run`].
#[cfg(unix)]
#[allow(unsafe_code)]
pub fn arm_stop_on_unix_signal(stop: Arc<AtomicBool>) {
    use std::sync::OnceLock;
    static SLOT: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    let _ = SLOT.set(stop);

    extern "C" fn on_signal(_: libc::c_int) {
        if let Some(flag) = SLOT.get() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    // SAFETY: signal(2) installs a process-wide handler; the handler only
    // SeqCst-stores an AtomicBool (async-signal-safe) and touches no locks.
    unsafe {
        let handler = on_signal as *const () as usize;
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
    }
}

#[cfg(not(unix))]
pub fn arm_stop_on_unix_signal(_stop: Arc<AtomicBool>) {}

/// Flags the binary parsed for gameplay serve.
pub struct ServeOptions {
    pub world: PathBuf,
    pub listen: SocketAddr,
    /// When `Some(n)`, stop after `n` ticks (smoke/tests). `None` runs until
    /// [`arm_stop_on_unix_signal`] / the `stop` flag (production control-plane).
    pub max_ticks: Option<u64>,
    pub config: Option<PathBuf>,
    /// When true, the first TCP accept attaches as the trusted observer via
    /// [`TrustedObserverHost`] (Go `AttachTrustedObserver` after accept) instead
    /// of entering the player login path. Process smoke and operator opt-in.
    pub attach_trusted_observer_on_accept: bool,
}

/// Typed failure from gameplay host assembly or the paced loop.
#[derive(Debug)]
pub enum ServeError {
    Config(crate::runtime::ConfigError),
    Disk(ServerError),
    Authority(ServerError),
    Companions(crate::runtime::companion::CompanionStartError),
    Bind(io::Error),
    Store(ServerError),
    Shutdown(crate::contracts::ShutdownFailure),
}

impl fmt::Display for ServeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(error) => write!(f, "config: {error}"),
            Self::Disk(error) => write!(f, "disk: {error:?}"),
            Self::Authority(error) => write!(f, "authority: {error:?}"),
            Self::Companions(error) => write!(f, "companions: {error}"),
            Self::Bind(error) => write!(f, "bind: {error}"),
            Self::Store(error) => write!(f, "store: {error:?}"),
            Self::Shutdown(error) => write!(f, "shutdown: {error:?}"),
        }
    }
}

/// Runs `on_tick` once per scheduled host tick until `stop` returns true.
///
/// Sleeps a short slice when idle so a wall-clock host does not busy-spin.
/// Tests inject [`super::host_tick::ManualClock`] and pass `idle_sleep: None`,
/// advancing the clock themselves between iterations via [`HostTickScheduler::clock_mut`].
pub fn run_paced_loop<C: HostClock>(
    mut scheduler: HostTickScheduler<C>,
    mut stop: impl FnMut(&mut HostTickScheduler<C>) -> bool,
    mut on_tick: impl FnMut(),
    idle_sleep: Option<Duration>,
) {
    while !stop(&mut scheduler) {
        let due = scheduler.poll();
        if due == 0 {
            if let Some(pause) = idle_sleep {
                std::thread::sleep(pause);
            }
            continue;
        }
        on_tick();
        if due == 2 && !stop(&mut scheduler) {
            on_tick();
        }
    }
}

/// Production wall-clock loop at 20 TPS with a 1 ms idle pause.
pub fn run_wall_clock_loop(mut stop: impl FnMut() -> bool, on_tick: impl FnMut()) {
    run_paced_loop(
        HostTickScheduler::new(WallClock),
        |_| stop(),
        on_tick,
        Some(Duration::from_millis(1)),
    );
}

fn uuid_v4(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn default_metadata() -> Metadata {
    Metadata {
        format_version: METADATA_CURRENT_VERSION,
        seed: 42,
        spawn_dimension: 0,
        spawn_anchor: mornlea_storage::MetadataChunkPos { x: 0, z: 0 },
        world_time_ticks: 0,
        day_phase_offset: 0,
        weather_kind: 0,
        weather_ticks_remaining: 0,
        depths_spawn_anchor: mornlea_storage::MetadataChunkPos { x: 0, z: 0 },
        depths_seed_salt: 0,
        difficulty: 0,
    }
}

fn disk_options() -> DiskOptions {
    DiskOptions {
        region_handle_cap: 8,
        create: default_metadata(),
    }
}

fn server_limits() -> Result<ServerLimits, ServeError> {
    ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).map_err(ServeError::Authority)
}

fn store_limits() -> Result<StoreLimits, ServeError> {
    StoreLimits::try_new(2, 16, 3, 3, 3, 1, 8, 4_194_304).map_err(ServeError::Store)
}

fn load_mobs(disk: &mut DiskStore) -> Result<(HostileMobs, PassiveMobs), ServerError> {
    let hostiles = match disk.load(SaveKey::Hostiles) {
        Ok(LoadedValue::Hostiles(roster)) => roster,
        Err(ServerError::Io {
            operation: Operation::Load,
            kind: io::ErrorKind::NotFound,
        }) => HostileMobs {
            revision: 0,
            records: Vec::new(),
        },
        Err(error) => return Err(error),
        Ok(_) => {
            return Err(ServerError::Internal {
                invariant: "hostile load family",
            });
        }
    };
    let passives = match disk.load(SaveKey::Passives) {
        Ok(LoadedValue::Passives(roster)) => roster,
        Err(ServerError::Io {
            operation: Operation::Load,
            kind: io::ErrorKind::NotFound,
        }) => PassiveMobs {
            revision: 0,
            records: Vec::new(),
        },
        Err(error) => return Err(error),
        Ok(_) => {
            return Err(ServerError::Internal {
                invariant: "passive load family",
            });
        }
    };
    Ok((hostiles, passives))
}

/// Opens DiskStore, enables persistence, optionally starts companions, binds
/// TCP, and runs [`ServerTick::step`] under the 20 TPS wall-clock host until
/// `stop` is set, or until optional `max_ticks` (smoke/tests only). Returns
/// the number of ticks executed.
pub fn run(options: ServeOptions, stop: Arc<AtomicBool>) -> Result<u64, ServeError> {
    let config = match &options.config {
        Some(path) => RuntimeConfig::load(path).map_err(ServeError::Config)?,
        None => RuntimeConfig::resolve().map_err(ServeError::Config)?,
    };

    let startup = TickStartup::from_config(&config).map_err(ServeError::Authority)?;
    let listener = TcpListener::bind(options.listen).map_err(ServeError::Bind)?;
    let mut transport = TcpTransport::from_listener(listener).map_err(ServeError::Bind)?;
    let listen = transport.local_addr().map_err(ServeError::Bind)?;
    let mut login = LoginDriver::new();

    let mut disk = DiskStore::open(&options.world, disk_options()).map_err(ServeError::Disk)?;
    let mut authority = AuthorityState::try_new_with_rules(
        server_limits()?,
        disk.metadata().clone(),
        config.rule_tunables(),
    )
    .map_err(ServeError::Authority)?;
    authority
        .enable_source_player_restoration(config.spawn_radius() as u8)
        .map_err(ServeError::Authority)?;
    authority
        .enable_live_chunks()
        .map_err(ServeError::Authority)?;
    authority
        .enable_actor_saves()
        .map_err(ServeError::Authority)?;
    authority
        .enable_player_persistence()
        .map_err(ServeError::Authority)?;
    let (hostiles, passives) = load_mobs(&mut disk).map_err(ServeError::Disk)?;
    authority
        .enable_mob_persistence(hostiles, passives)
        .map_err(ServeError::Authority)?;
    authority
        .set_trusted_observer_enabled(options.attach_trusted_observer_on_accept)
        .map_err(ServeError::Authority)?;
    let mut observer_host = TrustedObserverHost::new();
    let logging = config.logging();
    let server_level = logging
        .modules
        .get("server")
        .copied()
        .unwrap_or(logging.default);
    let log_observer = server_level.slog_value() <= LogLevel::Info.slog_value();
    let mut observer_center_logged = false;
    let mut observer_was_attached = false;

    let clock = SystemClock;
    let credential = |name: &str| env_credential(name);
    let mut identity = system_identity;
    let mut companions = start_companions(
        config.ai(),
        &mut disk,
        &mut authority,
        CompanionStartupPorts {
            clock: Arc::new(SystemClock),
            credential: &credential,
            identity: &mut identity,
        },
    )
    .map_err(ServeError::Companions)?;

    let companion_ids: Vec<CompanionId> = companions
        .as_ref()
        .map(|runtime| runtime.definitions().iter().map(|(id, _)| *id).collect())
        .unwrap_or_default();

    let mailbox =
        StoreMailbox::try_new_background(store_limits()?, disk).map_err(ServeError::Store)?;
    let mut scheduler = AutosaveScheduler::try_new(SchedulerConfig::default(), mailbox)
        .map_err(ServeError::Store)?;

    let mut chunks = LiveChunks::new(authority.world_seed(), config.fluid_enabled())
        .map_err(ServeError::Authority)?;
    let mut tick = ServerTick::new(startup, companion_ids);

    let ticks = std::cell::Cell::new(0u64);
    let tick_cap = options.max_ticks;
    let attach_trusted_observer_on_accept = options.attach_trusted_observer_on_accept;
    println!(
        "mornlea-server serve ready world={} listen={}",
        options.world.display(),
        listen
    );
    let _ = std::io::Write::flush(&mut std::io::stdout());

    let mut idle_agent = IdleAgent;
    let mut idle_snapshots = IdleSnapshots;
    let mut mint = system_identity;
    let mut tick_trigger = None;
    let mut connections: Vec<ConnectionId> = Vec::new();

    run_paced_loop(
        HostTickScheduler::new(WallClock),
        |_| {
            if stop.load(Ordering::SeqCst) {
                return true;
            }
            match tick_cap {
                Some(cap) => ticks.get() >= cap,
                None => false,
            }
        },
        || {
            let transport_error = |error: io::Error| ServerError::Io {
                operation: Operation::Transport,
                kind: error.kind(),
            };
            let accepted = (|| {
                if attach_trusted_observer_on_accept && !observer_was_attached {
                    if let Some(peer) = transport.accept_observer().map_err(transport_error)? {
                        observer_host.attach(&mut authority, Box::new(peer))?;
                        observer_host.set_center(
                            &mut authority,
                            Dimension::OVERWORLD,
                            ChunkPos::new(0, 0),
                        )?;
                        observer_was_attached = true;
                        if log_observer {
                            println!("mornlea-server trusted-observer attached center=0,0");
                        }
                    }
                } else {
                    let mut endpoint = login.bind(&mut authority, &mut scheduler);
                    connections.extend(
                        transport
                            .accept_one(&mut endpoint, &clock)
                            .map_err(transport_error)?,
                    );
                }
                Ok(())
            })();
            if let Err(error) = accepted {
                tick_trigger = Some(TickShutdownTrigger::from_tick_error(error));
                stop.store(true, Ordering::SeqCst);
                return;
            }

            let mut live = Vec::with_capacity(connections.len());
            for id in connections.drain(..) {
                let progress = {
                    let mut endpoint = login.bind(&mut authority, &mut scheduler);
                    let _ = transport.pump_in(id, &mut endpoint, &clock);
                    transport.poll(id, &mut endpoint, &clock)
                };
                if matches!(progress, ConnectionProgress::Closed { .. }) {
                    continue;
                }
                let _ = transport.flush_out(id, &mut login.bind(&mut authority, &mut scheduler));
                live.push(id);
            }
            connections = live;

            let advance =
                |state: &mut AuthorityState, budget| chunks.advance(state, &mut scheduler, budget);
            let step_result = match companions.as_mut() {
                Some(runtime) => {
                    let client = runtime.agent().client();
                    let namespace = runtime.agent().namespace();
                    let lease = runtime.agent().current_lease();
                    let (agent, snapshots) = runtime.agent_mut().planning_handles();
                    let ports = CompanionPlanningPorts {
                        agent,
                        snapshots,
                        clock: &clock,
                        client,
                        namespace,
                        lease,
                        mint_id: &mut mint,
                    };
                    tick.step_with(&mut authority, ports, advance)
                }
                None => {
                    let ports = CompanionPlanningPorts {
                        agent: &mut idle_agent,
                        snapshots: &mut idle_snapshots,
                        clock: &clock,
                        client: ClientInstanceId::try_from_bytes(uuid_v4(0x11)).unwrap(),
                        namespace: NamespaceId::try_from_bytes(uuid_v4(0x22)).unwrap(),
                        lease: None,
                        mint_id: &mut mint,
                    };
                    tick.step_with(&mut authority, ports, advance)
                }
            };

            let result = step_result.and_then(|report| {
                scheduler.poll_tick(
                    report.publication.tick,
                    SaveBudget::default(),
                    &mut authority,
                )?;
                scheduler.drive_workers();
                chunks.retirement.collect(MAX_CHUNK_RETIREMENTS)?;
                let retired = authority
                    .retire_unwanted_chunks(&mut chunks.retirement, MAX_CHUNK_RETIREMENTS)?;
                if let Some(error) = retired.first_error {
                    return Err(error);
                }
                Ok(())
            });
            match outcome_from_step(result) {
                TickOutcome::Continued => {
                    // Forward session outboxes onto committed TCP peers, then flush.
                    let mut live = Vec::with_capacity(connections.len());
                    for id in connections.drain(..) {
                        let session = transport.active_session(id);
                        let retired = session.is_some_and(|key| !authority.session_active(key));
                        let mut endpoint = login.bind(&mut authority, &mut scheduler);
                        if let Some(session) = session
                            && (transport
                                .forward_prepared_outbox(id, session, &mut endpoint, 64, 1 << 20)
                                .is_err()
                                || retired)
                        {
                            transport.close_slow_receiver(id, &mut endpoint);
                            continue;
                        }
                        let (_, progress) = transport.flush_out(id, &mut endpoint);
                        if !matches!(progress, ConnectionProgress::Closed { .. }) {
                            live.push(id);
                        }
                    }
                    connections = live;
                    if observer_host.forward(&mut authority).is_err() {
                        let _ = observer_host.close(&mut authority);
                    }
                    ticks.set(ticks.get() + 1);
                    if log_observer
                        && observer_host.is_attached()
                        && !observer_center_logged
                        && let Some((dim, pos, seq)) = observer_host.applied_center(&authority)
                    {
                        println!(
                            "mornlea-server trusted-observer center applied dim={} chunk={},{} seq={}",
                            dim.get(),
                            pos.x(),
                            pos.z(),
                            seq
                        );
                        observer_center_logged = true;
                    }
                }
                TickOutcome::BeginShutdown(trigger) => {
                    tick_trigger = Some(trigger);
                    stop.store(true, Ordering::SeqCst);
                }
            }
        },
        Some(Duration::from_millis(1)),
    );

    let executed = ticks.get();
    // Drop live peers before shutdown so sessions do not linger on the wire.
    for id in connections.drain(..) {
        transport.close(
            id,
            crate::contracts::CloseReason::Shutdown,
            &mut login.bind(&mut authority, &mut scheduler),
        );
    }
    let _ = observer_host.close(&mut authority);
    if log_observer && observer_was_attached {
        println!("mornlea-server trusted-observer closed");
    }
    login
        .cancel_pending(&mut authority, &mut scheduler)
        .map_err(ServeError::Authority)?;
    if let Some(runtime) = companions.as_mut() {
        tick.prepare_shutdown(runtime)
            .map_err(ServeError::Authority)?;
    }
    finish_shutdown(
        &mut authority,
        &mut companions,
        scheduler,
        &mut chunks,
        &clock,
        startup.budget(),
        tick_trigger.as_ref(),
    )?;
    if let Some(trigger) = tick_trigger {
        return Err(ServeError::Authority(trigger.error()));
    }
    Ok(executed)
}

struct LiveChunks {
    acquisition: SourceAcquisition,
    generations: GenerationPool,
    encoding: SourceSnapshotEncoding,
    retirement: BackgroundChunkRetirement,
}

impl LiveChunks {
    fn new(seed: i64, fluid_enabled: bool) -> Result<Self, ServerError> {
        Ok(Self {
            acquisition: SourceAcquisition::new(),
            generations: GenerationPool::try_new(seed, fluid_enabled, 2)?,
            encoding: SourceSnapshotEncoding::try_new(2)?,
            retirement: BackgroundChunkRetirement::try_new()?,
        })
    }

    fn advance(
        &mut self,
        authority: &mut AuthorityState,
        scheduler: &mut AutosaveScheduler<DiskStore>,
        budget: TickBudget,
    ) -> Result<TickPublication, ServerError> {
        let deadline = Deadline::after(Instant::now(), Duration::from_secs(30))?;
        let mut pending = self.acquisition.begin_encoded_tick(
            authority,
            scheduler,
            &mut self.generations,
            &mut self.encoding,
            budget,
        )?;
        loop {
            match pending.poll(deadline)? {
                SourceAcquisitionPoll::Ready(tick) => {
                    if let Some(error) = tick.first_error
                        && !matches!(error, ServerError::Capacity { .. })
                    {
                        return Err(error);
                    }
                    return Ok(tick.publication);
                }
                SourceAcquisitionPoll::Pending if deadline.expired(Instant::now()) => {
                    return Err(ServerError::Timeout {
                        operation: Operation::Encode,
                    });
                }
                SourceAcquisitionPoll::Pending => thread::yield_now(),
            }
        }
    }
}

impl WorkerLifecycle for LiveChunks {
    fn stop_new(&mut self) -> Result<(), ServerError> {
        self.generations.stop_new()?;
        self.encoding.stop_new()
    }
    fn cancel(&mut self) -> Result<(), ServerError> {
        self.generations.cancel()?;
        self.encoding.cancel()
    }
    fn wait(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        self.generations.wait(deadline)?;
        self.encoding.wait(deadline)
    }
    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        self.generations.close(deadline)?;
        self.encoding.close(deadline)?;
        self.retirement.close(deadline)
    }
}

fn finish_shutdown(
    authority: &mut AuthorityState,
    companions: &mut Option<CompanionRuntime>,
    mut scheduler: AutosaveScheduler<DiskStore>,
    workers: &mut LiveChunks,
    clock: &dyn Clock,
    budget: TickBudget,
    trigger: Option<&TickShutdownTrigger>,
) -> Result<(), ServeError> {
    let deadline =
        Deadline::after(Instant::now(), Duration::from_secs(30)).map_err(ServeError::Authority)?;

    while !workers
        .acquisition
        .poll_admitted_until_idle(authority, &mut scheduler, &mut workers.generations)
        .map_err(ServeError::Authority)?
    {
        if deadline.expired(clock.monotonic()) {
            return Err(ServeError::Authority(ServerError::Timeout {
                operation: Operation::Shutdown,
            }));
        }
        thread::sleep(Duration::from_millis(1));
    }
    let shared = SharedScheduler::new(scheduler);
    let mut reducer = ConfiguredFinalReducer(budget);
    let mut actors = shared.actors(clock);
    let mut store = shared.store();
    let mut configured_memory;
    let (mut idle_agent, mut idle_mcp, mut idle_memory) = (IdleAgent, IdleMcp, IdleMemory);
    let (memory, agent, mcp): (
        &mut dyn crate::contracts::MemoryFinalizer,
        &mut dyn AgentHandle,
        &mut dyn crate::contracts::McpLifecycle,
    ) = if let Some(runtime) = companions.as_mut() {
        let (owner, agent, mcp) = runtime.shutdown_handles_with_memory();
        configured_memory = owner.authoritative_finalizer();
        (&mut configured_memory, agent, mcp)
    } else {
        (&mut idle_memory, &mut idle_agent, &mut idle_mcp)
    };
    let mut ports = RuntimeShutdownPorts {
        reducer: &mut reducer,
        workers,
        actors: &mut actors,
        memory,
        store: &mut store,
        agent,
        mcp,
        clock,
    };
    loop {
        match run_shutdown(authority, &mut ports, deadline, trigger) {
            Ok(_) => break,
            Err(failure) if failure.report.retryable && !deadline.expired(clock.monotonic()) => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(failure) => return Err(ServeError::Shutdown(failure)),
        }
    }
    if let Some(runtime) = companions.as_mut() {
        runtime.agent_mut().mark_closed();
    }
    Ok(())
}

struct IdleAgent;
impl AgentHandle for IdleAgent {
    fn submit(&mut self, _: AgentRequest) -> Result<AgentRequestId, ServerError> {
        Err(ServerError::Internal {
            invariant: "idle agent",
        })
    }
    fn poll(&mut self, _: AgentRequestId) -> AgentPoll {
        AgentPoll::Failed(ServerError::Internal {
            invariant: "idle agent",
        })
    }
    fn cancel(&mut self, _: AgentRequestId, _: Deadline) -> Result<(), ServerError> {
        Ok(())
    }
    fn freeze(&mut self, _: &dyn Clock) -> Option<crate::contracts::FrozenLease> {
        None
    }
    fn release(
        &mut self,
        _: &crate::contracts::FrozenLease,
        _: Deadline,
    ) -> Result<(), ServerError> {
        Ok(())
    }
    fn close(&mut self, _: Deadline) -> Result<(), ServerError> {
        Ok(())
    }
}

struct IdleSnapshots;
impl SnapshotPort for IdleSnapshots {
    fn register(
        &mut self,
        _: NamespaceId,
        _: CompanionId,
        _: u64,
        _: crate::contracts::PlanningSnapshot,
        _: Deadline,
    ) -> Result<crate::contracts::SnapshotRegistration, ServerError> {
        Err(ServerError::Internal {
            invariant: "idle snapshots",
        })
    }
    fn complete(&mut self, _: crate::contracts::SnapshotId) -> Result<(), ServerError> {
        Ok(())
    }
    fn cancel(&mut self, _: crate::contracts::SnapshotId) -> Result<(), ServerError> {
        Ok(())
    }
    fn close(&mut self) -> Result<(), ServerError> {
        Ok(())
    }
}

struct IdleMcp;
impl crate::contracts::McpLifecycle for IdleMcp {
    fn close(&mut self, _: Deadline) -> Result<(), ServerError> {
        Ok(())
    }
}

struct IdleMemory;
impl crate::contracts::MemoryFinalizer for IdleMemory {
    fn pending(&self) -> crate::contracts::MemoryFinalizationReport {
        crate::contracts::MemoryFinalizationReport {
            completed: 0,
            outstanding: 0,
        }
    }
    fn begin_attempt(&mut self, _: Deadline) -> Result<(), ServerError> {
        Ok(())
    }
    fn drain(
        &mut self,
        _: Deadline,
    ) -> Result<crate::contracts::MemoryFinalizationReport, ServerError> {
        Ok(self.pending())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::host_tick::{ManualClock, TICK_PERIOD};
    use std::time::Instant;

    fn empty_authority() -> AuthorityState {
        AuthorityState::try_new(
            ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            7,
        )
        .unwrap()
    }

    #[test]
    fn paced_loop_advances_world_time_only_on_executed_ticks() {
        let mut authority = empty_authority();
        let mut sched = HostTickScheduler::new(ManualClock::new(Instant::now()));
        let before = authority.next_tick();
        sched.clock_mut().advance(TICK_PERIOD);
        assert_eq!(sched.poll(), 1);
        authority.advance_tick_full().unwrap();
        assert_eq!(authority.next_tick(), before + 1);
        sched.clock_mut().advance(TICK_PERIOD * 5);
        let due = sched.poll();
        assert_eq!(due, 2);
        for _ in 0..due {
            authority.advance_tick_full().unwrap();
        }
        assert_eq!(
            authority.next_tick(),
            before + 3,
            "five late periods execute two ticks; dropped periods skip world time"
        );
    }

    #[test]
    fn run_paced_loop_executes_two_on_time_ticks() {
        use std::cell::Cell;
        let ticks = Cell::new(0u8);
        let periods = Cell::new(0u8);
        run_paced_loop(
            HostTickScheduler::new(ManualClock::new(Instant::now())),
            |sched| {
                if ticks.get() >= 2 {
                    return true;
                }
                periods.set(periods.get() + 1);
                sched.clock_mut().advance(TICK_PERIOD);
                false
            },
            || ticks.set(ticks.get() + 1),
            None,
        );
        assert_eq!(ticks.get(), 2);
        assert!(periods.get() >= 2);
    }

    #[test]
    fn stop_after_the_due_tick_skips_the_catch_up_tick() {
        let mut scheduler = HostTickScheduler::new(ManualClock::new(Instant::now()));
        scheduler.clock_mut().advance(TICK_PERIOD * 4);
        let ticks = std::cell::Cell::new(0);
        run_paced_loop(
            scheduler,
            |_| ticks.get() >= 1,
            || ticks.set(ticks.get() + 1),
            None,
        );
        assert_eq!(ticks.get(), 1);
    }

    #[test]
    fn wall_period_constant_is_fifty_ms() {
        assert_eq!(TICK_PERIOD, Duration::from_millis(50));
    }

    #[test]
    fn production_serve_source_does_not_call_advance_tick_full() {
        let serve = std::fs::read_to_string(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/runtime/serve.rs"),
        )
        .unwrap();
        let production = production_source(&serve);
        assert!(
            !production.contains("advance_tick_full"),
            "production serve must drive ServerTick::step, not advance_tick_full"
        );
        assert!(
            production.contains("tick.step(") || production.contains("ServerTick"),
            "production serve must call ServerTick::step"
        );
        assert!(
            production.contains("set_trusted_observer_enabled"),
            "production serve must enable the trusted observer flag"
        );
    }

    /// Drop `#[cfg(test)]` items (brace-matched) and line comments so an early
    /// test module cannot hide later production source from the guard.
    fn production_source(text: &str) -> String {
        strip_cfg_test_items(text)
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn strip_cfg_test_items(source: &str) -> String {
        let lines: Vec<&str> = source.lines().collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let trimmed = lines[i].trim_start();
            // Same-line form: `#[cfg(test)] hooks: ...` — drop the whole line.
            if trimmed.starts_with("#[cfg(test)]") && trimmed != "#[cfg(test)]" {
                i += 1;
                continue;
            }
            if trimmed == "#[cfg(test)]" {
                i = skip_cfg_test_item(&lines, i);
                continue;
            }
            out.push(lines[i]);
            i += 1;
        }
        out.join("\n")
    }

    fn skip_cfg_test_item(lines: &[&str], start: usize) -> usize {
        let mut i = start + 1;
        while i < lines.len() {
            let t = lines[i].trim_start();
            if t.is_empty() || t.starts_with("//") || t.starts_with("#[") {
                i += 1;
                continue;
            }
            break;
        }
        if i >= lines.len() {
            return i;
        }
        let mut depth = 0isize;
        let mut seen_brace = false;
        while i < lines.len() {
            let line = lines[i];
            for ch in line.chars() {
                match ch {
                    '{' => {
                        depth += 1;
                        seen_brace = true;
                    }
                    '}' => depth -= 1,
                    _ => {}
                }
            }
            i += 1;
            let t = line.trim_end();
            if !seen_brace && (t.ends_with(';') || t.ends_with(',')) {
                break;
            }
            if seen_brace && depth <= 0 {
                break;
            }
        }
        i
    }
}
