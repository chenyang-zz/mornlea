//! Runtime assembly for the companion plan loop.
//!
//! The loop owns no authority state and performs no model work itself:
//! the Agent host dispatches and polls off the tick, outcomes are settled
//! at the tick boundary, the core installs or finishes tasks through its
//! checked seams, and the task runner owns all movement. One drive is one
//! tick-boundary pass in the Go order: apply planner outcomes, expire and
//! run tasks (inside the runner drive), then dispatch new planning. The
//! dialogue and memory lanes keep their place in that order and are
//! driven for real: speech lines are published, idle dialogue is
//! dispatched through the Agent handle, and terminal memory reservations
//! submit and poll Commit requests on the same handle.

mod dialogue;

use std::collections::BTreeMap;

use mornlea_domain::{CompanionId, TaskFailure, TaskState};

use crate::agent::host::{
    DialogueAdmit, DialogueDispatch, InstallReject, PlanDispatch, PlanFailKind, PlanHost,
};
use crate::agent::memory::{CommitReservation, MemoryOwner};
use crate::contracts::{
    ActorKey, ActorLifecycle, AgentHandle, AgentRequest, AgentRequestId, BaseIdentity,
    ClientInstanceId, Clock, CommitRequest, DialogueFact, LeaseId, LeasedIdentity, NamespaceId,
    RunId, ServerError, SnapshotPort,
};
use crate::core::companion_chat::{CompanionChatIssuer, CompanionChatPhase};
use crate::core::companion_runner::TaskTimeoutMinutes;
use crate::runtime::companion_runner::{PendingCompanionPaths, drive_companion_runners};
use crate::state::AuthorityState;

/// Bare identities and service handles one drive borrows. The lease is a
/// plain frozen value read from the lease owner by the caller; identity
/// minting stays with the caller so the loop never reaches for entropy.
pub struct CompanionPlanningPorts<'a> {
    /// Agent business handle (dispatch and poll).
    pub agent: &'a mut dyn AgentHandle,
    /// Frozen-snapshot registry port.
    pub snapshots: &'a mut dyn SnapshotPort,
    /// Clock for deadlines; the loop reads no other time source.
    pub clock: &'a dyn Clock,
    /// Client instance presented on every Agent request.
    pub client: ClientInstanceId,
    /// Agent namespace from the durable companion aggregate.
    pub namespace: NamespaceId,
    /// Current lease and fence, if the lease owner holds one.
    pub lease: Option<(LeaseId, u64)>,
    /// Mints raw UUIDv4 bytes for request and run identities.
    pub mint_id: &'a mut dyn FnMut() -> Result<[u8; 16], ServerError>,
}

/// What one drive did, for the caller and for tests.
#[derive(Debug, Default, PartialEq)]
pub struct CompanionPlanningReport {
    /// Movement actions the task runner emitted this pass.
    pub actions: Vec<(CompanionId, crate::contracts::CompanionAction)>,
    /// Companions a new planning request was dispatched for.
    pub dispatched: Vec<CompanionId>,
    /// Companions whose plan was installed into the core this pass.
    pub installed: Vec<CompanionId>,
    /// Companions whose current task was finished as failed this pass.
    pub failed: Vec<(CompanionId, TaskFailure)>,
    /// First-action envelopes the Agent host produced at install and the
    /// loop deliberately did not submit: the task runner owns movement.
    pub ignored_first_actions: usize,
    /// Speech lines published from dialogue install this pass.
    pub dialogue_lines: usize,
    /// Idle (or other) dialogue requests actually submitted this pass.
    pub dialogues_dispatched: usize,
    /// Terminal memory reservations accepted this pass.
    pub memory_reserved: usize,
    /// Memory Commit requests submitted this pass.
    pub memory_commits_submitted: usize,
    /// Memory Commit polls that reached a terminal outcome this pass.
    pub memory_commits_settled: usize,
}

/// Agent plan deadline handed to the host: thirty seconds from the
/// caller's clock, mirroring the Go planner bridge default.
const PLAN_DEADLINE_MS: i64 = 30_000;

/// Finishes one companion's current task as failed through the core
/// seam, recording it in the report when the task was really finished.
fn finish_failed(
    state: &mut AuthorityState,
    report: &mut CompanionPlanningReport,
    companion: CompanionId,
    generation: u64,
    reason: TaskFailure,
) -> Result<(), ServerError> {
    if state.finish_companion_chat_task(companion, generation, TaskState::Failed(reason))? {
        report.failed.push((companion, reason));
    }
    Ok(())
}

/// One tracked in-flight dispatch: the core generation it belongs to and
/// the host attempt that names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TrackedDispatch {
    generation: u64,
    attempt: u64,
}

/// The companion plan loop: an Agent host plus the dispatches this loop
/// has in flight, held across tick boundaries, and the task timeout frozen
/// at startup that every install stamps.
pub struct CompanionPlanLoop {
    host: PlanHost,
    tracked: BTreeMap<CompanionId, TrackedDispatch>,
    task_timeout: TaskTimeoutMinutes,
    /// Last known chat issuer per companion (idle dialogue + speech).
    last_issuers: BTreeMap<CompanionId, CompanionChatIssuer>,
    /// Tick at which the next idle dialogue opportunity fires.
    idle_due_tick: BTreeMap<CompanionId, u64>,
    /// Terminal reservations awaiting Commit submit.
    memory_reservations: BTreeMap<CompanionId, CommitReservation>,
    /// In-flight memory Commit request ids.
    memory_commits: BTreeMap<CompanionId, AgentRequestId>,
    memory_issuers: BTreeMap<CompanionId, CompanionChatIssuer>,
    pub(super) personas: BTreeMap<CompanionId, String>,
    audiences: BTreeMap<CompanionId, dialogue::Audience>,
}

/// Go `pathfind.PathWindowHorizontalRadius` — idle audience uses the same
/// horizontal radius as the path window (16 blocks, XZ only).
const IDLE_DIALOGUE_DISTANCE_RADIUS: f32 = 16.0;

/// Go `withinIdleDialogueDistance`: dx²+dz² ≤ radius² (radius = path window).
fn within_idle_dialogue_distance(from: [f32; 3], to: [f32; 3]) -> bool {
    let dx = from[0] - to[0];
    let dz = from[2] - to[2];
    dx * dx + dz * dz <= IDLE_DIALOGUE_DISTANCE_RADIUS * IDLE_DIALOGUE_DISTANCE_RADIUS
}

fn idle_dialogue_audience(
    state: &AuthorityState,
    issuer: &CompanionChatIssuer,
    companion: mornlea_domain::CompanionId,
) -> bool {
    let actors = state.resident_actors();
    let Some(body) = actors.iter().find(|actor| {
        actor.key == ActorKey::Companion(companion) && actor.lifecycle == ActorLifecycle::Active
    }) else {
        return false;
    };
    let Some(player) = actors.iter().find(|actor| {
        let ActorKey::Player(session) = actor.key else {
            return false;
        };
        if actor.lifecycle != ActorLifecycle::Active {
            return false;
        }
        state
            .session(session)
            .is_some_and(|facts| facts.player_id == issuer.player_id)
    }) else {
        return false;
    };
    within_idle_dialogue_distance(body.motion.position().get(), player.motion.position().get())
}

impl CompanionPlanLoop {
    /// An empty loop with no in-flight planning. The timeout is taken
    /// once here and has no setter: every install of this loop's lifetime
    /// stamps the same startup value.
    pub fn new(task_timeout: TaskTimeoutMinutes) -> Self {
        Self {
            host: PlanHost::default(),
            tracked: BTreeMap::new(),
            task_timeout,
            last_issuers: BTreeMap::new(),
            idle_due_tick: BTreeMap::new(),
            memory_reservations: BTreeMap::new(),
            memory_commits: BTreeMap::new(),
            memory_issuers: BTreeMap::new(),
            personas: BTreeMap::new(),
            audiences: BTreeMap::new(),
        }
    }

    /// The startup-frozen task timeout this loop stamps on install.
    pub fn task_timeout(&self) -> TaskTimeoutMinutes {
        self.task_timeout
    }

    /// Transfers terminal Commit work to the configured shutdown memory
    /// owner, preserving a request identity that was already admitted.
    pub fn take_memory_handoff(
        &mut self,
    ) -> Result<Vec<(CommitReservation, Option<AgentRequestId>)>, ServerError> {
        if self
            .memory_commits
            .keys()
            .any(|companion| !self.memory_reservations.contains_key(companion))
        {
            return Err(ServerError::Internal {
                invariant: "memory commit without reservation",
            });
        }
        let entries = std::mem::take(&mut self.memory_reservations)
            .into_iter()
            .map(|(companion, reservation)| (reservation, self.memory_commits.remove(&companion)))
            .collect();
        Ok(entries)
    }

    /// The Agent host, for callers that drive dialogue or inspect gates.
    pub fn host(&self) -> &PlanHost {
        &self.host
    }

    /// The Agent host, mutably, for the dialogue lane's own dispatch.
    pub fn host_mut(&mut self) -> &mut PlanHost {
        &mut self.host
    }

    /// Whether this loop tracks a planning dispatch for the companion.
    pub fn planning_in_flight(&self, companion: CompanionId) -> bool {
        self.tracked.contains_key(&companion)
    }

    /// One tick-boundary pass. See the module docs for the order. An
    /// authority (settled-read) failure anywhere in the pass propagates
    /// unchanged as the outer error: it is never converted into a
    /// per-companion failure and no companion is dropped because of it.
    pub fn drive(
        &mut self,
        state: &mut AuthorityState,
        companions: &[CompanionId],
        pending_paths: &mut PendingCompanionPaths,
        ports: CompanionPlanningPorts<'_>,
    ) -> Result<CompanionPlanningReport, ServerError> {
        self.drive_with_memory(state, companions, pending_paths, ports, None)
    }

