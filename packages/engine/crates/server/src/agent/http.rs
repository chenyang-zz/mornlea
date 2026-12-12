//! Loopback Agent HTTP v1 client wire.
//!
//! The expected values are frozen by the HTTP v1 contract sources: the schema
//! and goldens under `packages/contracts/companion-agent/http-v1/` and
//! `packages/shared/companion/agent_client.go`. The wire is one request per
//! connection against a loopback IP literal: no DNS, no proxy, no redirect
//! follow, and no automatic retry; the fixed bearer credential is the only
//! authentication. Every byte ceiling is inclusive at the limit and refused
//! one byte past it, and a response is published only after the
//! closed-schema decode and the exact request echo binding both pass.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use domain::PlayerId;

pub use crate::agent::endpoint::AgentEndpoint;
use crate::agent::lease::{AgentWire, RpcCancellation};
use crate::contracts::{
    AGENT_CONTRACT_VERSION, AgentErrorCode, AgentPlan, AgentRequest, AgentRequestId, AgentResponse,
    BaseIdentity, CancelRequest, CancelResponse, ClientInstanceId, Clock, CommitRequest,
    CommitResponse, Deadline, DeleteRequest, DeleteResponse, DialogueEnvironment, DialogueFact,
    DialogueFailure, DialogueProgress, DialogueRequest, DialogueResponse, LEASE_EXPIRES_IN_MS,
    LeaseId, LeaseResponse, LeasedIdentity, MemoryProposal, MemoryState, NamespaceId, Operation,
    OperationId, PlanBlock, PlanRequest, PlanResponse, PlanStep, ReconcileRequest,
    ReconcileResponse, ServerError,
};

mod json_codec;
pub use json_codec::Json;
mod validation;
pub use validation::parse_canonical_uuid;
use validation::{
    invalid_schema, unavailable, uuid_text, valid_dialogue_line, valid_mcp_endpoint,
    valid_memory_text, valid_non_blank_text, valid_sha256, valid_text,
};
mod transport;
use transport::{RpcIo, read_http_response};
mod requests;
use requests::{hex_lower, identity_request_id};
pub use requests::{
    request_body, request_body_within_limit, request_json, response_body_within_limit, route_of,
};
mod schema;
pub use schema::schema_decode;
use schema::{canonical, field, object_keys, positive_u64, uuid_value};
mod identity;
use identity::{
    DIALOGUE_REQUEST_KEYS, decode_base_ref, decode_leased_companion, decode_leased_with,
    decode_nonterminal_fact, decode_plan_identity, decode_terminal_fact,
};
mod dialogue;
use dialogue::{decode_dialogue_request, decode_dialogue_response};
mod environment;
use environment::{
    PLAN_BLOCKS, decode_environment, decode_memory_state, decode_reconcile, position_integer,
};
mod planning;
use planning::decode_plan;
mod success;
pub use success::decode_success;
mod conversion;
use conversion::{typed_memory_state, typed_plan};
mod failures;
pub use failures::error_failure;
use failures::{plan_success_body_failure, stable_error_code};

/// Outbound JSON body ceiling (256 KiB), mirroring the Go client's
/// `AgentMaxRequestBodyBytes`.
pub const MAX_REQUEST_BODY_BYTES: usize = 262_144;
/// Inbound JSON body ceiling (64 KiB), mirroring `AgentMaxResponseBodyBytes`.
pub const MAX_RESPONSE_BODY_BYTES: usize = 65_536;
/// HTTP header ceiling (16 KiB) in both directions, mirroring
/// `AgentMaxHeaderBytes`.
pub const MAX_HEADER_BYTES: usize = 16_384;
/// Fixed wire user agent so the header budget cannot drift with a default.
pub const USER_AGENT: &str = "mornlea-companion-agent-http-v1";

/// Business RPC bound, mirroring the Go planner's default 30 s timeout.
pub const BUSINESS_RPC_TIMEOUT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// Endpoint and wire
// ---------------------------------------------------------------------------

/// The loopback HTTP client wire. One short-lived connection per RPC with
/// `Connection: close`; failures surface as typed errors instead of a second
/// attempt, so no business request is ever retried automatically.
pub struct AgentHttpWire {
    endpoint: AgentEndpoint,
    credential: String,
    clock: Arc<dyn Clock + Send + Sync>,
    closed: Arc<AtomicBool>,
}

