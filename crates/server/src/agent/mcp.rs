//! Stateless loopback HTTP `/mcp` service (protocol `2025-11-25`, app `v1`)
//! over frozen planning snapshots.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use super::json::write_string;
use crate::agent::snapshot::{SnapshotLease, SnapshotRegistry, canonical_snapshot_digest};
use crate::contracts::{Deadline, McpLifecycle, Operation, PlanBlock, ServerError};

mod contract;
pub use contract::{
    McpContract, McpToolContract, load_contract, tool_canonical_limit, tool_domain_codes,
    tool_max_calls_per_run, tool_model_visible,
};
mod blocks;
use blocks::{block_by_name, block_name, item_name, mine_description, mineable_block, place_entry};
mod json_codec;
pub use json_codec::{JsonNumber, JsonVal};
mod tools;
pub use tools::{FrozenTools, PlanningTools, ToolFault, ToolSuccess};
use tools::{encode_tool, strict_object, text_valid, tool_checkpoint, uuid_text};
mod terrain;
use terrain::{
    HINT_INVALID_SCHEMA, HINT_MISSING_ITEM, HINT_OUT_OF_BOUNDS, HINT_SNAPSHOT_MISMATCH,
    HINT_UNKNOWN_BLOCK, HINT_UNKNOWN_PLAYER, HINT_UNMINEABLE, find_blocks_tool, terrain_lookup,
    terrain_tool,
};
mod planning;
use planning::validate_plan_tool;
mod transport;
use transport::{
    OuterError, content_type_is_json, header_values, read_body_limited, read_head, respond,
    respond_error, serve_loop,
};
mod envelope;
use envelope::parse_envelope;
mod dispatch;
use dispatch::serve_connection;

/// Frozen MCP protocol version required after `initialize`.
pub const MCP_PROTOCOL_VERSION: &str = "2025-11-25";
/// Frozen application contract version served by this endpoint.
pub const MCP_APP_VERSION: &str = "v1";
/// Frozen endpoint path; the query string must be empty.
pub const MCP_ENDPOINT_PATH: &str = "/mcp";
/// Inclusive request body cap, mirroring the manifest.
pub const MAX_MCP_REQUEST_BYTES: usize = 256 * 1024;
/// Inclusive wire response cap, mirroring the manifest.
pub const MAX_MCP_RESPONSE_BYTES: usize = 160 * 1024;
/// Inclusive canonical byte cap for a `validate_plan` candidate.
pub const MAX_PLAN_INPUT_BYTES: usize = 64 * 1024;
/// Header block budget including the request line.
pub const MAX_MCP_HEADER_BYTES: usize = 16 * 1024;
/// Header read budget per connection.
pub const MCP_READ_HEADER_TIMEOUT: Duration = Duration::from_secs(5);
/// Body read budget per connection.
pub const MCP_READ_TIMEOUT: Duration = Duration::from_secs(35);
/// Response write budget per connection.
pub const MCP_WRITE_TIMEOUT: Duration = Duration::from_secs(35);
/// Idle timeout budget (connections serve one request and close).
pub const MCP_IDLE_TIMEOUT: Duration = Duration::from_secs(5);

const BLOCK_Y_MIN: i32 = -64;
const BLOCK_Y_MAX: i32 = 320;

fn invalid(field: &'static str) -> ServerError {
    ServerError::InvalidInput { field }
}

const MANIFEST_JSON: &str =
    include_str!("../../../../../../packages/contracts/companion-agent/mcp-v1/manifest.json");
const SCHEMA_JSON: &str =
    include_str!("../../../../../../packages/contracts/companion-agent/mcp-v1/schema.json");

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

const MAX_MCP_CONNECTIONS: usize = 16;

struct ConnectionOwner {
    shutdown: TcpStream,
    join: Option<std::thread::JoinHandle<()>>,
}

struct ServiceInner {
    registry: SnapshotRegistry,
    tools: Arc<dyn PlanningTools>,
    contract: McpContract,
    authority: String,
    origin: String,
    endpoint: String,
    closing: AtomicBool,
    done: mpsc::Sender<Result<(), String>>,
    connections: Mutex<Vec<ConnectionOwner>>,
    close_start: Mutex<bool>,
    diagnostic: Mutex<Option<ServerError>>,
}

/// Stateless MCP service with bounded ownership of loopback connections.
/// Only successful explicit deadline-aware close proves all joins retired;
/// compatibility cleanup cannot kill a held synchronous planning tool.
pub struct McpService {
    inner: Arc<ServiceInner>,
    accept: Mutex<Option<std::thread::JoinHandle<()>>>,
    done: Mutex<Option<mpsc::Receiver<Result<(), String>>>>,
}