    pub(super) fn drive_with_memory(
        &mut self,
        state: &mut AuthorityState,
        companions: &[CompanionId],
        pending_paths: &mut PendingCompanionPaths,
        ports: CompanionPlanningPorts<'_>,
        mut memory: Option<&mut MemoryOwner>,
    ) -> Result<CompanionPlanningReport, ServerError> {
        // Settle memory before the planner drains the shared Agent handle.
        let mut report = CompanionPlanningReport::default();
        if let Some(memory) = memory.as_deref_mut() {
            let tick = memory.drive_authoritative_tick(state, ports.lease, &mut || {
                AgentRequestId::try_from_bytes((ports.mint_id)()?).map_err(|_| {
                    ServerError::Internal {
                        invariant: "memory reconcile request id",
                    }
                })
            })?;
            report.memory_commits_settled = tick.settled;
            report.memory_commits_submitted = tick.submitted;
            for confirmed in tick.fulfilled {
                if let Some(issuer) = self.memory_issuers.remove(&confirmed.companion) {
                    state.publish_companion_speech(
                        confirmed.companion,
                        &confirmed.line,
                        &issuer,
                    )?;
                    report.dialogue_lines += 1;
                }
            }
        } else {
            report.memory_commits_settled = self.poll_memory_commits(
                state,
                ports.agent,
                ports.client,
                ports.namespace,
                ports.lease,
            )?;
        }

        // Apply planner outcomes: poll once, then settle every outcome at
        // this tick boundary. Failures the host already classified finish
        // only their own companion's current task.
        self.host
            .drain_outcomes(ports.agent, ports.snapshots, ports.clock)?;
        for failure in self.host.take_failures() {
            let Some(tracked) = self.tracked.get(&failure.companion).copied() else {
                continue;
            };
            if tracked.attempt != failure.attempt {
                continue;
            }
            self.tracked.remove(&failure.companion);
            let reason = match failure.kind {
                PlanFailKind::InvalidPlan => TaskFailure::InvalidPlan,
                PlanFailKind::Unavailable => TaskFailure::PlannerUnavailable,
            };
            finish_failed(
                state,
                &mut report,
                failure.companion,
                tracked.generation,
                reason,
            )?;
        }

        // Install: rebuild each outcome companion's current world first.
        // A settled-read failure aborts the whole pass unchanged, before
        // any companion is installed, failed, or dropped.
        let mut worlds = std::collections::BTreeMap::new();
        for companion in self.host.outcome_companions() {
            if let Ok(world) = state.companion_current_world(companion)? {
                worlds.insert(companion, world);
            }
        }
        let lease_fence = ports.lease.map(|(_, fence)| fence).unwrap_or(0);
        let mut install_report = self
            .host
            .install_each(state.next_tick(), lease_fence, &worlds);
        install_report
            .reservations
            .retain(|entry| self.audience_current(state, entry.companion));
        install_report
            .lines
            .retain(|line| self.audience_current(state, line.companion));
        self.audiences
            .retain(|id, _| self.host.dialogue_inflight(*id));
        let (reserved, submitted) = if let Some(owner) = memory.as_deref_mut() {
            self.reserve_authoritative(
                owner,
                state,
                ports.lease,
                ports.mint_id,
                install_report.reservations,
            )?
        } else {
            self.accept_memory_reservations(
                ports.agent,
                ports.client,
                ports.namespace,
                ports.lease,
                ports.mint_id,
                install_report.reservations,
            )?
        };
        report.memory_reserved = reserved;
        report.memory_commits_submitted += submitted;
        report.dialogue_lines += self.publish_dialogue_lines(state, &install_report.lines)?;
        // The host's first-action envelopes are deliberately not
        // submitted: the task runner below owns all movement.
        report.ignored_first_actions = install_report.envelopes.len();
        for installed in self.host.take_installed() {
            let Some(tracked) = self.tracked.get(&installed.companion).copied() else {
                continue;
            };
            if tracked.attempt != installed.attempt {
                continue;
            }
            self.tracked.remove(&installed.companion);
            if state.install_companion_chat_plan_with_timeout(
                installed.companion,
                tracked.generation,
                installed.plan,
                self.task_timeout,
            )? {
                report.installed.push(installed.companion);
            }
        }
        for rejection in &install_report.rejected {
            let Some(tracked) = self.tracked.get(&rejection.companion).copied() else {
                continue;
            };
            if tracked.attempt != rejection.attempt {
                continue;
            }
            self.tracked.remove(&rejection.companion);
            match rejection.reason {
                InstallReject::WorldChanged => finish_failed(
                    state,
                    &mut report,
                    rejection.companion,
                    tracked.generation,
                    TaskFailure::WorldChanged,
                )?,
                InstallReject::InvalidPlan => finish_failed(
                    state,
                    &mut report,
                    rejection.companion,
                    tracked.generation,
                    TaskFailure::InvalidPlan,
                )?,
                InstallReject::TaskFull => finish_failed(
                    state,
                    &mut report,
                    rejection.companion,
                    tracked.generation,
                    TaskFailure::PlannerUnavailable,
                )?,
                InstallReject::StaleIdentities => {
                    // Identity mismatch: the gate is released and only
                    // this companion's task fails, so it can never wedge
                    // the way a silently discarded outcome would.
                    self.host
                        .clear_plan_gate(rejection.companion, rejection.attempt);
                    finish_failed(
                        state,
                        &mut report,
                        rejection.companion,
                        tracked.generation,
                        TaskFailure::PlannerUnavailable,
                    )?;
                }
            }
        }

        // Expire and run installed tasks; path outcomes from this pass
        // land no earlier than the next one.
        report.actions = drive_companion_runners(state, pending_paths)?;

        // Dispatch new planning. Chat promotion runs first at its place
        // in the order, so a task finished above can hand its slot to
        // the next FIFO command in this same pass. Idle dialogue follows
        // planning (Go dispatchIdleDialogues).
        state.prepare_companion_chat()?;
        for &companion in companions {
            if self.tracked.contains_key(&companion) || self.host.plan_inflight(companion) {
                continue;
            }
            let Some(view) = state.companion_chat_queue(companion) else {
                continue;
            };
            let Some(current) = view.current else {
                continue;
            };
            if current.phase != CompanionChatPhase::Queued {
                continue;
            }
            // An inactive body keeps the task queued for a later pass.
            let Some(taken) = state.take_companion_chat_planning(companion)? else {
                continue;
            };
            self.last_issuers.insert(companion, taken.issuer.clone());
            let generation = taken.generation;
            if self.host.dialogue_inflight(companion) {
                finish_failed(
                    state,
                    &mut report,
                    companion,
                    generation,
                    TaskFailure::PlannerUnavailable,
                )?;
                continue;
            }
            let snapshot = match state.companion_planning_snapshot(companion) {
                Ok(snapshot) => snapshot,
                Err(ServerError::InvalidInput { .. }) => {
                    finish_failed(
                        state,
                        &mut report,
                        companion,
                        generation,
                        TaskFailure::PlannerUnavailable,
                    )?;
                    continue;
                }
                Err(error) => return Err(error),
            };
            let Some((lease_id, lease_fence)) = ports.lease else {
                finish_failed(
                    state,
                    &mut report,
                    companion,
                    generation,
                    TaskFailure::PlannerUnavailable,
                )?;
                continue;
            };
            let identities = (|| {
                let request = AgentRequestId::try_from_bytes((ports.mint_id)()?).map_err(|_| {
                    ServerError::InvalidInput {
                        field: "request_id",
                    }
                })?;
                let run = RunId::try_from_bytes((ports.mint_id)()?)
                    .map_err(|_| ServerError::InvalidInput { field: "run_id" })?;
                Ok::<_, ServerError>((request, run))
            })();
            let (request_id, run_id) = match identities {
                Ok(identities) => identities,
                Err(_) => {
                    finish_failed(
                        state,
                        &mut report,
                        companion,
                        generation,
                        TaskFailure::PlannerUnavailable,
                    )?;
                    continue;
                }
            };
            let dispatch = PlanDispatch {
                companion,
                generation,
                request_id,
                run_id,
                client: ports.client,
                namespace: ports.namespace,
                lease: lease_id,
                lease_fence,
                source_tick: snapshot.source_tick(),
                deadline_unix_ms: ports.clock.unix_ms().saturating_add(PLAN_DEADLINE_MS),
                snapshot,
            };
            match self
                .host
                .dispatch_plan(ports.agent, ports.snapshots, ports.clock, dispatch)
            {
                Ok(ticket) => {
                    self.tracked.insert(
                        companion,
                        TrackedDispatch {
                            generation,
                            attempt: ticket.attempt,
                        },
                    );
                    report.dispatched.push(companion);
                }
                Err(
                    ServerError::Capacity { .. }
                    | ServerError::InvalidInput { .. }
                    | ServerError::Agent { .. },
                ) => {
                    finish_failed(
                        state,
                        &mut report,
                        companion,
                        generation,
                        TaskFailure::PlannerUnavailable,
                    )?;
                }
                Err(error) => return Err(error),
            }
        }

        report.dialogues_dispatched =
            self.dispatch_dialogues(state, companions, ports, memory.as_deref())?;
        Ok(report)
    }

    /// Publishes install-report speech lines using the current or last issuer.
    fn publish_dialogue_lines(
        &self,
        state: &mut AuthorityState,
        lines: &[crate::agent::host::DialogueLine],
    ) -> Result<usize, ServerError> {
        let mut published = 0usize;
        for line in lines {
            let issuer = state
                .companion_chat_queue(line.companion)
                .and_then(|view| view.current.map(|task| task.issuer))
                .or_else(|| self.last_issuers.get(&line.companion).cloned());
            let Some(issuer) = issuer else {
                continue;
            };
            state.publish_companion_speech(line.companion, &line.line, &issuer)?;
            published += 1;
        }
        Ok(published)
    }

