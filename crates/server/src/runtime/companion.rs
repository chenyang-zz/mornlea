//! Companion startup: durable aggregate bootstrap, authority handoff, and Agent services.

use std::fmt;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use domain::{ChunkPos, CompanionId, CompanionName, Dimension};
use storage::{CompanionMergeError, CompanionSave, PlayerId};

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

/// Injected startup capabilities.
pub struct CompanionStartupPorts<'a> {
    pub clock: Arc<dyn Clock + Send + Sync>,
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

/// Returns the environment variable value if set and non-empty.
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
    MissingCredential,
    Load(ServerError),
    Merge(String),
    Identity(ServerError),
    Save(ServerError),
    Agent(ServerError),
    Authority(ServerError),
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
    pub fn client(&self) -> ClientInstanceId {
        self.client
    }

    pub fn namespace(&self) -> NamespaceId {
        self.namespace
    }

    pub fn current_lease(&self) -> Option<(crate::contracts::LeaseId, u64)> {
        self.lease.current_lease()
    }

    pub fn lease_phase(&self) -> ControlPhase {
        self.lease.control_phase()
    }

    pub fn lease_worker_running(&self) -> bool {
        self.lease.pending_control_worker()
    }

    pub fn mcp_endpoint(&self) -> &str {
        self.mcp.endpoint()
    }

    pub fn snapshots(&self) -> &SnapshotRegistry {
        &self.snapshots
    }

    pub fn lease_mut(&mut self) -> &mut LeaseController {
        &mut self.lease
    }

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

    pub fn planning_handles(
        &mut self,
    ) -> (
        &mut dyn crate::contracts::AgentHandle,
        &mut dyn crate::contracts::SnapshotPort,
    ) {
        (&mut self.lease, &mut self.snapshots)
    }
}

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
    pub fn definitions(&self) -> &[(CompanionId, CompanionName)] {
        &self.definitions
    }

    pub fn task_timeout_minutes(&self) -> TaskTimeoutMinutes {
        self.task_timeout_minutes
    }

    pub fn agent(&self) -> &AgentServices {
        &self.agent
    }

    pub fn agent_mut(&mut self) -> &mut AgentServices {
        &mut self.agent
    }

    /// Transfers planner reservations and any in-flight Commit IDs before shutdown.
    pub fn prepare_shutdown_memory(
        &mut self,
        pending: Vec<(CommitReservation, Option<crate::contracts::AgentRequestId>)>,
    ) -> Result<(), ServerError> {
        self.shutdown_memory.adopt_reservations(pending)
    }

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
    let credential = credential(ai.api_key_env())
        .filter(|value| !value.is_empty())
        .ok_or(CompanionStartError::MissingCredential)?;
    let wire = AgentHttpWire::try_new(ai.endpoint(), &credential, clock.clone())
        .map_err(CompanionStartError::Agent)?;

    let loaded = load_companions(disk)?;
    let (dimension, anchor) = spawn_point(state)?;
    if dimension != i32::from(Dimension::OVERWORLD.get()) {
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

fn retire_unconfigured(
    disk: &mut dyn DiskBackend,
    identity: &mut dyn FnMut() -> Result<[u8; 16], ServerError>,
) -> Result<(), CompanionStartError> {
    if let Some(loaded) = load_companions(disk)? {
        merge_and_save(disk, &loaded, &[], identity)?;
    }
    Ok(())
}

fn load_companions(
    disk: &mut dyn DiskBackend,
) -> Result<Option<CompanionSave>, CompanionStartError> {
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

mod agent;
use self::agent::{close_deadline, start_agent};
mod persistence;
use self::persistence::merge_and_save;
