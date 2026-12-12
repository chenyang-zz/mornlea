//! Configured companion startup: the durable save bootstrap, the authority
//! handoff, and Agent service startup.
//!
//! This mirrors the Go `NewHost` companion bootstrap. With no configured
//! companion an existing aggregate is still merged so retired companions
//! become inactive tombstones, and nothing else starts. With companions the
//! credential is checked before any save I/O, the aggregate is loaded,
//! merged with the configured anchor bodies, and saved durably when the merge
//! changed it, then the Agent wire, namespace lease controller, snapshot
//! registry, and MCP service start, and only then does the authority receive
//! the complete aggregate. Every failure stops startup and retires whatever
//! this function started; the Python Agent process is never launched here.
//!
//! Configured bodies take the world spawn dimension, as in Go. Go builds
//! those bodies at the metadata spawn dimension and its merge validation
//! refuses any companion body outside the Overworld, so a configured
//! non-Overworld spawn refuses startup here too: the stored aggregate stays
//! untouched, nothing spawns or starts, and no identity is minted. Every
//! endpoint the config accepts starts; an Agent that cannot be reached or
//! cannot serve the request target fails on the lease worker instead.
//!
//! The per-tick plan loop (planning snapshot, outcome install, task runner,
//! task timeout) is assembled by `tick_loop`, which reads the frozen
//! timeout from this runtime once at startup.

use std::fmt;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mornlea_domain::{ChunkPos, CompanionId, CompanionName, Dimension};
use mornlea_storage::{CompanionMergeError, CompanionSave, PlayerId, StoredCompanions};

use super::config::AiConfig;
use crate::agent::http::AgentHttpWire;
use crate::agent::lease::{ControlPhase, LeaseConfig, LeaseController};
use crate::agent::mcp::{FrozenTools, MCP_ENDPOINT_PATH, McpService};
use crate::agent::memory::{CommitReservation, MemoryOwner};
use crate::agent::snapshot::{SnapshotRegistry, SystemEntropy};
use crate::contracts::{
    AgentHandle, ClientInstanceId, Clock, Deadline, DiskBackend, LoadedValue, NamespaceId,
    Operation, OwnedSnapshot, SaveKey, SaveRequest, SaveTicket, SaveUrgency, SaveValue,
    ServerError,
};
use crate::core::anchor_body;
use crate::core::companion_runner::TaskTimeoutMinutes;
use crate::state::AuthorityState;

/// Bound for retiring Agent services after a failed startup or on drop.
pub const AGENT_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Injected startup capabilities. Production passes [`SystemClock`],
/// [`env_credential`], and [`system_identity`]; tests inject deterministic
/// doubles.
pub struct CompanionStartupPorts<'a> {
    /// Clock shared by the Agent wire, lease controller, and snapshot registry.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// Reads the credential named by `ai.agentService.apiKeyEnv`.
    pub credential: &'a dyn Fn(&str) -> Option<String>,
    /// Mints raw UUIDv4 bytes for save lifecycle identities and the Agent
    /// client instance.
    pub identity: &'a mut dyn FnMut() -> Result<[u8; 16], ServerError>,
}

/// Process clock: real monotonic time and wall-clock unix milliseconds.
pub struct SystemClock;

impl Clock for SystemClock {
    fn monotonic(&self) -> Instant {
        Instant::now()
    }

    fn unix_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
            .unwrap_or(0)
    }
}

/// Go `os.Getenv`: an unset or empty variable yields no credential.
pub fn env_credential(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Operating-system entropy shaped into a random UUIDv4.
pub fn system_identity() -> Result<[u8; 16], ServerError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| ServerError::Internal {
        invariant: "companion identity entropy",
    })?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(bytes)
}

/// Typed startup refusal. No variant carries the credential value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CompanionStartError {
    /// The credential variable is unset or empty; nothing was read or written.
    MissingCredential,
    /// The companion aggregate could not be loaded (corrupt, future, I/O).
    Load(ServerError),
    /// The configured merge refused the stored aggregate.
    Merge(String),
    /// Identity entropy failed.
    Identity(ServerError),
    /// The merged aggregate could not be saved durably.
    Save(ServerError),
    /// An Agent service failed to start.
    Agent(ServerError),
    /// The authority refused the complete aggregate.
    Authority(ServerError),
    /// Configured companions would spawn outside the Overworld, which the
    /// companion merge validation refuses; nothing was saved or started.
    NonOverworldSpawn { dimension: i32 },
}

