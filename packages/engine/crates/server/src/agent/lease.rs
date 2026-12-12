//! Namespace lease provider over the Agent control wire.
//!
//! The frozen machine is `Absent -> AcquirePending -> Active{lease, fence,
//! expiry} -> HeartbeatPending or Frozen -> Closed`, mirroring the Go
//! `companionAgentLeaseController` in
//! `packages/server/server/companion_agent.go`. Two counters have distinct
//! jobs: a checked `control_revision` increments before every control RPC so
//! a late outcome can never install, and a `lease_fence` changes only on
//! acquire, so a successful heartbeat preserves the fencing identity business
//! plans are admitted under. TTL 15000 ms and heartbeat cadence 5000 ms are
//! frozen; each control RPC runs under `min(now + 5 s, expiry)`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::contracts::{
    AgentErrorCode, AgentHandle, AgentPoll, AgentRequest, AgentRequestId, AgentResponse,
    BaseIdentity, CancelRequest, ClientInstanceId, Clock, CommitRequest, Deadline, DeleteRequest,
    DialogueRequest, FrozenLease, LeaseId, LeasedIdentity, NamespaceId, Operation, PlanRequest,
    ReconcileRequest, Resource, ServerError,
};

mod identity;
use identity::{
    business_identity, control_echo_matches, eligible_business_lease, is_finalizer_request,
    mint_request_id, refresh_shared,
};
mod business;

/// Frozen heartbeat cadence in milliseconds.
pub const HEARTBEAT_EVERY_MS: u64 = 5_000;
/// Frozen lease TTL in milliseconds; the wire also pins it per response.
pub const LEASE_TTL: Duration = Duration::from_millis(crate::contracts::LEASE_EXPIRES_IN_MS);
/// Upper bound of one control RPC: `min(now + 5 s, lease expiry)`.
pub const CONTROL_RPC_TIMEOUT: Duration = Duration::from_secs(5);
/// Caller-owned release bound, mirroring the Go `companionAgentReleaseTimeout`.
pub const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

/// Transport seam behind the lease controller and business workers. Methods
/// take `&self` with interior mutability so concurrent RPCs stay independent,
/// like Go's per-call goroutines over one shared client.
pub trait AgentWire: Send + Sync {
    fn rpc(&self, request: AgentRequest, deadline: Deadline) -> Result<AgentResponse, ServerError> {
        self.rpc_cancellable(request, deadline, &RpcCancellation::default())
    }
    fn rpc_cancellable(
        &self,
        request: AgentRequest,
        deadline: Deadline,
        cancellation: &RpcCancellation,
    ) -> Result<AgentResponse, ServerError>;
    fn close(&self);
}

/// One request's retirement signal. Clones share a one-way flag; cancelling
/// an owner must not close the shared wire or another request's connection.
#[derive(Clone, Default)]
pub struct RpcCancellation(Arc<AtomicBool>);

impl RpcCancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Control machine phase. `AcquirePending` and `HeartbeatPending` are the
/// in-flight windows between a control round starting and its outcome
/// settling; a frozen or closed machine discards every late outcome.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlPhase {
    Absent,
    AcquirePending,
    HeartbeatPending,
    Active,
    Frozen,
    Closed,
}

/// Immutable identity this controller acquires and heartbeats for.
#[derive(Clone, Copy, Debug)]
pub struct LeaseConfig {
    pub client_instance_id: ClientInstanceId,
    pub namespace_id: NamespaceId,
}

/// One admitted control round. `revision` is the `control_revision` value the
/// round consumed; settling an outcome against any other revision discards it.
#[derive(Clone, Debug)]
pub struct ControlRound {
    pub revision: u64,
    pub request: AgentRequest,
    pub deadline: Deadline,
}

struct ActiveLease {
    id: LeaseId,
    fence: u64,
    expires_at: Instant,
}

struct InflightControl {
    revision: u64,
}

enum BusinessState {
    Pending,
    Done(AgentPoll),
}

// Admission installs the join before releasing the core lock. Terminal results
// retain this ownership and capacity until their consumer explicitly retires them.
struct BusinessSlot {
    cancel: RpcCancellation,
    state: Arc<Mutex<BusinessState>>,
    join: Option<JoinHandle<()>>,
}

struct WorkerHandle {
    cancel: RpcCancellation,
    join: Option<JoinHandle<()>>,
}

struct Core {
    phase: ControlPhase,
    active: Option<ActiveLease>,
    control_revision: u64,
    fence_counter: u64,
    inflight: Option<InflightControl>,
    frozen: Option<FrozenLease>,
    released: bool,
    closed: bool,
    close_started: bool,
    business: HashMap<AgentRequestId, BusinessSlot>,
    worker: Option<WorkerHandle>,
}