    /// Accepts terminal reservations and submits Commit requests on `agent`.
    fn accept_memory_reservations(
        &mut self,
        agent: &mut dyn AgentHandle,
        client: ClientInstanceId,
        namespace: NamespaceId,
        lease: Option<(LeaseId, u64)>,
        mint_id: &mut dyn FnMut() -> Result<[u8; 16], ServerError>,
        reservations: Vec<CommitReservation>,
    ) -> Result<(usize, usize), ServerError> {
        let mut reserved = 0usize;
        for reservation in reservations {
            if self
                .memory_reservations
                .contains_key(&reservation.companion)
            {
                continue;
            }
            self.memory_reservations
                .insert(reservation.companion, reservation);
            reserved += 1;
        }
        let Some((lease_id, _)) = lease else {
            return Ok((reserved, 0));
        };
        let mut submitted = 0usize;
        let pending: Vec<CompanionId> = self
            .memory_reservations
            .keys()
            .copied()
            .filter(|id| !self.memory_commits.contains_key(id))
            .collect();
        for companion in pending {
            let Some(reservation) = self.memory_reservations.get(&companion) else {
                continue;
            };
            let request_id =
                AgentRequestId::try_from_bytes(mint_id()?).map_err(|_| ServerError::Internal {
                    invariant: "memory commit request id",
                })?;
            let request = CommitRequest {
                leased: LeasedIdentity {
                    base: BaseIdentity {
                        request_id,
                        client_instance_id: client,
                        namespace_id: namespace,
                    },
                    lease_id,
                },
                companion_id: companion,
                memory_epoch: reservation.memory_epoch,
                base_revision: reservation.base_revision,
                operation_id: reservation.operation,
                summary: reservation.summary.clone(),
            };
            agent.submit(AgentRequest::Commit(request))?;
            self.memory_commits.insert(companion, request_id);
            submitted += 1;
        }
        Ok((reserved, submitted))
    }

    /// Polls in-flight memory Commits; returns how many reached a terminal poll.
    fn poll_memory_commits(
        &mut self,
        state: &mut AuthorityState,
        agent: &mut dyn AgentHandle,
        client: ClientInstanceId,
        namespace: NamespaceId,
        lease: Option<(LeaseId, u64)>,
    ) -> Result<usize, ServerError> {
        let pending: Vec<(CompanionId, AgentRequestId)> = self
            .memory_commits
            .iter()
            .map(|(c, id)| (*c, *id))
            .collect();
        let mut settled = 0usize;
        for (companion, request_id) in pending {
            let poll = agent.poll(request_id);
            match poll {
                crate::contracts::AgentPoll::Pending => {}
                crate::contracts::AgentPoll::Completed(
                    crate::contracts::AgentResponse::Commit(response),
                ) => {
                    self.memory_commits.remove(&companion);
                    settled += 1;
                    let Some(reservation) = self.memory_reservations.get(&companion).cloned()
                    else {
                        return Err(ServerError::Internal {
                            invariant: "memory commit reservation",
                        });
                    };
                    let committed_revision = response.committed_revision.get();
                    let exact = response.leased.base.request_id == request_id
                        && response.leased.base.client_instance_id == client
                        && response.leased.base.namespace_id == namespace
                        && lease.is_some_and(|(lease_id, _)| response.leased.lease_id == lease_id)
                        && response.companion_id == companion
                        && response.memory_epoch == reservation.memory_epoch
                        && response.operation_id == reservation.operation
                        && reservation.base_revision.checked_add(1) == Some(committed_revision);
                    if exact {
                        state.replace_companion_memory(
                            companion,
                            reservation.memory_epoch,
                            reservation.base_revision,
                            committed_revision,
                            reservation.operation,
                            reservation.summary,
                        )?;
                        self.memory_reservations.remove(&companion);
                    }
                }
                crate::contracts::AgentPoll::Completed(_)
                | crate::contracts::AgentPoll::Failed(_) => {
                    self.memory_commits.remove(&companion);
                    settled += 1;
                }
            }
        }
        Ok(settled)
    }