impl fmt::Display for CompanionStartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCredential => {
                write!(f, "companion startup: Agent credential variable is empty")
            }
            Self::Load(error) => write!(f, "companion startup: load companions: {error:?}"),
            Self::Merge(detail) => write!(f, "companion startup: merge companions: {detail}"),
            Self::Identity(error) => write!(f, "companion startup: identity: {error:?}"),
            Self::Save(error) => write!(f, "companion startup: save companions: {error:?}"),
            Self::Agent(error) => write!(f, "companion startup: start Agent services: {error:?}"),
            Self::Authority(error) => write!(f, "companion startup: authority handoff: {error:?}"),
            Self::NonOverworldSpawn { dimension } => write!(
                f,
                "companion startup: world spawn dimension {dimension} is not the Overworld"
            ),
        }
    }
}

impl std::error::Error for CompanionStartError {}

/// Started Agent services owned by the companion runtime.
pub struct AgentServices {
    client: ClientInstanceId,
    namespace: NamespaceId,
    lease: LeaseController,
    snapshots: SnapshotRegistry,
    mcp: McpService,
    closed: bool,
}

impl AgentServices {
    /// Client instance identity presented on every Agent request.
    pub fn client(&self) -> ClientInstanceId {
        self.client
    }

    /// Agent namespace taken from the durable companion aggregate.
    pub fn namespace(&self) -> NamespaceId {
        self.namespace
    }

    /// Current namespace lease and fence, if the control worker holds one.
    pub fn current_lease(&self) -> Option<(crate::contracts::LeaseId, u64)> {
        self.lease.current_lease()
    }

    /// Lease control machine phase.
    pub fn lease_phase(&self) -> ControlPhase {
        self.lease.control_phase()
    }

    /// Whether the lease control worker is still running.
    pub fn lease_worker_running(&self) -> bool {
        self.lease.pending_control_worker()
    }

    /// Loopback MCP endpoint the Agent calls back into.
    pub fn mcp_endpoint(&self) -> &str {
        self.mcp.endpoint()
    }

    /// Snapshot registry shared with the MCP service.
    pub fn snapshots(&self) -> &SnapshotRegistry {
        &self.snapshots
    }

    /// Mutable lease controller. Shutdown releases and closes through the
    /// [`AgentHandle`] implementation rather than a combined close.
    pub fn lease_mut(&mut self) -> &mut LeaseController {
        &mut self.lease
    }

    /// Mutable MCP service for the [`McpLifecycle`] close phase.
    pub fn mcp_mut(&mut self) -> &mut McpService {
        &mut self.mcp
    }

    /// Marks the services closed after an explicit phased shutdown so Drop
    /// does not close them again.
    pub fn mark_closed(&mut self) {
        self.closed = true;
    }

    /// Splits the lease and MCP handles for [`crate::core::shutdown::ShutdownPorts`].
    ///
    /// Release, AgentClose and McpClose run as separate core phases; the two
    /// mutable borrows cannot share one `AgentServices` slot.
    pub fn shutdown_handles(
        &mut self,
    ) -> (
        &mut dyn crate::contracts::AgentHandle,
        &mut dyn crate::contracts::McpLifecycle,
    ) {
        (&mut self.lease, &mut self.mcp)
    }

    /// Splits the lease (Agent business handle) and snapshot registry for one
    /// [`crate::runtime::companion_planning::CompanionPlanningPorts`] borrow.
    pub fn planning_handles(
        &mut self,
    ) -> (
        &mut dyn crate::contracts::AgentHandle,
        &mut dyn crate::contracts::SnapshotPort,
    ) {
        (&mut self.lease, &mut self.snapshots)
    }
}

/// Lease release and close follow Go `host_shutdown.go:124-145`: freeze and
/// release first; a failed release keeps the lease, Agent and MCP for retry;
/// only a successful release proceeds to close the lease (AgentClose).
impl AgentHandle for AgentServices {
    fn submit(
        &mut self,
        request: crate::contracts::AgentRequest,
    ) -> Result<crate::contracts::AgentRequestId, ServerError> {
        self.lease.submit(request)
    }

