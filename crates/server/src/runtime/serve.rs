use std::fmt;
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use domain::{ChunkPos, CompanionId, Dimension, WorldGenSettings};
use storage::{HostileMobs, PassiveMobs};

use crate::contracts::{
    AgentHandle, AgentPoll, AgentRequest, AgentRequestId, ClientInstanceId, Clock, ConnectionId,
    ConnectionProgress, Deadline, DiskBackend, LoadedValue, NamespaceId, Operation, SaveBudget,
    SaveKey, ServerError, ServerLimits, SnapshotPort, StoreHandle, StoreLimits, StoreLimitsParts,
    TickBudget, TickPublication, WorkerLifecycle,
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
use crate::runtime::host_tick::{HostClock, HostTickMetrics, HostTickScheduler, WallClock};
use crate::runtime::shutdown::{
    RuntimeShutdownPorts, TickOutcome, TickShutdownTrigger, outcome_from_step, run_shutdown,
};
use crate::runtime::tick_loop::{ServerTick, TickStartup};
use crate::runtime::trusted_observer::TrustedObserverHost;
use crate::runtime::{LogLevel, RuntimeConfig};
use crate::state::AuthorityState;
use crate::store::disk::DiskStore;
use crate::store::mailbox::StoreMailbox;
use crate::store::scheduler::{AutosaveScheduler, SchedulerConfig};
use crate::store::shutdown::SharedScheduler;
use crate::transport::live::LoginDriver;
use crate::transport::tcp::TcpTransport;

/// Installs SIGINT/SIGTERM handlers that set `stop`. Call once before [`run`].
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

mod world_creation;
pub use world_creation::WorldCreationOptions;
use world_creation::random_world_seed;

pub struct ServeOptions {
    pub world: PathBuf,
    pub listen: SocketAddr,
    /// When `Some(n)`, stop after `n` ticks (smoke/tests). `None` runs until
    /// [`arm_stop_on_unix_signal`] / the `stop` flag (production control-plane).
    pub max_ticks: Option<u64>,
    pub config: Option<PathBuf>,
    /// When true, the first TCP accept attaches as the trusted observer via
    /// [`TrustedObserverHost`] instead of entering the player login path.
    pub attach_trusted_observer_on_accept: bool,
    pub world_creation: WorldCreationOptions,
}

#[derive(Debug)]
pub enum ServeError {
    Config(crate::runtime::ConfigError),
    Disk(ServerError),
    WorldCreationMismatch { field: &'static str },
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
            Self::WorldCreationMismatch { field } => {
                write!(f, "world creation option {field} differs from stored world")
            }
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
    scheduler: HostTickScheduler<C>,
    mut stop: impl FnMut(&mut HostTickScheduler<C>) -> bool,
    mut on_tick: impl FnMut(),
    idle_sleep: Option<Duration>,
) -> HostTickMetrics {
    let mut unit = ();
    run_paced_loop_with_idle(
        scheduler,
        &mut unit,
        |sched, _| stop(sched),
        |_| on_tick(),
        |_| {},
        idle_sleep,
    )
}

pub(super) fn run_paced_loop_with_idle<C: HostClock, S>(
    mut scheduler: HostTickScheduler<C>,
    state: &mut S,
    mut stop: impl FnMut(&mut HostTickScheduler<C>, &S) -> bool,
    mut on_tick: impl FnMut(&mut S),
    mut on_idle: impl FnMut(&mut S),
    idle_sleep: Option<Duration>,
) -> HostTickMetrics {
    while !stop(&mut scheduler, state) {
        let due = scheduler.poll();
        if due == 0 {
            on_idle(state);
            if let Some(pause) = idle_sleep {
                std::thread::sleep(pause);
            }
            continue;
        }
        let start = scheduler.clock().now();
        on_tick(state);
        let elapsed = scheduler.clock().now().saturating_duration_since(start);
        scheduler.record_tick_duration(elapsed);
        if due == 2 && !stop(&mut scheduler, state) {
            let start = scheduler.clock().now();
            on_tick(state);
            let elapsed = scheduler.clock().now().saturating_duration_since(start);
            scheduler.record_tick_duration(elapsed);
        }
    }
    scheduler.metrics()
}

/// Production wall-clock loop at 20 TPS with a 1 ms idle pause.
pub fn run_wall_clock_loop(mut stop: impl FnMut() -> bool, on_tick: impl FnMut()) {
    let _ = run_paced_loop(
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

fn server_limits() -> Result<ServerLimits, ServeError> {
    ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).map_err(ServeError::Authority)
}

fn store_limits() -> Result<StoreLimits, ServeError> {
    StoreLimits::try_new(StoreLimitsParts {
        workers: 2,
        player_snapshots: 16,
        companion_snapshots: 3,
        hostile_snapshots: 3,
        passive_snapshots: 3,
        metadata_snapshots: 1,
        max_owned_chunks: 8,
        max_owned_encoded_bytes: 4_194_304,
    })
    .map_err(ServeError::Store)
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

struct LiveChunks {
    acquisition: SourceAcquisition,
    generations: GenerationPool,
    encoding: SourceSnapshotEncoding,
    retirement: BackgroundChunkRetirement,
}

impl LiveChunks {
    fn new(
        generation: WorldGenSettings,
        spawn_anchor: ChunkPos,
        fluid_enabled: bool,
    ) -> Result<Self, ServerError> {
        Ok(Self {
            acquisition: SourceAcquisition::new(),
            generations: GenerationPool::try_new(generation, spawn_anchor, fluid_enabled, 2)?,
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

mod run;
pub use self::run::run;
#[cfg(test)]
mod tests;