struct Shared {
    config: LeaseConfig,
    core: Mutex<Core>,
    wire: Arc<dyn AgentWire>,
    clock: Arc<dyn Clock + Send + Sync>,
    next_id: AtomicU64,
    seed: u64,
}

fn unavailable() -> ServerError {
    ServerError::Agent {
        code: AgentErrorCode::AgentUnavailable,
        status: AgentErrorCode::AgentUnavailable.status(),
    }
}

/// The lease controller implementing the frozen `AgentHandle` port. The
/// control machine is driven by `refresh` (the spawned worker's loop body) or
/// by the explicit `start_control_round`/`settle_control` pair, which lets a
/// host drive control RPCs from its own scheduler and keeps the machine
/// deterministic under a test clock.
/// Clones share the same lease, capacity, worker joins and close boundary.
#[derive(Clone)]
pub struct LeaseController {
    shared: Arc<Shared>,
}

impl LeaseController {
    pub fn try_new(
        config: LeaseConfig,
        wire: Arc<dyn AgentWire>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Result<Self, ServerError> {
        let seed = (clock.unix_ms() as u64).rotate_left(17)
            ^ (Arc::as_ptr(&wire) as *const u8 as usize as u64);
        Ok(Self {
            shared: Arc::new(Shared {
                config,
                core: Mutex::new(Core {
                    phase: ControlPhase::Absent,
                    active: None,
                    control_revision: 0,
                    fence_counter: 0,
                    inflight: None,
                    frozen: None,
                    released: false,
                    closed: false,
                    close_started: false,
                    business: HashMap::new(),
                    worker: None,
                }),
                wire,
                clock,
                next_id: AtomicU64::new(0),
                seed,
            }),
        })
    }

    /// Spawns the pacing control worker: an immediate refresh, then one
    /// refresh per heartbeat interval measured on the controller clock.
    /// Freeze signals cancellation while retaining the join; close reaps it.
    pub fn spawn_control_worker(&self) -> Result<(), ServerError> {
        let mut core = self.shared.core.lock().unwrap();
        if core.closed || matches!(core.phase, ControlPhase::Frozen | ControlPhase::Closed) {
            return Err(unavailable());
        }
        if core.worker.is_some() {
            return Ok(());
        }
        let cancel = RpcCancellation::default();
        let shared = self.shared.clone();
        let worker_cancel = cancel.clone();
        // Install actual producer ownership before it can acquire the core lock.
        let join = std::thread::Builder::new()
            .spawn(move || {
                loop {
                    if worker_cancel.is_cancelled() {
                        return;
                    }
                    refresh_shared(&shared, &worker_cancel);
                    if worker_cancel.is_cancelled()
                        || matches!(
                            shared.core.lock().unwrap().phase,
                            ControlPhase::Frozen | ControlPhase::Closed
                        )
                    {
                        return;
                    }
                    let due = shared
                        .clock
                        .monotonic()
                        .checked_add(Duration::from_millis(HEARTBEAT_EVERY_MS));
                    let Some(due) = due else { return };
                    while shared.clock.monotonic() < due {
                        if worker_cancel.is_cancelled() {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            })
            .map_err(|_| unavailable())?;
        core.worker = Some(WorkerHandle {
            cancel,
            join: Some(join),
        });
        Ok(())
    }

    /// One synchronous control cycle: start a round, send it on the wire
    /// under the computed deadline, and settle the outcome. This is exactly
    /// the spawned worker's loop body.
    pub fn refresh(&self) {
        refresh_shared(&self.shared, &RpcCancellation::default());
    }

    /// Starts one control round: bumps `control_revision`, computes the
    /// `min(now + 5 s, expiry)` deadline, chooses acquire or heartbeat from
    /// the live lease, and parks the machine in the matching pending phase.
    /// Returns `None` on a closed or frozen machine, or when no deadline can
    /// be built because the current lease already expired (which clears it,
    /// so the next round reacquires).
    pub fn start_control_round(&self) -> Option<ControlRound> {
        let mut core = self.shared.core.lock().unwrap();
        if core.closed || core.phase == ControlPhase::Frozen || core.phase == ControlPhase::Closed {
            return None;
        }
        let now = self.shared.clock.monotonic();
        let revision = match core.control_revision.checked_add(1) {
            Some(revision) => revision,
            None => {
                core.closed = true;
                core.phase = ControlPhase::Closed;
                return None;
            }
        };
        core.control_revision = revision;
        let timeout = now.checked_add(CONTROL_RPC_TIMEOUT)?;
        if core
            .active
            .as_ref()
            .is_some_and(|active| active.expires_at <= now)
        {
            // The lease lapsed between refreshes: drop it here so this
            // round reacquires instead of heartbeating a dead identity.
            core.active = None;
        }
        let deadline = match &core.active {
            Some(active) if active.expires_at < timeout => Deadline::at(active.expires_at),
            _ => Deadline::at(timeout),
        };
        let active_id = core.active.as_ref().map(|active| active.id);
        let request = match active_id {
            None => {
                core.phase = ControlPhase::AcquirePending;
                AgentRequest::Acquire(BaseIdentity {
                    request_id: mint_request_id(&self.shared),
                    client_instance_id: self.shared.config.client_instance_id,
                    namespace_id: self.shared.config.namespace_id,
                })
            }
            Some(lease_id) => {
                core.phase = ControlPhase::HeartbeatPending;
                AgentRequest::Heartbeat(LeasedIdentity {
                    base: BaseIdentity {
                        request_id: mint_request_id(&self.shared),
                        client_instance_id: self.shared.config.client_instance_id,
                        namespace_id: self.shared.config.namespace_id,
                    },
                    lease_id,
                })
            }
        };
        core.inflight = Some(InflightControl { revision });
        Some(ControlRound {
            revision,
            request,
            deadline,
        })
    }

    /// Settles one control outcome. Only a matching-revision outcome that
    /// arrives before its deadline and echoes the exact round identity can
    /// install; everything else clears the active lease so the next round
    /// reacquires, and a late success never revives a cleared fence.
    pub fn settle_control(&self, round: ControlRound, outcome: Result<AgentResponse, ServerError>) {
        let mut core = self.shared.core.lock().unwrap();
        let matches = core
            .inflight
            .as_ref()
            .map(|inflight| inflight.revision == round.revision)
            .unwrap_or(false)
            && core.control_revision == round.revision;
        if !matches {
            // Late outcome from a superseded or fenced-off round.
            return;
        }
        core.inflight = None;
        if core.closed {
            return;
        }
        let expired = self.shared.clock.monotonic() >= round.deadline.instant();
        let response = outcome
            .ok()
            .filter(|response| control_echo_matches(&round.request, response));
        let (Some(response), false) = (response, expired) else {
            core.active = None;
            core.phase = ControlPhase::Absent;
            return;
        };
        let now = self.shared.clock.monotonic();
        match (&round.request, response) {
            (AgentRequest::Acquire(_), AgentResponse::Acquire(lease)) => {
                let fence = core.fence_counter.wrapping_add(1);
                core.fence_counter = fence;
                core.active = Some(ActiveLease {
                    id: lease.leased.lease_id,
                    fence,
                    expires_at: now + LEASE_TTL,
                });
                core.phase = ControlPhase::Active;
            }
            (AgentRequest::Heartbeat(leased), AgentResponse::Heartbeat(_)) => {
                // A successful heartbeat preserves the lease fence.
                let fence = core.active.as_ref().map(|active| active.fence);
                let Some(fence) = fence else {
                    core.active = None;
                    core.phase = ControlPhase::Absent;
                    return;
                };
                core.active = Some(ActiveLease {
                    id: leased.lease_id,
                    fence,
                    expires_at: now + LEASE_TTL,
                });
                core.phase = ControlPhase::Active;
            }
            _ => {
                core.active = None;
                core.phase = ControlPhase::Absent;
            }
        }
    }

    /// The live machine phase.
    pub fn control_phase(&self) -> ControlPhase {
        self.shared.core.lock().unwrap().phase
    }

    /// The current unexpired lease identity and its fence, if any.
    pub fn current_lease(&self) -> Option<(LeaseId, u64)> {
        let core = self.shared.core.lock().unwrap();
        eligible_business_lease(&core, false, self.shared.clock.monotonic())
    }

    /// Requests remain charged until the consumer retires their owned outcome.
    pub fn retained_requests(&self) -> usize {
        self.shared.core.lock().unwrap().business.len()
    }

    /// Counts unfinished business producers, excluding retained terminal outcomes.
    pub fn pending_business_workers(&self) -> usize {
        self.shared
            .core
            .lock()
            .unwrap()
            .business
            .values()
            .filter(|slot| slot.join.as_ref().is_some_and(|join| !join.is_finished()))
            .count()
    }

    /// Control ownership remains retained until close reaps its producer.
    pub fn retained_control_workers(&self) -> usize {
        usize::from(self.shared.core.lock().unwrap().worker.is_some())
    }

    /// Reports whether the retained control producer has finished.
    pub fn pending_control_worker(&self) -> bool {
        self.shared
            .core
            .lock()
            .unwrap()
            .worker
            .as_ref()
            .is_some_and(|worker| worker.join.as_ref().is_some_and(|join| !join.is_finished()))
    }

    fn mint_request_id(&self) -> AgentRequestId {
        mint_request_id(&self.shared)
    }
}