    fn poll(&mut self, id: crate::contracts::AgentRequestId) -> crate::contracts::AgentPoll {
        self.lease.poll(id)
    }

    fn cancel(
        &mut self,
        id: crate::contracts::AgentRequestId,
        deadline: Deadline,
    ) -> Result<(), ServerError> {
        self.lease.cancel(id, deadline)
    }

    fn freeze(&mut self, clock: &dyn Clock) -> Option<crate::contracts::FrozenLease> {
        self.lease.freeze(clock)
    }

    fn release(
        &mut self,
        lease: &crate::contracts::FrozenLease,
        deadline: Deadline,
    ) -> Result<(), ServerError> {
        self.lease.release(lease, deadline)
    }

    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        self.lease.close(deadline)
    }
}

/// MCP close follows Go `host_shutdown.go:148` after the lease and Agent close.
impl crate::contracts::McpLifecycle for AgentServices {
    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        let result = self.mcp.close_until(deadline);
        if result.is_ok() {
            self.closed = true;
        }
        result
    }
}

impl Drop for AgentServices {
    fn drop(&mut self) {
        if !self.closed {
            // Best-effort teardown outside the shutdown machine: lease then
            // MCP, matching the successful Go close order, with no release
            // (release belongs to an explicit shutdown attempt).
            let deadline = close_deadline();
            let _ = self.lease.close(deadline);
            let _ = self.mcp.close_until(deadline);
            self.closed = true;
        }
    }
}

/// Configured companion runtime after a successful startup.
pub struct CompanionRuntime {
    definitions: Vec<(CompanionId, CompanionName)>,
    task_timeout_minutes: TaskTimeoutMinutes,
    shutdown_memory: MemoryOwner,
    agent: AgentServices,
}

impl CompanionRuntime {
    /// Configured companions handed to the authority, in file order.
    pub fn definitions(&self) -> &[(CompanionId, CompanionName)] {
        &self.definitions
    }

    /// Task timeout frozen at startup from `AiConfig`; the tick assembly
    /// reads it once and hands it to the plan loop by value.
    pub fn task_timeout_minutes(&self) -> TaskTimeoutMinutes {
        self.task_timeout_minutes
    }

    /// Started Agent services.
    pub fn agent(&self) -> &AgentServices {
        &self.agent
    }

    /// Mutable Agent services, for an explicit close.
    pub fn agent_mut(&mut self) -> &mut AgentServices {
        &mut self.agent
    }

    pub(super) fn planning_services(&mut self) -> (&mut AgentServices, &mut MemoryOwner) {
        (&mut self.agent, &mut self.shutdown_memory)
    }

    /// Transfers planner reservations and any in-flight Commit IDs before shutdown.
    pub fn prepare_shutdown_memory(
        &mut self,
        pending: Vec<(CommitReservation, Option<crate::contracts::AgentRequestId>)>,
    ) -> Result<(), ServerError> {
        self.shutdown_memory.adopt_reservations(pending)
    }

    /// Borrows the three providers in the order used by the shutdown machine.
    pub fn shutdown_handles_with_memory(
        &mut self,
    ) -> (
        &mut MemoryOwner,
        &mut dyn crate::contracts::AgentHandle,
        &mut dyn crate::contracts::McpLifecycle,
    ) {
        let (agent, mcp) = self.agent.shutdown_handles();
        (&mut self.shutdown_memory, agent, mcp)
    }
}