impl McpService {
    /// Binds an ephemeral loopback listener with the frozen tool runner.
    pub fn try_new(registry: SnapshotRegistry) -> Result<Self, ServerError> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| invalid("mcp_listen"))?;
        Self::try_new_with(registry, Arc::new(FrozenTools), listener)
    }

    /// Serves on an already-bound listener with an injected tool runner.
    pub fn try_new_with(
        registry: SnapshotRegistry,
        tools: Arc<dyn PlanningTools>,
        listener: TcpListener,
    ) -> Result<Self, ServerError> {
        let contract = load_contract()?;
        let authority = listener
            .local_addr()
            .map_err(|_| invalid("mcp_listen"))?
            .to_string();
        let origin = format!("http://{authority}");
        let endpoint = format!("http://{authority}{MCP_ENDPOINT_PATH}");
        let (done_tx, done_rx) = mpsc::channel();
        let service = Self {
            inner: Arc::new(ServiceInner {
                registry,
                tools,
                contract,
                authority,
                origin,
                endpoint,
                closing: AtomicBool::new(false),
                done: done_tx,
                connections: Mutex::new(Vec::with_capacity(MAX_MCP_CONNECTIONS)),
                close_start: Mutex::new(false),
                diagnostic: Mutex::new(None),
            }),
            accept: Mutex::new(None),
            done: Mutex::new(None),
        };
        let inner = service.inner.clone();
        let handle = std::thread::Builder::new()
            .name("mornlea-mcp-accept".to_owned())
            .spawn(move || serve_loop(inner, listener))
            .map_err(|_| invalid("mcp_listen"))?;
        *service.accept.lock().unwrap() = Some(handle);
        *service.done.lock().unwrap() = Some(done_rx);
        Ok(service)
    }

    pub fn endpoint(&self) -> &str {
        &self.inner.endpoint
    }

    pub fn authority(&self) -> &str {
        &self.inner.authority
    }

    /// Best-effort off-tick compatibility cleanup with a finite budget.
    /// Use `close_until` when resource retirement must be proven or retried.
    pub fn close(&self) {
        let _ = self.close_until(Deadline::at(Instant::now() + Duration::from_secs(30)));
    }

    /// Freezes capabilities and admission, interrupts socket I/O, and retires
    /// only finished joins. Timeout retains synchronous tool ownership for
    /// same-service retry; a collected join diagnostic is returned once.
    pub fn close_until(&self, deadline: Deadline) -> Result<(), ServerError> {
        self.inner.closing.store(true, Ordering::SeqCst);
        loop {
            match self.inner.close_start.try_lock() {
                Ok(mut started) => {
                    if !*started {
                        self.inner.registry.close_until_shared(deadline)?;
                        *started = true;
                    }
                    break;
                }
                Err(std::sync::TryLockError::Poisoned(_)) => {
                    return Err(ServerError::Internal {
                        invariant: "mcp close start",
                    });
                }
                Err(std::sync::TryLockError::WouldBlock) => wait_close(deadline)?,
            }
        }
        {
            let connections = self.inner.connections.lock().unwrap();
            for owner in connections.iter() {
                let _ = owner.shutdown.shutdown(Shutdown::Both);
            }
        }
        loop {
            let connections_empty = self.inner.retire_connections();
            let accept_empty = {
                let mut accept = self.accept.lock().unwrap();
                if accept.as_ref().is_some_and(|join| join.is_finished())
                    && accept.take().unwrap().join().is_err()
                {
                    self.inner.record_diagnostic("mcp accept join");
                }
                accept.is_none()
            };
            if connections_empty && accept_empty {
                return self
                    .inner
                    .diagnostic
                    .lock()
                    .unwrap()
                    .take()
                    .map_or(Ok(()), Err);
            }
            wait_close(deadline)?;
        }
    }

    /// Waits for the serve loop to settle: `Some(Ok)` on clean close,
    /// `Some(Err)` on a serve failure that never touches the world, and
    /// `None` on timeout while still serving.
    pub fn wait_done(&self, timeout: Duration) -> Option<Result<(), String>> {
        let guard = self.done.lock().unwrap();
        guard.as_ref()?.recv_timeout(timeout).ok()
    }
}

fn wait_close(deadline: Deadline) -> Result<(), ServerError> {
    let now = Instant::now();
    if deadline.expired(now) {
        return Err(ServerError::Timeout {
            operation: Operation::Close,
        });
    }
    std::thread::sleep(Duration::from_millis(1).min(deadline.instant() - now));
    Ok(())
}

impl McpLifecycle for McpService {
    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        McpService::close_until(self, deadline)
    }
}

impl ServiceInner {
    fn record_diagnostic(&self, invariant: &'static str) {
        let mut diagnostic = self.diagnostic.lock().unwrap();
        if diagnostic.is_none() {
            *diagnostic = Some(ServerError::Internal { invariant });
        }
    }

    fn retire_connections(&self) -> bool {
        let mut owners = self.connections.lock().unwrap();
        self.retire_finished(&mut owners);
        owners.is_empty()
    }

    fn retire_finished(&self, owners: &mut Vec<ConnectionOwner>) {
        let mut index = 0;
        while index < owners.len() {
            if owners[index]
                .join
                .as_ref()
                .is_some_and(|join| join.is_finished())
            {
                if owners[index].join.take().unwrap().join().is_err() {
                    self.record_diagnostic("mcp connection join");
                }
                owners.swap_remove(index);
            } else {
                index += 1;
            }
        }
    }

    fn admit(self: &Arc<Self>, stream: TcpStream) {
        let mut owners = self.connections.lock().unwrap();
        self.retire_finished(&mut owners);
        if self.closing.load(Ordering::SeqCst) || owners.len() == MAX_MCP_CONNECTIONS {
            return;
        }
        let shutdown = match stream.try_clone() {
            Ok(shutdown) => shutdown,
            Err(_) => {
                self.record_diagnostic("mcp connection spawn");
                return;
            }
        };
        let inner = self.clone();
        match std::thread::Builder::new()
            .name("mornlea-mcp-connection".to_owned())
            .spawn(move || serve_connection(&inner, stream))
        {
            Ok(join) => owners.push(ConnectionOwner {
                shutdown,
                join: Some(join),
            }),
            Err(_) => self.record_diagnostic("mcp connection spawn"),
        }
    }
}
