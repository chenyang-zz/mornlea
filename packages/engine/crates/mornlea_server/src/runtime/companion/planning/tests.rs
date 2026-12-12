use super::*;
use std::collections::BTreeMap as Map;
use std::time::Instant;

use domain::{ChatBody, PlayerId, TaskState as DomainTaskState};
use storage::COMPANION_TASK_COMPLETED;

use crate::agent::host::DialogueDispatch;
use crate::contracts::{
    AgentPoll, AgentRequest, AgentRequestId, AgentResponse, DialogueEnvironment, DialogueFact,
    LeaseId as Lease, Operation, PlanResponse, PlanStep, RunId, SnapshotId, SnapshotRegistration,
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

pub(crate) struct TestClock(Instant);
impl Clock for TestClock {
    fn monotonic(&self) -> Instant {
        self.0
    }
    fn unix_ms(&self) -> i64 {
        1_800_000_000_000
    }
}

#[derive(Default)]
pub(crate) struct FakeAgent {
    submitted: Vec<AgentRequest>,
    terminals: Map<AgentRequestId, AgentPoll>,
}

impl FakeAgent {
    pub(crate) fn plan_requests(&self) -> Vec<crate::contracts::PlanRequest> {
        self.submitted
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
        self.terminals.insert(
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
            .insert(request.leased.base.request_id, AgentPoll::Failed(error));
    }
    pub(crate) fn dialogue_requests(&self) -> Vec<crate::contracts::DialogueRequest> {
        self.submitted
            .iter()
            .filter_map(|request| match request {
                AgentRequest::Dialogue(d) => Some(d.clone()),
                _ => None,
            })
            .collect()
    }
    pub(crate) fn commit_requests(&self) -> Vec<crate::contracts::CommitRequest> {
        self.submitted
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
        self.terminals.insert(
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
        self.terminals.insert(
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
            AgentRequest::Cancel(c) => c.leased.base.request_id,
            _ => {
                return Err(ServerError::InvalidInput {
                    field: "fake_agent_request",
                });
            }
        };
        self.submitted.push(request);
        Ok(id)
    }
    fn poll(&mut self, id: AgentRequestId) -> AgentPoll {
        self.terminals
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
    agent: FakeAgent,
    snapshots: FakeSnapshots,
    clock: TestClock,
    mint_tag: u8,
}

impl Rig {
    pub(crate) fn new() -> Self {
        Self {
            agent: FakeAgent::default(),
            snapshots: FakeSnapshots::default(),
            clock: TestClock(Instant::now()),
            mint_tag: 100,
        }
    }

    /// Lends one ports value to `run`; minted identities keep
    /// advancing across calls so no two requests share an id.
    pub(crate) fn with_ports<R>(&mut self, run: impl FnOnce(CompanionPlanningPorts<'_>) -> R) -> R {
        let tag = &mut self.mint_tag;
        let mut mint = || {
            *tag = tag.wrapping_add(1);
            Ok(uuid(*tag))
        };
        run(CompanionPlanningPorts {
            agent: &mut self.agent,
            snapshots: &mut self.snapshots,
            clock: &self.clock,
            client: crate::contracts::ClientInstanceId::try_from_bytes(uuid(2)).unwrap(),
            namespace: NamespaceId::try_from_bytes(uuid(3)).unwrap(),
            lease: Some((Lease::try_from_bytes(uuid(30)).unwrap(), 9)),
            mint_id: &mut mint,
        })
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
    rig.with_ports(|ports| plan_loop.drive(state, companions, pending, ports))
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
    companion_actor(&mut fixture.authority, id).lifecycle = crate::contracts::ActorLifecycle::Dead;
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
    companion_actor(&mut fixture.authority, id).lifecycle = crate::contracts::ActorLifecycle::Dead;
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
            .filter(|request| request.companion_id == id && request.generation == failed_generation)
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
    assert_eq!(stored.state, storage::COMPANION_TASK_FAILED);
    assert_eq!(
        stored.fail_reason,
        storage::COMPANION_TASK_FAIL_INVALID_PLAN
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
    assert_eq!(stored.state, storage::COMPANION_TASK_FAILED);
    assert_eq!(
        stored.fail_reason,
        storage::COMPANION_TASK_FAIL_INVALID_PLAN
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
        storage::COMPANION_TASK_FAIL_WORLD_CHANGED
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
    rig.agent.terminals.insert(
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

/// Idle dialogue lane: after the companion is idle with a remembered
/// issuer, the next armed drive submits a real Dialogue Idle RPC.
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
    // Next drive fires the armed idle dialogue.
    let report = drive(
        &mut plan_loop,
        &mut fixture.authority,
        &[id],
        &mut pending,
        &mut rig,
    )
    .unwrap();
    assert_eq!(report.dialogues_dispatched, 1);
    let idle = rig
        .agent
        .dialogue_requests()
        .into_iter()
        .filter(|d| d.fact_node == DialogueFact::Idle)
        .count();
    assert_eq!(idle, 1, "idle Dialogue must be submitted on the agent");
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
    assert!(
        rig.agent.dialogue_requests().is_empty(),
        "no Dialogue RPC when audience is out of range"
    );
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
    let name = domain::CompanionName::try_from_canonical("Nova".into()).unwrap();
    let body = crate::core::anchor_body(id, 0, domain::ChunkPos::new(0, 0));
    let (save, _) = storage::merge_companions_v5(
        &Default::default(),
        &[body],
        Some(&mut || Ok::<_, ServerError>(storage::PlayerId::from_bytes(uuid(3)))),
    )
    .unwrap();
    let limits = crate::contracts::ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap();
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