/// Runs the configured companion startup against an unstarted authority.
///
/// `disk` must be the world store before it moves into the save scheduler,
/// and `state` must already own live chunks, actor saves, and player
/// persistence with no tick run. Returns `Ok(None)` when no companion is
/// configured. A configured spawn outside the Overworld is a typed refusal
/// with the stored aggregate untouched.
pub fn start_companions(
    ai: Option<&AiConfig>,
    disk: &mut dyn DiskBackend,
    state: &mut AuthorityState,
    ports: CompanionStartupPorts<'_>,
) -> Result<Option<CompanionRuntime>, CompanionStartError> {
    let CompanionStartupPorts {
        clock,
        credential,
        identity,
    } = ports;
    let Some(ai) = ai.filter(|ai| !ai.companions().is_empty()) else {
        retire_unconfigured(disk, identity)?;
        return Ok(None);
    };
    // The static Agent boundary precedes any companion save read, so a bad
    // credential never triggers I/O. Every endpoint the config accepted
    // constructs the wire; one the Agent cannot serve fails per request on
    // the lease worker, never here.
    let credential = credential(ai.api_key_env())
        .filter(|value| !value.is_empty())
        .ok_or(CompanionStartError::MissingCredential)?;
    let wire = AgentHttpWire::try_new(ai.endpoint(), &credential, clock.clone())
        .map_err(CompanionStartError::Agent)?;

    let loaded = load_companions(disk)?;
    let (dimension, anchor) = spawn_point(state)?;
    if dimension != i32::from(Dimension::OVERWORLD.get()) {
        // Go builds the configured bodies at this dimension and the merge
        // validation refuses a body outside the Overworld, so startup stops
        // before any merge, save, Agent start, or identity mint.
        return Err(CompanionStartError::NonOverworldSpawn { dimension });
    }
    let loaded = loaded.unwrap_or_default();
    let active: Vec<_> = ai
        .companions()
        .iter()
        .map(|(id, _)| anchor_body(*id, dimension, anchor))
        .collect();
    let durable = merge_and_save(disk, &loaded, &active, identity)?;

    let client =
        ClientInstanceId::try_from_bytes(identity().map_err(CompanionStartError::Identity)?)
            .map_err(CompanionStartError::Identity)?;
    let namespace = NamespaceId::try_from_bytes(durable.agent_namespace_id.to_bytes())
        .map_err(CompanionStartError::Agent)?;
    let mut agent = start_agent(wire, client, namespace, Arc::clone(&clock))?;
    if let Err(error) = state.enable_companion_persistence(ai.companions(), durable) {
        let deadline = close_deadline();
        let _ = agent.lease.close(deadline);
        let _ = agent.mcp.close_until(deadline);
        agent.closed = true;
        return Err(CompanionStartError::Authority(error));
    }
    Ok(Some(CompanionRuntime {
        definitions: ai.companions().to_vec(),
        task_timeout_minutes: ai.task_timeout_minutes(),
        shutdown_memory: MemoryOwner::new_waiting_for_lease(
            Box::new(agent.lease.clone()),
            clock,
            client,
            namespace,
        ),
        agent,
    }))
}

/// Go `bootstrapCompanionPersistence` with no configured companion: an
/// existing aggregate is merged with no active body so formerly configured
/// companions become tombstones, saved only when that changed it.
fn retire_unconfigured(
    disk: &mut dyn DiskBackend,
    identity: &mut dyn FnMut() -> Result<[u8; 16], ServerError>,
) -> Result<(), CompanionStartError> {
    if let Some(loaded) = load_companions(disk)? {
        merge_and_save(disk, &loaded, &[], identity)?;
    }
    Ok(())
}

/// Loads the aggregate; a missing file is `None`, every other failure stops.
fn load_companions(
    disk: &mut dyn DiskBackend,
) -> Result<Option<StoredCompanions>, CompanionStartError> {
    match disk.load(SaveKey::Companions) {
        Ok(LoadedValue::Companions(loaded)) => Ok(Some(loaded)),
        Ok(_) => Err(CompanionStartError::Load(ServerError::Internal {
            invariant: "companion load family",
        })),
        Err(ServerError::Io {
            operation: Operation::Load,
            kind: std::io::ErrorKind::NotFound,
        }) => Ok(None),
        Err(error) => Err(CompanionStartError::Load(error)),
    }
}

/// World spawn dimension and anchor column from the authority's frozen
/// metadata.
fn spawn_point(state: &AuthorityState) -> Result<(i32, ChunkPos), CompanionStartError> {
    match &state.metadata_snapshot().value {
        SaveValue::Metadata(metadata) => Ok((
            metadata.spawn_dimension,
            ChunkPos::new(metadata.spawn_anchor.x, metadata.spawn_anchor.z),
        )),
        _ => Err(CompanionStartError::Authority(ServerError::Internal {
            invariant: "companion spawn anchor",
        })),
    }
}