impl AgentHttpWire {
    pub fn try_new(
        endpoint: &str,
        credential: &str,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Result<Self, ServerError> {
        if credential.is_empty() {
            return Err(ServerError::InvalidInput {
                field: "agent_credential",
            });
        }
        Ok(Self {
            endpoint: AgentEndpoint::parse(endpoint)?,
            credential: credential.to_owned(),
            clock,
            closed: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Builds the request head with the frozen header set and refuses heads
    /// over the header ceiling.
    fn request_head(&self, route: &str, body_len: usize) -> Result<String, ServerError> {
        let content_length = body_len.to_string();
        let headers = [
            ("Host", self.endpoint.host_header().to_owned()),
            ("Authorization", format!("Bearer {}", self.credential)),
            ("Content-Type", "application/json".to_owned()),
            ("Accept-Encoding", "identity".to_owned()),
            ("User-Agent", USER_AGENT.to_owned()),
            ("Connection", "close".to_owned()),
            ("Content-Length", content_length),
        ];
        let counted: usize = headers
            .iter()
            .map(|(name, value)| name.len() + value.len() + 4)
            .sum();
        if counted > MAX_HEADER_BYTES {
            return Err(unavailable());
        }
        let target = self.endpoint.request_target(route);
        let mut head = format!("POST {target} HTTP/1.1\r\n");
        for (name, value) in &headers {
            head.push_str(name);
            head.push_str(": ");
            head.push_str(value);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        Ok(head)
    }

    /// Remaining real time until the deadline, measured on this wire's clock.
    fn timeout_until(&self, deadline: Deadline) -> Result<Duration, ServerError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(unavailable());
        }
        deadline
            .instant()
            .checked_duration_since(self.clock.monotonic())
            .filter(|remaining| !remaining.is_zero())
            .ok_or(ServerError::Timeout {
                operation: Operation::AgentRpc,
            })
    }
}

impl AgentWire for AgentHttpWire {
    fn rpc_cancellable(
        &self,
        request: AgentRequest,
        deadline: Deadline,
        cancellation: &RpcCancellation,
    ) -> Result<AgentResponse, ServerError> {
        if cancellation.is_cancelled() || self.closed.load(Ordering::SeqCst) {
            return Err(unavailable());
        }
        let route = route_of(&request)?;
        let body = request_body(&request)?;
        let head = self.request_head(route, body.len())?;
        // A single loopback connect attempt uses the same short syscall
        // slice as response I/O, so retirement never waits a business timeout.
        let timeout = self.timeout_until(deadline)?.min(Duration::from_millis(20));
        let mut stream = TcpStream::connect_timeout(&self.endpoint.socket_address(), timeout)
            .map_err(|_| unavailable())?;
        let mut io = RpcIo {
            wire: self,
            stream: &mut stream,
            deadline,
            cancellation,
        };
        let mut outbound = head.into_bytes();
        outbound.extend_from_slice(&body);
        io.write_all(&outbound)?;
        let response = read_http_response(&mut io)?;
        let status = response.status;
        // A 3xx never redirects: the boundary forbids following, so a
        // redirect status is a wire failure.
        if (300..400).contains(&status) {
            return Err(unavailable());
        }
        // Exactly one Content-Type value, exactly application/json.
        let content_types: Vec<&str> = response
            .headers
            .iter()
            .filter(|(name, _)| name == "content-type")
            .map(|(_, value)| value.as_str())
            .collect();
        if content_types.len() != 1 || content_types[0] != "application/json" {
            return Err(unavailable());
        }
        if response
            .declared_content_length
            .is_some_and(|declared| declared > MAX_RESPONSE_BODY_BYTES)
        {
            return Err(plan_success_body_failure(route, status));
        }
        if response.body.len() > MAX_RESPONSE_BODY_BYTES {
            return Err(plan_success_body_failure(route, status));
        }
        if status == 200 {
            let decoded = decode_success(&request, &response.body)?;
            io.timeout()?;
            return Ok(decoded);
        }
        let expected = identity_request_id(&request);
        io.timeout()?;
        Err(error_failure(route, status, &expected, &response.body))
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}
