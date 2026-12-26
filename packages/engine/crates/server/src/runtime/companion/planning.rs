//! Tick-boundary companion planning, dialogue, and memory loop.

use std::collections::BTreeMap;

use domain::{CompanionId, TaskFailure, TaskState};

use crate::agent::host::{
    DialogueAdmit, DialogueDispatch, InstallReject, PlanDispatch, PlanFailKind, PlanHost,
};
use crate::agent::memory::CommitReservation;
use crate::contracts::{
    ActorKey, ActorLifecycle, AgentHandle, AgentRequest, AgentRequestId, BaseIdentity,
    ClientInstanceId, Clock, CommitRequest, DialogueEnvironment, DialogueFact, LeaseId,
    LeasedIdentity, NamespaceId, RunId, ServerError, SnapshotPort,
};
use crate::core::companion_chat::{CompanionChatIssuer, CompanionChatPhase};
use crate::core::companion_runner::TaskTimeoutMinutes;
use crate::runtime::companion_runner::{PendingCompanionPaths, drive_companion_runners};
use crate::state::AuthorityState;

/// Borrowed service handles and caller-minted identity source for one planning pass.
pub struct CompanionPlanningPorts<'a> {
    pub agent: &'a mut dyn AgentHandle,
    pub snapshots: &'a mut dyn SnapshotPort,
    pub clock: &'a dyn Clock,
    pub client: ClientInstanceId,
    pub namespace: NamespaceId,
    pub lease: Option<(LeaseId, u64)>,
    /// Mints raw UUIDv4 bytes for request and run identities.
    pub mint_id: &'a mut dyn FnMut() -> Result<[u8; 16], ServerError>,
}

#[derive(Debug, Default, PartialEq)]
pub struct CompanionPlanningReport {
    pub actions: Vec<(CompanionId, crate::contracts::CompanionAction)>,
    pub dispatched: Vec<CompanionId>,
    pub installed: Vec<CompanionId>,
    pub failed: Vec<(CompanionId, TaskFailure)>,
    pub ignored_first_actions: usize,
    pub dialogue_lines: usize,
    pub dialogues_dispatched: usize,
    pub memory_reserved: usize,
    pub memory_commits_submitted: usize,
    pub memory_commits_settled: usize,
}

const PLAN_DEADLINE_MS: i64 = 30_000;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TrackedDispatch {
    generation: u64,
    attempt: u64,
}

/// Holds in-flight companion planning, dialogue, and memory state across tick boundaries.
pub struct CompanionPlanLoop {
    host: PlanHost,
    tracked: BTreeMap<CompanionId, TrackedDispatch>,
    task_timeout: TaskTimeoutMinutes,
    last_issuers: BTreeMap<CompanionId, CompanionChatIssuer>,
    idle_due_tick: BTreeMap<CompanionId, u64>,
    memory_reservations: BTreeMap<CompanionId, CommitReservation>,
    memory_commits: BTreeMap<CompanionId, AgentRequestId>,
}

const IDLE_DIALOGUE_DISTANCE_RADIUS: f32 = 16.0;

fn within_idle_dialogue_distance(from: [f32; 3], to: [f32; 3]) -> bool {
    let dx = from[0] - to[0];
    let dz = from[2] - to[2];
    dx * dx + dz * dz <= IDLE_DIALOGUE_DISTANCE_RADIUS * IDLE_DIALOGUE_DISTANCE_RADIUS
}

fn idle_dialogue_audience(
    state: &AuthorityState,
    issuer: &CompanionChatIssuer,
    companion: domain::CompanionId,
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
    pub fn new(task_timeout: TaskTimeoutMinutes) -> Self {
        Self {
            host: PlanHost::default(),
            tracked: BTreeMap::new(),
            task_timeout,
            last_issuers: BTreeMap::new(),
            idle_due_tick: BTreeMap::new(),
            memory_reservations: BTreeMap::new(),
            memory_commits: BTreeMap::new(),
        }
    }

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

    pub fn host(&self) -> &PlanHost {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut PlanHost {
        &mut self.host
    }

    pub fn planning_in_flight(&self, companion: CompanionId) -> bool {
        self.tracked.contains_key(&companion)
    }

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

    fn dispatch_idle_dialogues(
        &mut self,
        state: &mut AuthorityState,
        companions: &[CompanionId],
        ports: CompanionPlanningPorts<'_>,
    ) -> Result<usize, ServerError> {
        let CompanionPlanningPorts {
            agent,
            clock,
            client,
            namespace,
            lease,
            mint_id,
            ..
        } = ports;
        let Some((lease_id, lease_fence)) = lease else {
            return Ok(0);
        };
        let now = state.next_tick();
        let mut dispatched = 0usize;
        for &companion in companions {
            if self.tracked.contains_key(&companion) || self.host.plan_inflight(companion) {
                continue;
            }
            if self.host.dialogue_inflight(companion) {
                continue;
            }
            let Some(view) = state.companion_chat_queue(companion) else {
                continue;
            };
            if view.current.is_some() || !view.pending.is_empty() {
                self.idle_due_tick.remove(&companion);
                continue;
            }
            let Some(issuer) = self.last_issuers.get(&companion).cloned() else {
                continue;
            };
            if !idle_dialogue_audience(state, &issuer, companion) {
                continue;
            }
            match self.idle_due_tick.get(&companion).copied() {
                None => {
                    self.idle_due_tick.insert(companion, now);
                    continue;
                }
                Some(due) if now < due => continue,
                Some(due) => {
                    self.idle_due_tick.insert(companion, due.saturating_add(1));
                }
            }
            let Some(generation) = state.companion_chat_generation(companion) else {
                continue;
            };
            if generation == 0 {
                continue;
            }
            let request_id =
                AgentRequestId::try_from_bytes(mint_id()?).map_err(|_| ServerError::Internal {
                    invariant: "idle dialogue request id",
                })?;
            let run_id = RunId::try_from_bytes(mint_id()?).map_err(|_| ServerError::Internal {
                invariant: "idle dialogue run id",
            })?;
            let admit = self.host.dispatch_dialogue(
                agent,
                clock,
                DialogueDispatch {
                    companion,
                    generation,
                    memory_epoch: 0,
                    request_id,
                    run_id,
                    client,
                    namespace,
                    lease: lease_id,
                    lease_fence,
                    persona: String::new(),
                    fact: DialogueFact::Idle,
                    environment: DialogueEnvironment {
                        exposed_blocks: Vec::new(),
                        heights: Vec::new(),
                    },
                    terminal: false,
                    deadline_unix_ms: clock.unix_ms().saturating_add(PLAN_DEADLINE_MS),
                },
            )?;
            if matches!(admit, DialogueAdmit::Admitted { .. }) {
                dispatched += 1;
            }
        }
        Ok(dispatched)
    }
}

#[path = "planning/drive.rs"]
mod drive;

#[cfg(test)]
#[path = "planning/tests.rs"]
pub(crate) mod tests;