/// Merges the configured bodies into the stored aggregate and, when the
/// merge changed it, saves the result durably before returning it.
fn merge_and_save(
    disk: &mut dyn DiskBackend,
    loaded: &StoredCompanions,
    active: &[mornlea_storage::CompanionBody],
    identity: &mut dyn FnMut() -> Result<[u8; 16], ServerError>,
) -> Result<StoredCompanions, CompanionStartError> {
    let mut generate = || identity().map(PlayerId::from_bytes);
    let (merged, changed) = mornlea_storage::merge_companions_v5(
        loaded,
        active,
        Some(&mut generate),
    )
    .map_err(|error| match error {
        CompanionMergeError::Identity(error) => CompanionStartError::Identity(error),
        CompanionMergeError::Storage(error) => CompanionStartError::Merge(error.to_string()),
    })?;
    if changed {
        save_companions(disk, &merged)?;
    }
    Ok(merged)
}

fn save_companions(
    disk: &mut dyn DiskBackend,
    merged: &StoredCompanions,
) -> Result<(), CompanionStartError> {
    let save = CompanionSave {
        revision: merged.revision,
        agent_namespace_id: merged.agent_namespace_id,
        records: merged.records.clone(),
        lifecycles: merged.lifecycles.clone(),
        queues: merged.queues.clone(),
    };
    let bytes = mornlea_storage::companions_encoded_len(&save).map_err(|_| {
        CompanionStartError::Save(ServerError::InvalidInput {
            field: "companions",
        })
    })?;
    let snapshot = OwnedSnapshot::try_new(
        SaveKey::Companions,
        merged.revision,
        bytes,
        SaveUrgency::Autosave,
        SaveValue::Companions(save),
    )
    .map_err(CompanionStartError::Save)?;
    let ticket = SaveTicket::try_from_raw(1).map_err(CompanionStartError::Save)?;
    let completion = disk.write(
        ticket,
        SaveRequest {
            snapshots: vec![snapshot],
        },
    );
    if let Some(error) = completion.error {
        return Err(CompanionStartError::Save(error));
    }
    if completion.committed != [(SaveKey::Companions, merged.revision)] {
        return Err(CompanionStartError::Save(ServerError::Internal {
            invariant: "companion bootstrap commit",
        }));
    }
    Ok(())
}

/// Go `NewHost` Agent wiring: the namespace lease controller starts its
/// control worker immediately, then the snapshot registry and the loopback
/// MCP service. A refused acquire stays on the worker and never surfaces
/// here; only constructor failures stop startup, after retiring what
/// already started.
fn start_agent(
    wire: AgentHttpWire,
    client: ClientInstanceId,
    namespace: NamespaceId,
    clock: Arc<dyn Clock + Send + Sync>,
) -> Result<AgentServices, CompanionStartError> {
    let mut lease = LeaseController::try_new(
        LeaseConfig {
            client_instance_id: client,
            namespace_id: namespace,
        },
        Arc::new(wire),
        clock.clone(),
    )
    .map_err(CompanionStartError::Agent)?;
    let close_lease = |lease: &mut LeaseController, error: ServerError| {
        let _ = lease.close(close_deadline());
        CompanionStartError::Agent(error)
    };
    if let Err(error) = lease.spawn_control_worker() {
        return Err(close_lease(&mut lease, error));
    }
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(_) => {
            return Err(close_lease(
                &mut lease,
                ServerError::InvalidInput {
                    field: "mcp_listen",
                },
            ));
        }
    };
    let endpoint = match listener.local_addr() {
        Ok(address) => format!("http://{address}{MCP_ENDPOINT_PATH}"),
        Err(_) => {
            return Err(close_lease(
                &mut lease,
                ServerError::InvalidInput {
                    field: "mcp_listen",
                },
            ));
        }
    };
    let snapshots = match SnapshotRegistry::try_new(clock, Arc::new(SystemEntropy::new()), endpoint)
    {
        Ok(snapshots) => snapshots,
        Err(error) => return Err(close_lease(&mut lease, error)),
    };
    let mcp = match McpService::try_new_with(snapshots.clone(), Arc::new(FrozenTools), listener) {
        Ok(mcp) => mcp,
        Err(error) => {
            snapshots.close_shared();
            return Err(close_lease(&mut lease, error));
        }
    };
    Ok(AgentServices {
        client,
        namespace,
        lease,
        snapshots,
        mcp,
        closed: false,
    })
}

fn close_deadline() -> Deadline {
    let now = Instant::now();
    Deadline::after(now, AGENT_CLOSE_TIMEOUT).unwrap_or_else(|_| Deadline::at(now))
}