    fn reserve_authoritative(
        &mut self,
        memory: &mut MemoryOwner,
        state: &AuthorityState,
        lease: Option<(LeaseId, u64)>,
        mint_id: &mut dyn FnMut() -> Result<[u8; 16], ServerError>,
        reservations: Vec<CommitReservation>,
    ) -> Result<(usize, usize), ServerError> {
        if reservations.is_empty() {
            return Ok((0, 0));
        }
        let mut accepted = Vec::new();
        for reservation in reservations {
            let companion = reservation.companion;
            if memory.reserve_authoritative(state, reservation)? {
                if let Some(issuer) = self.last_issuers.get(&companion) {
                    self.memory_issuers.insert(companion, issuer.clone());
                }
                accepted.push(companion);
            }
        }
        if lease.is_none() {
            return Ok((accepted.len(), 0));
        }
        let mut submitted = 0;
        for &companion in &accepted {
            let request_id =
                AgentRequestId::try_from_bytes(mint_id()?).map_err(|_| ServerError::Internal {
                    invariant: "memory commit request id",
                })?;
            submitted += usize::from(memory.submit_reserved(companion, request_id)?);
        }
        Ok((accepted.len(), submitted))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeMap as Map;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use mornlea_domain::{ChatBody, PlayerId, TaskState as DomainTaskState};
    use mornlea_storage::COMPANION_TASK_COMPLETED;

    use crate::agent::host::DialogueDispatch;
    use crate::contracts::{
        AgentPoll, AgentRequest, AgentRequestId, AgentResponse, DialogueEnvironment, DialogueFact,
        LeaseId as Lease, Operation, PlanResponse, PlanStep, RunId, SnapshotId,
        SnapshotRegistration,
    };
    use crate::core::state::companion_planning::tests::{
        FIXTURES, add_companion, admit_command, clear_companion_inventory, companion_actor,
        drift_online_player, motion, planning_fixture_with_runtime, stored_task,
    };

    /// The frozen timeout every loop in these tests is built with.
    pub(crate) fn timeout() -> TaskTimeoutMinutes {
        TaskTimeoutMinutes::try_new(7).unwrap()
    }

    pub(crate) fn uuid(tag: u8) -> [u8; 16] {
        let mut bytes = [0u8; 16];
        bytes[0] = tag;
        bytes[6] = 0x40;
        bytes[8] = 0x80;
        bytes
    }

    #[derive(Clone)]
    pub(crate) struct TestClock(Instant);
    impl Clock for TestClock {
        fn monotonic(&self) -> Instant {
            self.0
        }
        fn unix_ms(&self) -> i64 {
            1_800_000_000_000
        }
    }

    #[derive(Clone, Default)]
    pub(crate) struct FakeAgent {
        submitted: Arc<Mutex<Vec<AgentRequest>>>,
        terminals: Arc<Mutex<Map<AgentRequestId, AgentPoll>>>,
    }

    impl FakeAgent {
        pub(crate) fn plan_requests(&self) -> Vec<crate::contracts::PlanRequest> {
            self.submitted
                .lock()
                .unwrap()
                .iter()
                .filter_map(|request| match request {
                    AgentRequest::Plan(plan) => Some(plan.clone()),
                    _ => None,
                })
                .collect()
        }
        pub(crate) fn complete(
            &mut self,
            request: &crate::contracts::PlanRequest,
            plan: crate::contracts::AgentPlan,
        ) {
            self.terminals.lock().unwrap().insert(
                request.leased.base.request_id,
                AgentPoll::Completed(AgentResponse::Plan(PlanResponse {
                    leased: request.leased.clone(),
                    run_id: request.run_id,
                    companion_id: request.companion_id,
                    generation: request.generation,
                    snapshot_id: request.snapshot_id,
                    snapshot_digest: request.snapshot_digest,
                    plan,
                })),
            );
        }
        pub(crate) fn fail(&mut self, request: &crate::contracts::PlanRequest, error: ServerError) {
            self.terminals
                .lock()
                .unwrap()
                .insert(request.leased.base.request_id, AgentPoll::Failed(error));
        }
        pub(crate) fn dialogue_requests(&self) -> Vec<crate::contracts::DialogueRequest> {
            self.submitted
                .lock()
                .unwrap()
                .iter()
                .filter_map(|request| match request {
                    AgentRequest::Dialogue(d) => Some(d.clone()),
                    _ => None,
                })
                .collect()
        }
        pub(crate) fn commit_requests(&self) -> Vec<crate::contracts::CommitRequest> {
            self.submitted
                .lock()
                .unwrap()
                .iter()
                .filter_map(|request| match request {
                    AgentRequest::Commit(c) => Some(c.clone()),
                    _ => None,
                })
                .collect()
        }
        pub(crate) fn complete_dialogue(
            &mut self,
            request: &crate::contracts::DialogueRequest,
            line: &str,
            proposal: Option<crate::contracts::MemoryProposal>,
        ) {
            self.terminals.lock().unwrap().insert(
                request.leased.base.request_id,
                AgentPoll::Completed(AgentResponse::Dialogue(
                    crate::contracts::DialogueResponse {
                        leased: request.leased.clone(),
                        run_id: request.run_id,
                        companion_id: request.companion_id,
                        generation: request.generation,
                        memory_epoch: request.memory_epoch,
                        line: line.to_owned(),
                        memory_proposal: proposal,
                    },
                )),
            );
        }
        pub(crate) fn complete_commit(
            &mut self,
            request: &crate::contracts::CommitRequest,
            revision: u64,
        ) {
            self.terminals.lock().unwrap().insert(
                request.leased.base.request_id,
                AgentPoll::Completed(AgentResponse::Commit(crate::contracts::CommitResponse {
                    leased: request.leased.clone(),
                    companion_id: request.companion_id,
                    memory_epoch: request.memory_epoch,
                    operation_id: request.operation_id,
                    committed_revision: std::num::NonZeroU64::new(revision).unwrap(),
                })),
            );
        }
    }

    impl AgentHandle for FakeAgent {
        fn submit(&mut self, request: AgentRequest) -> Result<AgentRequestId, ServerError> {
            let id = match &request {
                AgentRequest::Plan(plan) => plan.leased.base.request_id,
                AgentRequest::Dialogue(d) => d.leased.base.request_id,
                AgentRequest::Commit(c) => c.leased.base.request_id,
                AgentRequest::Reconcile(
                    crate::contracts::ReconcileRequest::Active { leased, .. }
                    | crate::contracts::ReconcileRequest::Inactive { leased, .. },
                ) => leased.base.request_id,
                AgentRequest::Cancel(c) => c.leased.base.request_id,
                _ => {
                    return Err(ServerError::InvalidInput {
                        field: "fake_agent_request",
                    });
                }
            };
            self.submitted.lock().unwrap().push(request);
            Ok(id)
        }
        fn poll(&mut self, id: AgentRequestId) -> AgentPoll {
            self.terminals
                .lock()
                .unwrap()
                .get(&id)
                .cloned()
                .unwrap_or(AgentPoll::Pending)
        }
        fn cancel(
            &mut self,
            _id: AgentRequestId,
            _deadline: crate::contracts::Deadline,
        ) -> Result<(), ServerError> {
            Ok(())
        }
        fn freeze(&mut self, _clock: &dyn Clock) -> Option<crate::contracts::FrozenLease> {
            None
        }
        fn release(
            &mut self,
            _lease: &crate::contracts::FrozenLease,
            _deadline: crate::contracts::Deadline,
        ) -> Result<(), ServerError> {
            Ok(())
        }
        fn close(&mut self, _deadline: crate::contracts::Deadline) -> Result<(), ServerError> {
            Ok(())
        }
    }

    #[derive(Default)]
    pub(crate) struct FakeSnapshots {
        /// Source tick of every registered planning snapshot, in order.
        pub(crate) source_ticks: Vec<u64>,
    }
    impl SnapshotPort for FakeSnapshots {
        fn register(
            &mut self,
            _namespace: NamespaceId,
            _companion: CompanionId,
            _generation: u64,
            snapshot: crate::contracts::PlanningSnapshot,
            _deadline: crate::contracts::Deadline,
        ) -> Result<SnapshotRegistration, ServerError> {
            self.source_ticks.push(snapshot.source_tick());
            SnapshotRegistration::try_new(
                SnapshotId::try_from_bytes(uuid(90)).unwrap(),
                [3u8; 32],
                vec![0u8; 32],
                "http://127.0.0.1:1/mcp".to_owned(),
            )
        }
        fn complete(&mut self, _id: SnapshotId) -> Result<(), ServerError> {
            Ok(())
        }
        fn cancel(&mut self, _id: SnapshotId) -> Result<(), ServerError> {
            Ok(())
        }
        fn close(&mut self) -> Result<(), ServerError> {
            Ok(())
        }
    }

    pub(crate) struct Rig {
        memory: Option<MemoryOwner>,
        agent: FakeAgent,
        snapshots: FakeSnapshots,
        clock: TestClock,
        mint_tag: u8,
    }

    impl Rig {
        pub(crate) fn new() -> Self {
            Self {
                memory: None,
                agent: FakeAgent::default(),
                snapshots: FakeSnapshots::default(),
                clock: TestClock(Instant::now()),
                mint_tag: 100,
            }
        }

        /// Lends one ports value to `run`; minted identities keep
        /// advancing across calls so no two requests share an id.
        pub(crate) fn with_ports<R>(
            &mut self,
            run: impl FnOnce(CompanionPlanningPorts<'_>) -> R,
        ) -> R {
            self.with_memory_ports(|ports, _| run(ports))
        }

        fn with_memory_ports<R>(
            &mut self,
            run: impl FnOnce(CompanionPlanningPorts<'_>, Option<&mut MemoryOwner>) -> R,
        ) -> R {
            let tag = &mut self.mint_tag;
            let mut mint = || {
                *tag = tag.wrapping_add(1);
                Ok(uuid(*tag))
            };
            run(
                CompanionPlanningPorts {
                    agent: &mut self.agent,
                    snapshots: &mut self.snapshots,
                    clock: &self.clock,
                    client: crate::contracts::ClientInstanceId::try_from_bytes(uuid(2)).unwrap(),
                    namespace: NamespaceId::try_from_bytes(uuid(3)).unwrap(),
                    lease: Some((Lease::try_from_bytes(uuid(30)).unwrap(), 9)),
                    mint_id: &mut mint,
                },
                self.memory.as_mut(),
            )
        }

        /// The fake snapshot registry, to inspect registrations.
        pub(crate) fn snapshots(&self) -> &FakeSnapshots {
            &self.snapshots
        }

        /// The fake Agent, to answer or inspect requests.
        pub(crate) fn agent(&mut self) -> &mut FakeAgent {
            &mut self.agent
        }
    }

    fn drive(
        plan_loop: &mut CompanionPlanLoop,
        state: &mut AuthorityState,
        companions: &[CompanionId],
        pending: &mut PendingCompanionPaths,
        rig: &mut Rig,
    ) -> Result<CompanionPlanningReport, ServerError> {
        rig.with_memory_ports(|ports, memory| {
            plan_loop.drive_with_memory(state, companions, pending, ports, memory)
        })
    }

    pub(crate) fn queued_fixture() -> (
        crate::core::state::companion_planning::tests::PlanningFixture,
        CompanionId,
    ) {
        let fixture = planning_fixture_with_runtime(FIXTURES[2].1);
        let id = fixture.companion;
        (fixture, id)
    }

    pub(crate) fn go_home_plan() -> crate::contracts::AgentPlan {
        crate::contracts::AgentPlan::try_new(
            "go".to_owned(),
            vec![PlanStep::GoTo {
                x: -1,
                y: 315,
                z: -16,
            }],
        )
        .unwrap()
    }

    fn failed_facts(state: &mut AuthorityState) -> usize {
        state
            .take_decided_chat_facts()
            .iter()
            .filter(|fact| {
                matches!(
                    fact.body,
                    ChatBody::Task {
                        state: DomainTaskState::Failed(_),
                        ..
                    }
                )
            })
            .count()
    }

    #[test]
    fn plan_loop_dispatches_queued_task_once_and_holds_in_flight() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.dispatched, vec![id]);
        assert_eq!(rig.agent.plan_requests().len(), 1);
        assert!(plan_loop.planning_in_flight(id));
        // A second pass with the request still pending dispatches nothing.
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert!(report.dispatched.is_empty());
        assert_eq!(rig.agent.plan_requests().len(), 1);
        let view = fixture.authority.companion_chat_queue(id).unwrap();
        assert_eq!(
            view.current.unwrap().phase,
            crate::core::companion_chat::CompanionChatPhase::Planning
        );
    }

    #[test]
    fn plan_loop_inactive_companion_stays_queued() {
        let (mut fixture, id) = queued_fixture();
        companion_actor(&mut fixture.authority, id).lifecycle =
            crate::contracts::ActorLifecycle::Dead;
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert!(rig.agent.plan_requests().is_empty());
        let view = fixture.authority.companion_chat_queue(id).unwrap();
        assert_eq!(
            view.current.unwrap().phase,
            crate::core::companion_chat::CompanionChatPhase::Queued
        );
    }

    #[test]
    fn plan_loop_dialogue_in_flight_fails_planner_unavailable_same_drive() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        // Occupy the companion's dialogue gate directly through the host.
        let dispatch = DialogueDispatch {
            companion: id,
            generation: 1,
            memory_epoch: 0,
            request_id: AgentRequestId::try_from_bytes(uuid(41)).unwrap(),
            run_id: RunId::try_from_bytes(uuid(42)).unwrap(),
            client: crate::contracts::ClientInstanceId::try_from_bytes(uuid(2)).unwrap(),
            namespace: NamespaceId::try_from_bytes(uuid(3)).unwrap(),
            lease: Lease::try_from_bytes(uuid(30)).unwrap(),
            lease_fence: 9,
            persona: "calm".to_owned(),
            fact: DialogueFact::Idle,
            environment: DialogueEnvironment {
                exposed_blocks: vec![],
                heights: vec![],
            },
            terminal: false,
            deadline_unix_ms: 1_800_000_030_000,
        };
        plan_loop
            .host_mut()
            .dispatch_dialogue(&mut rig.agent, &rig.clock, dispatch)
            .unwrap();
        let mut pending = PendingCompanionPaths::new();
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::PlannerUnavailable)]);
        assert!(
            rig.agent.plan_requests().is_empty(),
            "no plan may be dispatched"
        );
        assert!(
            fixture
                .authority
                .companion_chat_queue(id)
                .unwrap()
                .current
                .is_none()
        );
    }

    #[test]
    fn plan_loop_capacity_full_fails_planner_unavailable_same_drive() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        // Fill every worker slot with dialogue for other companions.
        for tag in 0..4u8 {
            let other = CompanionId::try_from_bytes(uuid(50 + tag)).unwrap();
            let dispatch = DialogueDispatch {
                companion: other,
                generation: 1,
                memory_epoch: 0,
                request_id: AgentRequestId::try_from_bytes(uuid(60 + tag)).unwrap(),
                run_id: RunId::try_from_bytes(uuid(70 + tag)).unwrap(),
                client: crate::contracts::ClientInstanceId::try_from_bytes(uuid(2)).unwrap(),
                namespace: NamespaceId::try_from_bytes(uuid(3)).unwrap(),
                lease: Lease::try_from_bytes(uuid(30)).unwrap(),
                lease_fence: 9,
                persona: "calm".to_owned(),
                fact: DialogueFact::Idle,
                environment: DialogueEnvironment {
                    exposed_blocks: vec![],
                    heights: vec![],
                },
                terminal: false,
                deadline_unix_ms: 1_800_000_030_000,
            };
            plan_loop
                .host_mut()
                .dispatch_dialogue(&mut rig.agent, &rig.clock, dispatch)
                .unwrap();
        }
        let mut pending = PendingCompanionPaths::new();
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::PlannerUnavailable)]);
        assert!(rig.agent.plan_requests().is_empty());
    }

    #[test]
    fn plan_loop_snapshot_build_failure_fails_planner_unavailable() {
        let (mut fixture, id) = queued_fixture();
        companion_actor(&mut fixture.authority, id).motion = motion([2_147_483_632.0, 64.0, 0.0]);
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::PlannerUnavailable)]);
        assert!(
            fixture
                .authority
                .companion_chat_queue(id)
                .unwrap()
                .current
                .is_none()
        );
    }

    #[test]
    fn plan_loop_agent_timeout_fails_planner_unavailable() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        rig.agent.fail(
            &request,
            ServerError::Timeout {
                operation: Operation::AgentRpc,
            },
        );
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::PlannerUnavailable)]);
        assert!(
            fixture
                .authority
                .companion_chat_queue(id)
                .unwrap()
                .current
                .is_none()
        );
        assert_eq!(failed_facts(&mut fixture.authority), 1);
    }

    #[test]
    fn plan_loop_agent_malformed_fails_invalid_plan() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        rig.agent.fail(
            &request,
            ServerError::Agent {
                code: crate::contracts::AgentErrorCode::InvalidModelOutput,
                status: 422,
            },
        );
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::InvalidPlan)]);
        assert!(
            fixture
                .authority
                .companion_chat_queue(id)
                .unwrap()
                .current
                .is_none()
        );
    }

    #[test]
    fn plan_loop_installs_and_runner_completes_without_double_drive() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        rig.agent.complete(&request, go_home_plan());
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.installed, vec![id]);
        assert_eq!(
            report.ignored_first_actions, 1,
            "host first action must not drive movement"
        );
        // Deadline stamped at Running entry from the bare frozen minutes.
        let stored = stored_task(&fixture.authority, id);
        assert_eq!(
            stored.deadline_ticks,
            stored.start_tick + u64::from(timeout().get()) * 1200
        );
        assert_ne!(stored.start_tick, 0);
        // The runner issued its path search this pass; the outcome lands
        // no earlier than the next pass, which completes the go_to.
        // The path outcome lands on this pass and the runner starts
        // moving; the loop's caller owns the physics that would move
        // the body, so the test places the body on the goal cell the
        // movement aimed at, and the next pass completes the step.
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(
            report.actions.len(),
            1,
            "runner movement, not a host first action"
        );
        companion_actor(&mut fixture.authority, id).motion = motion([-0.5, 315.0, -15.5]);
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert!(
            fixture
                .authority
                .companion_chat_queue(id)
                .unwrap()
                .current
                .is_none(),
            "runner completes the task"
        );
        assert_eq!(
            stored_task(&fixture.authority, id).state,
            COMPANION_TASK_COMPLETED
        );
    }

    #[test]
    fn plan_loop_discards_start_when_the_task_has_moved_to_another_step() {
        let (mut fixture, id) = queued_fixture();
        let state = &mut fixture.authority;
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(&mut plan_loop, state, &[id], &mut pending, &mut rig).unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        let mut plan = go_home_plan();
        plan.steps.push(plan.steps[0].clone());
        rig.agent.complete(&request, plan);
        drive(&mut plan_loop, state, &[id], &mut pending, &mut rig).unwrap();
        let dialogue = rig.agent.dialogue_requests().pop().unwrap();
        assert_eq!(dialogue.fact_node, DialogueFact::Start);
        assert!(!dialogue.terminal);
        drive(&mut plan_loop, state, &[id], &mut pending, &mut rig).unwrap();
        companion_actor(state, id).motion = motion([-0.5, 315.0, -15.5]);
        drive(&mut plan_loop, state, &[id], &mut pending, &mut rig).unwrap();
        assert_eq!(stored_task(state, id).step_index, 1);
        rig.agent.complete_dialogue(&dialogue, "stale start", None);
        let report = drive(&mut plan_loop, state, &[id], &mut pending, &mut rig).unwrap();
        assert_eq!(report.dialogue_lines, 0);
        assert_eq!(rig.agent.dialogue_requests().len(), 1);
        assert!(
            state
                .take_decided_chat_facts()
                .iter()
                .all(|fact| !matches!(fact.body, ChatBody::Speech { .. }))
        );
    }

    #[test]
    fn plan_loop_follow_tail_install_keeps_deadline_exemption() {
        let (mut fixture, id) = queued_fixture();
        // A follow target from the frozen snapshot's online set.
        let snapshot = fixture.authority.companion_planning_snapshot(id).unwrap();
        let player = snapshot.online_players[0].player_id;
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        let plan = crate::contracts::AgentPlan::try_new(
            "follow".to_owned(),
            vec![PlanStep::Follow { player_id: player }],
        )
        .unwrap();
        rig.agent.complete(&request, plan);
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.installed, vec![id]);
        assert_eq!(
            stored_task(&fixture.authority, id).deadline_ticks,
            0,
            "follow tail stays exempt"
        );
    }

    #[test]
    fn plan_loop_world_changed_at_install_fails_only_that_companion_and_no_replan() {
        let (mut fixture, id) = queued_fixture();
        let other = CompanionId::try_from_bytes(uuid(21)).unwrap();
        add_companion(&mut fixture, other, "Milo", "go");
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        let both = [id, other];
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &both,
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(rig.agent.plan_requests().len(), 2);
        let failed_generation = rig.agent.plan_requests()[0].generation;
        // A second FIFO command waits behind the first companion's task.
        let issuer = fixture
            .authority
            .companion_chat_queue(id)
            .unwrap()
            .current
            .unwrap()
            .issuer
            .clone();
        admit_command(&mut fixture.authority, id, "again", issuer);
        for request in rig.agent.plan_requests() {
            rig.agent.complete(&request, go_home_plan());
        }
        // The first companion's body leaves before install: its current
        // world can no longer be rebuilt, a per-companion world change.
        companion_actor(&mut fixture.authority, id).lifecycle =
            crate::contracts::ActorLifecycle::Dead;
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &both,
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::WorldChanged)]);
        assert_eq!(
            report.installed,
            vec![other],
            "the other companion installs unaffected"
        );
        assert!(report.dispatched.is_empty(), "nothing re-planned this pass");
        assert_eq!(rig.agent.plan_requests().len(), 2);
        // The next FIFO command was promoted but its body is inactive, so
        // it stays queued, exactly as Go keeps an inactive body's task.
        let view = fixture.authority.companion_chat_queue(id).unwrap();
        assert_eq!(
            view.current.unwrap().phase,
            crate::core::companion_chat::CompanionChatPhase::Queued
        );
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &both,
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(rig.agent.plan_requests().len(), 2);
        // Once the body is active again only the NEXT command plans; the
        // failed generation is never dispatched again.
        companion_actor(&mut fixture.authority, id).lifecycle =
            crate::contracts::ActorLifecycle::Active;
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &both,
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.dispatched, vec![id]);
        let requests = rig.agent.plan_requests();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[2].companion_id, id);
        assert!(requests[2].generation > failed_generation);
        assert_eq!(
            requests
                .iter()
                .filter(
                    |request| request.companion_id == id && request.generation == failed_generation
                )
                .count(),
            1,
            "the failed command is never re-planned"
        );
    }

    #[test]
    fn plan_loop_next_fifo_task_dispatches_same_drive_after_install_failure() {
        // Go applies planner outcomes before dispatchPlanning in one tick
        // (companion_manager.go:432,439), and dispatchPlanning promotes the
        // freed FIFO head with BeginHead (:1045) and dispatches it in the
        // same pass. The failed command itself is never re-planned.
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let first = rig.agent.plan_requests()[0].clone();
        let issuer = fixture
            .authority
            .companion_chat_queue(id)
            .unwrap()
            .current
            .unwrap()
            .issuer
            .clone();
        admit_command(&mut fixture.authority, id, "again", issuer);
        // A follow target outside the frozen online set: rejected at
        // install, terminal for the current task only.
        let stranger = PlayerId::try_from_bytes(uuid(99)).unwrap();
        let plan = crate::contracts::AgentPlan::try_new(
            "follow".to_owned(),
            vec![PlanStep::Follow {
                player_id: stranger,
            }],
        )
        .unwrap();
        rig.agent.complete(&first, plan);
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::InvalidPlan)]);
        assert_eq!(report.dispatched, vec![id], "next FIFO head plans now");
        let requests = rig.agent.plan_requests();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].generation > first.generation);
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(rig.agent.plan_requests().len(), 2, "no re-plan");
    }

    fn place_plan(block: crate::contracts::PlanBlock) -> crate::contracts::AgentPlan {
        // Air above the companion's standing cell, inside a ready chunk.
        crate::contracts::AgentPlan::try_new(
            "place".to_owned(),
            vec![PlanStep::Place {
                x: -1,
                y: 316,
                z: -16,
                block,
            }],
        )
        .unwrap()
    }

    #[test]
    fn plan_loop_frozen_place_inventory_fails_invalid_plan() {
        // Go decode-time check (planner.go:282-284) against the frozen
        // snapshot is InvalidPlan (companion_agent.go:666-669 ->
        // companion_manager.go:605-606); the stored reason is visible.
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        // The fixture companion holds cobblestone, never stone.
        rig.agent
            .complete(&request, place_plan(crate::contracts::PlanBlock::Stone));
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::InvalidPlan)]);
        let stored = stored_task(&fixture.authority, id);
        assert_eq!(stored.state, mornlea_storage::COMPANION_TASK_FAILED);
        assert_eq!(
            stored.fail_reason,
            mornlea_storage::COMPANION_TASK_FAIL_INVALID_PLAN
        );
    }

    #[test]
    fn plan_loop_frozen_mine_not_mineable_fails_invalid_plan() {
        // Go decode-time check (planner.go:268-276) against the frozen
        // snapshot is InvalidPlan (companion_agent.go:666-669 ->
        // companion_manager.go:605-606); the stored reason is visible.
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        // Air above the standing cell: readable in the frozen projection
        // but never mineable; the current world is unchanged.
        let plan = crate::contracts::AgentPlan::try_new(
            "mine".to_owned(),
            vec![PlanStep::Mine {
                x: -1,
                y: 316,
                z: -16,
            }],
        )
        .unwrap();
        rig.agent.complete(&request, plan);
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::InvalidPlan)]);
        let stored = stored_task(&fixture.authority, id);
        assert_eq!(stored.state, mornlea_storage::COMPANION_TASK_FAILED);
        assert_eq!(
            stored.fail_reason,
            mornlea_storage::COMPANION_TASK_FAIL_INVALID_PLAN
        );
    }

    #[test]
    fn plan_loop_current_place_inventory_fails_world_changed() {
        // Go install-time revalidation against the current snapshot
        // (companion_manager.go:651-653) fails as WorldChanged (:586-588).
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        rig.agent.complete(
            &request,
            place_plan(crate::contracts::PlanBlock::Cobblestone),
        );
        // The held cobblestone leaves the companion after the freeze.
        clear_companion_inventory(&mut fixture.authority, id);
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::WorldChanged)]);
        let stored = stored_task(&fixture.authority, id);
        assert_eq!(
            stored.fail_reason,
            mornlea_storage::COMPANION_TASK_FAIL_WORLD_CHANGED
        );
    }

    #[test]
    fn plan_loop_outer_authority_error_propagates_unchanged_and_fails_nobody() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        rig.agent.complete(&request, go_home_plan());
        let failure = ServerError::Internal {
            invariant: "test_authority_failure",
        };
        fixture.authority.fail_tick(failure);
        let error = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap_err();
        assert_eq!(
            error, failure,
            "the settled-read error propagates unchanged"
        );
        // Nobody was failed or dropped: the task is still Planning.
        let view = fixture.authority.companion_chat_queue(id).unwrap();
        assert_eq!(
            view.current.unwrap().phase,
            crate::core::companion_chat::CompanionChatPhase::Planning
        );
        assert_eq!(failed_facts(&mut fixture.authority), 0);
    }

    #[test]
    fn plan_loop_outcome_for_replaced_task_discarded_silently() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        rig.agent.complete(&request, go_home_plan());
        // The task ends outside the loop before its outcome lands.
        let issuer = fixture
            .authority
            .companion_chat_queue(id)
            .unwrap()
            .current
            .unwrap()
            .issuer
            .clone();
        fixture
            .authority
            .finish_companion_chat_task(
                id,
                1,
                DomainTaskState::Failed(TaskFailure::PlannerUnavailable),
            )
            .unwrap();
        // The manual finish above emitted exactly one failed fact; this
        // call drains it, so anything counted afterwards is new.
        assert_eq!(failed_facts(&mut fixture.authority), 1);
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert!(report.installed.is_empty());
        assert_eq!(
            failed_facts(&mut fixture.authority),
            0,
            "the stale outcome adds no failure"
        );
        // The companion can still plan its next command: nothing wedged.
        admit_command(&mut fixture.authority, id, "again", issuer);
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(rig.agent.plan_requests().len(), 2);
    }

    #[test]
    fn plan_loop_identity_mismatch_clears_gate_and_fails_task() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        // Echo the plan under a different run identity than dispatched.
        let mut response = PlanResponse {
            leased: request.leased.clone(),
            run_id: RunId::try_from_bytes(uuid(77)).unwrap(),
            companion_id: request.companion_id,
            generation: request.generation,
            snapshot_id: request.snapshot_id,
            snapshot_digest: request.snapshot_digest,
            plan: go_home_plan(),
        };
        response.run_id = RunId::try_from_bytes(uuid(78)).unwrap();
        rig.agent.terminals.lock().unwrap().insert(
            request.leased.base.request_id,
            AgentPoll::Completed(AgentResponse::Plan(response)),
        );
        let issuer = fixture
            .authority
            .companion_chat_queue(id)
            .unwrap()
            .current
            .unwrap()
            .issuer
            .clone();
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::PlannerUnavailable)]);
        assert!(
            !plan_loop.host().plan_inflight(id),
            "the gate is cleared, never wedged"
        );
        assert!(!plan_loop.planning_in_flight(id));
        assert!(
            fixture
                .authority
                .companion_chat_queue(id)
                .unwrap()
                .current
                .is_none()
        );
        // And the next command can plan immediately.
        admit_command(&mut fixture.authority, id, "again", issuer);
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(rig.agent.plan_requests().len(), 2);
    }

    #[test]
    fn plan_loop_follow_target_drift_at_install_is_world_changed() {
        let (mut fixture, id) = queued_fixture();
        let snapshot = fixture.authority.companion_planning_snapshot(id).unwrap();
        let player: PlayerId = snapshot.online_players[0].player_id;
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let request = rig.agent.plan_requests()[0].clone();
        let plan = crate::contracts::AgentPlan::try_new(
            "follow".to_owned(),
            vec![PlanStep::Follow { player_id: player }],
        )
        .unwrap();
        rig.agent.complete(&request, plan);
        drift_online_player(&mut fixture.authority, player);
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.failed, vec![(id, TaskFailure::WorldChanged)]);
        assert!(
            fixture
                .authority
                .companion_chat_queue(id)
                .unwrap()
                .current
                .is_none()
        );
    }

    /// Dialogue lane: a completed Dialogue RPC is drained, installed, and
    /// published as ChatBody::Speech — real send + receive in the tick.
    #[test]
    fn plan_loop_dialogue_line_publishes_speech_after_agent_roundtrip() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        // Take planning so last_issuers is populated for speech publish.
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(rig.agent.plan_requests().len(), 1);

        let dispatch = DialogueDispatch {
            companion: id,
            generation: 1,
            memory_epoch: 0,
            request_id: AgentRequestId::try_from_bytes(uuid(71)).unwrap(),
            run_id: RunId::try_from_bytes(uuid(72)).unwrap(),
            client: crate::contracts::ClientInstanceId::try_from_bytes(uuid(2)).unwrap(),
            namespace: NamespaceId::try_from_bytes(uuid(3)).unwrap(),
            lease: Lease::try_from_bytes(uuid(30)).unwrap(),
            lease_fence: 9,
            persona: "calm".to_owned(),
            fact: DialogueFact::Start,
            environment: DialogueEnvironment {
                exposed_blocks: vec![],
                heights: vec![],
            },
            terminal: false,
            deadline_unix_ms: rig.clock.unix_ms() + 30_000,
        };
        plan_loop
            .host_mut()
            .dispatch_dialogue(&mut rig.agent, &rig.clock, dispatch)
            .unwrap();
        let dialogue = rig.agent.dialogue_requests().last().cloned().unwrap();
        rig.agent
            .complete_dialogue(&dialogue, "hello from lane", None);

        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.dialogue_lines, 1, "install must yield a speech line");
        let speech = fixture
            .authority
            .take_decided_chat_facts()
            .into_iter()
            .filter(|fact| matches!(fact.body, ChatBody::Speech { .. }))
            .count();
        assert_eq!(speech, 1, "speech fact must be published");
    }

    #[test]
    fn plan_loop_idle_dialogue_submits_after_arm() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        // Fail the plan so the companion becomes idle with last_issuers set.
        let plan = rig.agent.plan_requests()[0].clone();
        rig.agent.fail(
            &plan,
            ServerError::Agent {
                code: crate::contracts::AgentErrorCode::AgentUnavailable,
                status: 503,
            },
        );
        // Failing the plan clears the current task; idle arms on that same drive.
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.dialogues_dispatched, 0, "fail drive only arms idle");
        let now = fixture.authority.next_tick();
        let due = plan_loop.idle_due_tick[&id];
        assert!((1200..=2400).contains(&(due - now)));
        let early = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(early.dialogues_dispatched, 0);
        plan_loop.idle_due_tick.insert(id, now);
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.dialogues_dispatched, 1);
        let dialogues = rig.agent.dialogue_requests();
        assert_eq!(dialogues.len(), 1);
        assert_eq!(dialogues[0].fact_node, DialogueFact::Idle);

        let issuer = plan_loop.last_issuers[&id].clone();
        admit_command(&mut fixture.authority, id, "next", issuer);
        rig.agent
            .complete_dialogue(&dialogues[0], "stale idle", None);
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.dialogue_lines, 0);
        assert!(
            fixture
                .authority
                .take_decided_chat_facts()
                .iter()
                .all(|fact| !matches!(fact.body, ChatBody::Speech { .. }))
        );
    }

    /// Idle audience refuses when the online issuer is outside the path-window
    /// horizontal radius (Go withinIdleDialogueDistance).
    #[test]
    fn plan_loop_idle_dialogue_skips_when_issuer_out_of_range() {
        let (mut fixture, id) = queued_fixture();
        let issuer_id = fixture
            .authority
            .companion_chat_queue(id)
            .unwrap()
            .current
            .unwrap()
            .issuer
            .player_id;
        // Path window radius is 16; drift 5 cells per call — eight times → 40.
        for _ in 0..8 {
            crate::core::state::companion_planning::tests::drift_online_player(
                &mut fixture.authority,
                issuer_id,
            );
        }

        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        let plan = rig.agent.plan_requests()[0].clone();
        rig.agent.fail(
            &plan,
            ServerError::Agent {
                code: crate::contracts::AgentErrorCode::AgentUnavailable,
                status: 503,
            },
        );
        let _ = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        plan_loop
            .idle_due_tick
            .insert(id, fixture.authority.next_tick());
        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(
            report.dialogues_dispatched, 0,
            "out-of-range issuer must not get idle dialogue"
        );
        assert!(plan_loop.idle_due_tick[&id] > fixture.authority.next_tick());
        assert!(
            rig.agent.dialogue_requests().is_empty(),
            "no Dialogue RPC when audience is out of range"
        );
    }

    fn memory_fixture(
        memory: crate::contracts::MemoryState,
        retired_id: Option<mornlea_storage::PlayerId>,
    ) -> (
        AuthorityState,
        CompanionId,
        CompanionPlanLoop,
        PendingCompanionPaths,
        Rig,
    ) {
        let id = CompanionId::try_from_bytes(uuid(70)).unwrap();
        let stored_id = mornlea_storage::PlayerId::from_bytes(id.bytes());
        let (revision, operation, summary) = match memory {
            crate::contracts::MemoryState::Absent => (0, Default::default(), String::new()),
            crate::contracts::MemoryState::Present {
                revision,
                operation_id,
                summary,
            } => (
                revision.get(),
                mornlea_storage::PlayerId::from_bytes(operation_id.bytes()),
                summary,
            ),
        };
        let mut state = AuthorityState::try_new(
            crate::contracts::ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            42,
        )
        .unwrap();
        state.enable_source_player_restoration(1).unwrap();
        state.enable_live_chunks().unwrap();
        state.enable_actor_saves().unwrap();
        state.enable_player_persistence().unwrap();
        let mut stored = mornlea_storage::StoredCompanions {
            source_schema: 5,
            revision: 1,
            agent_namespace_id: mornlea_storage::PlayerId::from_bytes(uuid(3)),
            records: std::iter::once(stored_id)
                .chain(retired_id)
                .map(|id| mornlea_storage::CompanionBody {
                    id,
                    dimension: 0,
                    position: [8.5, 65.0, 8.5],
                    yaw: 0.0,
                    pitch: 0.0,
                    inventory: Default::default(),
                })
                .collect(),
            lifecycles: vec![mornlea_storage::StoredCompanionLifecycle {
                id: stored_id,
                active: true,
                memory_epoch: 1,
                memory_revision: revision,
                memory_operation_id: operation,
                summary,
                tombstone_operation_id: Default::default(),
            }],
            queues: Vec::new(),
        };
        if let Some(retired_id) = retired_id {
            stored
                .lifecycles
                .push(mornlea_storage::StoredCompanionLifecycle {
                    id: retired_id,
                    active: false,
                    memory_epoch: 2,
                    memory_revision: 0,
                    memory_operation_id: Default::default(),
                    summary: String::new(),
                    tombstone_operation_id: mornlea_storage::PlayerId::from_bytes(uuid(72)),
                });
        }
        state
            .enable_companion_persistence(
                &[(
                    id,
                    mornlea_domain::CompanionName::try_from_canonical("Nova".into()).unwrap(),
                )],
                stored,
            )
            .unwrap();
        let plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let client = ClientInstanceId::try_from_bytes(uuid(2)).unwrap();
        let namespace = NamespaceId::try_from_bytes(uuid(3)).unwrap();
        let lease = Lease::try_from_bytes(uuid(30)).unwrap();
        rig.memory = Some(MemoryOwner::new(
            Box::new(rig.agent.clone()),
            Arc::new(rig.clock.clone()),
            client,
            namespace,
            lease,
        ));
        (state, id, plan_loop, PendingCompanionPaths::new(), rig)
    }

    fn submit_terminal_memory() -> (
        AuthorityState,
        CompanionId,
        CompanionPlanLoop,
        PendingCompanionPaths,
        Rig,
        crate::contracts::CommitRequest,
    ) {
        let (mut state, id, mut plan_loop, mut pending, mut rig) =
            memory_fixture(crate::contracts::MemoryState::Absent, None);

        let (fixture, issuer_id) = queued_fixture();
        let issuer = fixture
            .authority
            .companion_chat_queue(issuer_id)
            .unwrap()
            .current
            .unwrap()
            .issuer;
        plan_loop.last_issuers.insert(id, issuer);
        let op = crate::contracts::OperationId::try_from_bytes(uuid(60)).unwrap();
        let dispatch = DialogueDispatch {
            companion: id,
            generation: 1,
            memory_epoch: 1,
            request_id: AgentRequestId::try_from_bytes(uuid(81)).unwrap(),
            run_id: RunId::try_from_bytes(uuid(82)).unwrap(),
            client: ClientInstanceId::try_from_bytes(uuid(2)).unwrap(),
            namespace: NamespaceId::try_from_bytes(uuid(3)).unwrap(),
            lease: Lease::try_from_bytes(uuid(30)).unwrap(),
            lease_fence: 9,
            persona: "calm".to_owned(),
            fact: DialogueFact::Terminal {
                failed: false,
                reason: crate::contracts::DialogueFailure::None,
            },
            environment: DialogueEnvironment {
                exposed_blocks: vec![],
                heights: vec![],
            },
            terminal: true,
            deadline_unix_ms: rig.clock.unix_ms() + 30_000,
        };
        plan_loop
            .host_mut()
            .dispatch_dialogue(&mut rig.agent, &rig.clock, dispatch)
            .unwrap();
        let dialogue = rig.agent.dialogue_requests().last().cloned().unwrap();
        rig.agent.complete_dialogue(
            &dialogue,
            "done.",
            Some(crate::contracts::MemoryProposal {
                operation_id: op,
                base_revision: 0,
                summary: "finished".to_owned(),
            }),
        );

        let report = drive(&mut plan_loop, &mut state, &[id], &mut pending, &mut rig).unwrap();
        assert_eq!(report.memory_reserved, 1);
        assert_eq!(report.memory_commits_submitted, 1);
        assert_eq!(rig.agent.commit_requests().len(), 1);
        let commit = rig.agent.commit_requests().pop().unwrap();
        assert_eq!(commit.operation_id, op);
        (state, id, plan_loop, pending, rig, commit)
    }

    #[test]
    fn plan_loop_memory_reconciles_persisted_mirror_per_lease_fence() {
        use std::num::NonZeroU64;

        use crate::contracts::{MemoryState, OperationId, ReconcileRequest, ReconcileResponse};

        let loaded = MemoryState::Present {
            revision: NonZeroU64::new(2).unwrap(),
            operation_id: OperationId::try_from_bytes(uuid(60)).unwrap(),
            summary: "Loaded summary".into(),
        };
        let newer = MemoryState::Present {
            revision: NonZeroU64::new(3).unwrap(),
            operation_id: OperationId::try_from_bytes(uuid(61)).unwrap(),
            summary: "Confirmed remote summary".into(),
        };
        let (mut state, id, mut plan_loop, mut pending, mut rig) = memory_fixture(
            loaded.clone(),
            Some(mornlea_storage::PlayerId::from_bytes(uuid(71))),
        );
        drive(&mut plan_loop, &mut state, &[id], &mut pending, &mut rig).unwrap();
        let requests = rig.agent.submitted.clone();
        let leased = {
            let submitted = requests.lock().unwrap();
            let [
                AgentRequest::Reconcile(ReconcileRequest::Active {
                    leased,
                    companion_id,
                    memory_epoch,
                    mirror,
                }),
                AgentRequest::Reconcile(ReconcileRequest::Inactive {
                    companion_id: retired,
                    memory_epoch: 2,
                    tombstone_operation_id,
                    ..
                }),
            ] = submitted.as_slice()
            else {
                panic!("expected active and inactive reconciliation");
            };
            assert_eq!(retired.bytes(), uuid(71));
            assert_eq!(tombstone_operation_id.bytes(), uuid(72));
            assert_eq!(*companion_id, id);
            assert_eq!(*memory_epoch, 1);
            assert_eq!(*mirror, loaded);
            leased.clone()
        };
        rig.agent.terminals.lock().unwrap().insert(
            leased.base.request_id,
            AgentPoll::Completed(AgentResponse::Reconcile(ReconcileResponse::Active {
                leased,
                companion_id: id,
                memory_epoch: 1,
                memory: newer.clone(),
            })),
        );
        drive(&mut plan_loop, &mut state, &[id], &mut pending, &mut rig).unwrap();
        let lifecycle = state.companion_memory_lifecycle(id).unwrap();
        assert_eq!(lifecycle.memory_revision, 3);
        assert_eq!(lifecycle.summary, "Confirmed remote summary");
        assert_eq!(requests.lock().unwrap().len(), 2);

        let next_lease = Lease::try_from_bytes(uuid(31)).unwrap();
        rig.with_memory_ports(|mut ports, memory| {
            ports.lease = Some((next_lease, 10));
            plan_loop.drive_with_memory(&mut state, &[id], &mut pending, ports, memory)
        })
        .unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 4);
        let AgentRequest::Reconcile(ReconcileRequest::Active { leased, mirror, .. }) = &requests[2]
        else {
            panic!("expected reconciliation after reacquiring the lease");
        };
        assert_eq!(leased.lease_id, next_lease);
        assert_eq!(*mirror, newer);
    }

    #[test]
    fn plan_loop_memory_commit_roundtrip_on_terminal_dialogue() {
        let (mut state, id, mut plan_loop, mut pending, mut rig, commit) = submit_terminal_memory();
        assert!(state.take_decided_chat_facts().is_empty());
        plan_loop.last_issuers.clear();
        rig.agent.complete_commit(&commit, 1);

        let report = drive(&mut plan_loop, &mut state, &[id], &mut pending, &mut rig).unwrap();
        assert_eq!(report.memory_commits_settled, 1);
        assert_eq!(report.dialogue_lines, 1);
        assert!(
            matches!(state.take_decided_chat_facts().as_slice(), [fact] if matches!(fact.body, ChatBody::Speech { .. }))
        );
        let lifecycle = state.companion_memory_lifecycle(id).unwrap();
        assert_eq!(lifecycle.memory_revision, 1);
        assert_eq!(
            lifecycle.memory_operation_id.to_bytes(),
            commit.operation_id.bytes()
        );
        assert_eq!(lifecycle.summary, "finished");
    }

    #[test]
    fn lost_commit_reconciles_and_retries_the_same_operation_on_the_live_lease() {
        use crate::contracts::{MemoryState, ReconcileRequest, ReconcileResponse};
        let (mut state, id, mut plan_loop, mut pending, mut rig, commit) = submit_terminal_memory();
        rig.agent.terminals.lock().unwrap().insert(
            commit.leased.base.request_id,
            AgentPoll::Failed(ServerError::Disconnected),
        );
        drive(&mut plan_loop, &mut state, &[id], &mut pending, &mut rig).unwrap();
        assert!(state.take_decided_chat_facts().is_empty());
        let leased = rig
            .agent
            .submitted
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|req| {
                if let AgentRequest::Reconcile(ReconcileRequest::Active { leased, .. }) = req {
                    Some(leased.clone())
                } else {
                    None
                }
            })
            .unwrap();
        rig.agent.terminals.lock().unwrap().insert(
            leased.base.request_id,
            AgentPoll::Completed(AgentResponse::Reconcile(ReconcileResponse::Active {
                leased,
                companion_id: id,
                memory_epoch: 1,
                memory: MemoryState::Absent,
            })),
        );
        let report = drive(&mut plan_loop, &mut state, &[id], &mut pending, &mut rig).unwrap();
        assert_eq!(report.memory_commits_submitted, 1);
        let retry = rig.agent.commit_requests().pop().unwrap();
        assert_ne!(retry.leased.base.request_id, commit.leased.base.request_id);
        assert_eq!(retry.operation_id, commit.operation_id);
        assert_eq!(retry.base_revision, commit.base_revision);
        assert_eq!(retry.summary, commit.summary);
        rig.agent.complete_commit(&retry, 1);
        for expected in [1, 0] {
            let report = drive(&mut plan_loop, &mut state, &[id], &mut pending, &mut rig).unwrap();
            assert_eq!(report.dialogue_lines, expected);
        }
    }

    #[test]
    fn plan_loop_memory_unconfirmed_commit_reconciles_before_shutdown_flush() {
        use crate::contracts::{
            Deadline, MemoryFinalizer, MemoryState, ReconcileRequest, ReconcileResponse,
        };

        let (mut state, id, mut plan_loop, mut pending, mut rig, commit) = submit_terminal_memory();
        rig.agent.complete_commit(&commit, 2);
        let report = drive(&mut plan_loop, &mut state, &[id], &mut pending, &mut rig).unwrap();
        assert_eq!(report.memory_commits_settled, 1);
        assert_eq!(
            state
                .companion_memory_lifecycle(id)
                .unwrap()
                .memory_revision,
            0
        );

        state.begin_close();
        let mut finalizer = rig.memory.as_mut().unwrap().authoritative_finalizer();
        let deadline =
            Deadline::after(rig.clock.monotonic(), std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(finalizer.pending().outstanding, 1);
        finalizer.begin_attempt(deadline).unwrap();
        assert_eq!(
            finalizer
                .drain_authority(&mut state, deadline)
                .unwrap()
                .outstanding,
            1
        );
        let (leased, memory_epoch) = match rig.agent.submitted.lock().unwrap().last().unwrap() {
            AgentRequest::Reconcile(ReconcileRequest::Active {
                leased,
                memory_epoch,
                ..
            }) => (leased.clone(), *memory_epoch),
            other => panic!("expected reconciliation, got {other:?}"),
        };
        rig.agent.terminals.lock().unwrap().insert(
            leased.base.request_id,
            AgentPoll::Completed(AgentResponse::Reconcile(ReconcileResponse::Active {
                leased,
                companion_id: id,
                memory_epoch,
                memory: MemoryState::Present {
                    revision: std::num::NonZeroU64::new(1).unwrap(),
                    operation_id: commit.operation_id,
                    summary: commit.summary,
                },
            })),
        );
        let settled = finalizer.drain_authority(&mut state, deadline).unwrap();
        assert_eq!(settled.completed, 1);
        assert_eq!(settled.outstanding, 0);
        assert_eq!(
            state.companion_memory_lifecycle(id).unwrap().summary,
            "finished"
        );
        assert_eq!(rig.agent.commit_requests().len(), 1);
    }

    #[test]
    fn mismatched_memory_commit_keeps_operation_for_retry() {
        let (mut fixture, id) = queued_fixture();
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut rig = Rig::new();
        let mut pending = PendingCompanionPaths::new();
        drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();

        let op = crate::contracts::OperationId::try_from_bytes(uuid(60)).unwrap();
        let dispatch = DialogueDispatch {
            companion: id,
            generation: 1,
            memory_epoch: 1,
            request_id: AgentRequestId::try_from_bytes(uuid(81)).unwrap(),
            run_id: RunId::try_from_bytes(uuid(82)).unwrap(),
            client: crate::contracts::ClientInstanceId::try_from_bytes(uuid(2)).unwrap(),
            namespace: NamespaceId::try_from_bytes(uuid(3)).unwrap(),
            lease: Lease::try_from_bytes(uuid(30)).unwrap(),
            lease_fence: 9,
            persona: "calm".to_owned(),
            fact: DialogueFact::Terminal {
                failed: false,
                reason: crate::contracts::DialogueFailure::None,
            },
            environment: DialogueEnvironment {
                exposed_blocks: vec![],
                heights: vec![],
            },
            terminal: true,
            deadline_unix_ms: rig.clock.unix_ms() + 30_000,
        };
        plan_loop
            .host_mut()
            .dispatch_dialogue(&mut rig.agent, &rig.clock, dispatch)
            .unwrap();
        let dialogue = rig.agent.dialogue_requests().last().cloned().unwrap();
        rig.agent.complete_dialogue(
            &dialogue,
            "done.",
            Some(crate::contracts::MemoryProposal {
                operation_id: op,
                base_revision: 0,
                summary: "finished".to_owned(),
            }),
        );

        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.memory_reserved, 1);
        assert_eq!(report.memory_commits_submitted, 1);
        assert_eq!(rig.agent.commit_requests().len(), 1);
        let commit = rig.agent.commit_requests()[0].clone();
        rig.agent.complete_commit(&commit, 2);

        let report = drive(
            &mut plan_loop,
            &mut fixture.authority,
            &[id],
            &mut pending,
            &mut rig,
        )
        .unwrap();
        assert_eq!(report.memory_commits_settled, 1);
        assert_eq!(report.memory_commits_submitted, 1);
        let retries = rig.agent.commit_requests();
        assert_eq!(retries.len(), 2);
        assert_ne!(
            retries[0].leased.base.request_id,
            retries[1].leased.base.request_id
        );
        assert_eq!(retries[0].operation_id, retries[1].operation_id);
        assert_eq!(retries[0].base_revision, retries[1].base_revision);
    }

    #[test]
    fn matching_commit_updates_the_live_mirror_before_shutdown() {
        let id = CompanionId::try_from_bytes(uuid(1)).unwrap();
        let name = mornlea_domain::CompanionName::try_from_canonical("Nova".into()).unwrap();
        let body = crate::core::anchor_body(id, 0, mornlea_domain::ChunkPos::new(0, 0));
        let (save, _) = mornlea_storage::merge_companions_v5(
            &Default::default(),
            &[body],
            Some(&mut || Ok::<_, ServerError>(mornlea_storage::PlayerId::from_bytes(uuid(3)))),
        )
        .unwrap();
        let limits =
            crate::contracts::ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap();
        let mut state = AuthorityState::try_new(limits, 42).unwrap();
        state.enable_source_player_restoration(1).unwrap();
        state.enable_live_chunks().unwrap();
        state.enable_actor_saves().unwrap();
        state.enable_player_persistence().unwrap();
        state
            .enable_companion_persistence(&[(id, name)], save)
            .unwrap();

        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let mut pending = PendingCompanionPaths::new();
        let mut rig = Rig::new();
        let op = crate::contracts::OperationId::try_from_bytes(uuid(60)).unwrap();
        let reservation =
            CommitReservation::try_new(id, 1, op, 0, "finished".into(), "done.".into()).unwrap();
        plan_loop.memory_reservations.insert(id, reservation);
        let first = drive(&mut plan_loop, &mut state, &[id], &mut pending, &mut rig).unwrap();
        assert_eq!(first.memory_commits_submitted, 1);
        let request = rig.agent.commit_requests().pop().unwrap();
        rig.agent.complete_commit(&request, 1);

        let next = drive(&mut plan_loop, &mut state, &[id], &mut pending, &mut rig).unwrap();
        assert_eq!(next.memory_commits_settled, 1);
        assert_eq!(next.memory_commits_submitted, 0);
        let current = state.companion_memory_lifecycle(id).unwrap();
        assert_eq!(current.memory_revision, 1);
        assert_eq!(current.memory_operation_id.to_bytes(), op.bytes());
        assert_eq!(current.summary, "finished");
        assert!(plan_loop.take_memory_handoff().unwrap().is_empty());
    }

    #[test]
    fn shutdown_handoff_preserves_reserved_operation_and_inflight_request() {
        let mut plan_loop = CompanionPlanLoop::new(timeout());
        let companion = CompanionId::try_from_bytes(uuid(7)).unwrap();
        let operation = crate::contracts::OperationId::try_from_bytes(uuid(8)).unwrap();
        let request_id = AgentRequestId::try_from_bytes(uuid(9)).unwrap();
        let reservation = CommitReservation::try_new(
            companion,
            1,
            operation,
            0,
            "settled summary".to_owned(),
            "settled line".to_owned(),
        )
        .unwrap();
        plan_loop
            .memory_reservations
            .insert(companion, reservation.clone());
        plan_loop.memory_commits.insert(companion, request_id);

        let handed_off = plan_loop.take_memory_handoff().unwrap();

        assert_eq!(handed_off, vec![(reservation, Some(request_id))]);
        assert!(plan_loop.memory_reservations.is_empty());
        assert!(plan_loop.memory_commits.is_empty());
    }
}
