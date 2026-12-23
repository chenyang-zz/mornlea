use super::*;
use crate::core::companion_chat::{CompanionChatBook, DecidedChatFact};
use crate::core::companion_runner::{FollowObservation, RunnerTick, TaskRunner};

use domain::ChatIntent;
use domain::{MotionStateParts, SurvivalState, SurvivalStateParts};

fn fresh() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap()
}

fn logged(a: &mut AuthorityState) -> SessionKey {
    let player =
        PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let start = protocol::LoginStart::new(player, "Ada", 8).unwrap();
    let inbound = protocol::LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    a.admit(
        protocol::admit_login(inbound).unwrap(),
        TransportKind::Memory,
    )
    .unwrap()
}

fn amu() -> (CompanionId, CompanionName) {
    let mut bytes = [0u8; 16];
    bytes[0] = 9;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    (
        CompanionId::try_from_bytes(bytes).unwrap(),
        CompanionName::try_from_canonical("阿木".to_owned()).unwrap(),
    )
}

fn chat(text: &str) -> PlayIntent {
    PlayIntent::Chat(
        ChatIntent::try_new(CommandText::try_from_canonical(text.to_owned()).unwrap()).unwrap(),
    )
}

fn companion_actor(id: CompanionId) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Companion(id),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([8.5, 65.0, 8.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).unwrap(),
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .unwrap(),
        ActorBody::Companion(storage::CompanionBody {
            id: storage::PlayerId::from_bytes(id.bytes()),
            dimension: 0,
            position: [8.5, 65.0, 8.5],
            yaw: 0.0,
            pitch: 0.0,
            inventory: storage::Inventory::default(),
        }),
    )
    .unwrap()
}

fn companion_runtime(id: CompanionId) -> ActorRuntime {
    ActorRuntime {
        drag: None,
        key: ActorKey::Companion(id),
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 300,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 0.0,
        food_timer: 0,
        peaceful_tick: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Companion {
            generation: 0,
            attempt: 1,
            task: StoredCompanionTask::default(),
            mining_target: None,
            completed_mine: None,
        },
    }
}

fn follow_plan() -> AgentPlan {
    let player =
        PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    AgentPlan::try_new(
        "跟随我".to_owned(),
        vec![PlanStep::Follow { player_id: player }],
    )
    .unwrap()
}

/// Event-id exhaustion refuses ingress before any drain, task, or fact
/// mutation; the last usable id still admits exactly one fact, and the
/// next fact refuses with every input and counter retained.
#[test]
fn id_exhaustion_refuses_ingress_before_mutation() {
    let mut a = fresh();
    let session = logged(&mut a);
    let (id, name) = amu();
    a.configure_companion_chat(&[(id, name)]).unwrap();
    a.submit(session, chat("@阿木 dig")).unwrap();
    let book = a.companion.chat.clone();
    assert_eq!(a.companion.chat_queue.len(), 1);
    a.companion.next_chat_event_id = u64::MAX;
    assert!(matches!(
        a.prepare_companion_chat(),
        Err(ServerError::Capacity {
            resource: Resource::Commands,
            ..
        })
    ));
    assert_eq!(a.companion.chat_queue.len(), 1);
    assert_eq!(a.companion.chat, book);
    assert_eq!(a.companion.next_chat_event_id, u64::MAX);

    a.companion.next_chat_event_id = u64::MAX - 1;
    a.prepare_companion_chat().unwrap();
    assert!(a.companion.chat_queue.is_empty());
    assert!(a.companion_chat_queue(id).unwrap().current.is_some());
    assert_eq!(a.companion.chat.decided.len(), 1);

    a.submit(session, chat("@阿木 dig")).unwrap();
    assert!(a.prepare_companion_chat().is_err());
    assert_eq!(a.companion.chat_queue.len(), 1);
    assert_eq!(a.companion.chat.decided.len(), 1);
    assert_eq!(a.companion.next_chat_event_id, u64::MAX - 1);
}

/// Install and terminal lifecycle calls refuse without mutation while
/// the remaining id headroom cannot cover the staged inputs plus the
/// new fact; with headroom both succeed in order.
#[test]
fn lifecycle_refusals_preserve_state_under_id_pressure() {
    let mut a = fresh();
    let session = logged(&mut a);
    let (id, name) = amu();
    a.configure_companion_chat(&[(id, name)]).unwrap();
    a.residents.actors.push(companion_actor(id));
    a.residents
        .runtimes
        .insert(ActorKey::Companion(id), companion_runtime(id));
    a.submit(session, chat("@阿木 dig")).unwrap();
    a.prepare_companion_chat().unwrap();
    // Model the real publication drain: the initial Accepted fact leaves
    // the decided buffer before planning proceeds.
    assert_eq!(a.take_decided_chat_facts().len(), 1);
    a.take_companion_chat_planning(id)
        .unwrap()
        .expect("planning receipt");
    // One genuinely staged input is now pending beside the planning task.
    a.submit(session, chat("@阿木 queued")).unwrap();
    a.companion.next_chat_event_id = u64::MAX - 1;
    let book = a.companion.chat.clone();
    let runtime = a
        .residents
        .runtimes
        .get(&ActorKey::Companion(id))
        .expect("companion runtime")
        .clone();
    let view = a.companion_chat_queue(id).unwrap();
    // One staged input plus the new fact exceeds the single usable id.
    assert!(a.install_companion_chat_plan(id, 1, follow_plan()).is_err());
    assert_eq!(a.companion.chat, book);
    assert_eq!(
        a.residents
            .runtimes
            .get(&ActorKey::Companion(id))
            .expect("companion runtime"),
        &runtime
    );
    assert_eq!(a.companion_chat_queue(id).unwrap(), view);
    assert_eq!(a.companion.chat.decided.len(), 0);
    assert_eq!(a.companion.next_chat_event_id, u64::MAX - 1);
    assert_eq!(a.companion.chat_queue.len(), 1);
    assert!(
        a.finish_companion_chat_task(id, 1, TaskState::Failed(TaskFailure::PlannerUnavailable),)
            .is_err()
    );
    assert_eq!(a.companion.chat, book);
    assert_eq!(
        a.residents
            .runtimes
            .get(&ActorKey::Companion(id))
            .expect("companion runtime"),
        &runtime
    );
    assert_eq!(a.companion_chat_queue(id).unwrap(), view);
    assert_eq!(a.companion.chat.decided.len(), 0);
    assert_eq!(a.companion.next_chat_event_id, u64::MAX - 1);
    assert_eq!(a.companion.chat_queue.len(), 1);

    // Headroom for the staged input plus both lifecycle facts lets the
    // install and the terminal finish succeed in order.
    a.companion.next_chat_event_id = u64::MAX - 3;
    assert!(a.install_companion_chat_plan(id, 1, follow_plan()).unwrap());
    assert_eq!(a.companion.chat.decided.len(), 1);
    assert!(
        a.finish_companion_chat_task(id, 1, TaskState::Failed(TaskFailure::PlannerUnavailable),)
            .unwrap()
    );
    assert_eq!(a.companion.chat_queue.len(), 1);
}

/// Runner install stamps the deadline at Running entry from the bare
/// timeout minutes; a follow-tail plan keeps the zero deadline.
#[test]
fn runner_install_stamps_deadline_and_follow_exempt() {
    let mut a = fresh();
    let session = logged(&mut a);
    let (id, name) = amu();
    a.configure_companion_chat(&[(id, name)]).unwrap();
    a.residents.actors.push(companion_actor(id));
    a.residents
        .runtimes
        .insert(ActorKey::Companion(id), companion_runtime(id));
    a.submit(session, chat("@阿木 dig")).unwrap();
    a.prepare_companion_chat().unwrap();
    assert_eq!(a.take_decided_chat_facts().len(), 1);
    a.take_companion_chat_planning(id)
        .unwrap()
        .expect("planning receipt");
    let world_time = a.settled_read().unwrap().world_time();
    assert!(
        a.install_companion_chat_plan_with_timeout(
            id,
            1,
            follow_plan(),
            crate::core::companion_runner::TaskTimeoutMinutes::try_new(10).unwrap(),
        )
        .unwrap()
    );
    let task = match &a
        .residents
        .runtimes
        .get(&ActorKey::Companion(id))
        .expect("companion runtime")
        .aux
    {
        ActorAux::Companion { task, .. } => task.clone(),
        _ => unreachable!(),
    };
    assert_eq!(task.state, COMPANION_TASK_RUNNING);
    assert_eq!(task.start_tick, world_time);
    assert_eq!(task.deadline_ticks, 0, "follow-tail plan stays exempt");
}

/// A settled read that fails at install refuses before anything is
/// committed: the task stays in Planning with no runner, no runtime
/// task, no Started fact, and the lifecycle quota untouched.
#[test]
fn runner_install_refuses_before_commit_when_the_settled_read_fails() {
    let mut a = fresh();
    let session = logged(&mut a);
    let (id, name) = amu();
    a.configure_companion_chat(&[(id, name)]).unwrap();
    a.residents.actors.push(companion_actor(id));
    a.residents
        .runtimes
        .insert(ActorKey::Companion(id), companion_runtime(id));
    a.submit(session, chat("@阿木 dig")).unwrap();
    a.prepare_companion_chat().unwrap();
    assert_eq!(a.take_decided_chat_facts().len(), 1);
    a.take_companion_chat_planning(id)
        .unwrap()
        .expect("planning receipt");
    let before_task = match &a.residents.runtimes[&ActorKey::Companion(id)].aux {
        ActorAux::Companion { task, .. } => task.clone(),
        _ => unreachable!(),
    };
    // Only the settled read fails; every earlier install check passes.
    let failure = ServerError::Internal {
        invariant: "settled read",
    };
    a.tick_failure = Some(failure);
    let plan = AgentPlan::try_new(
        "去目标".to_owned(),
        vec![PlanStep::GoTo { x: 10, y: 65, z: 8 }],
    )
    .unwrap();
    assert_eq!(
        a.install_companion_chat_plan_with_timeout(
            id,
            1,
            plan,
            crate::core::companion_runner::TaskTimeoutMinutes::try_new(1).unwrap(),
        ),
        Err(failure)
    );
    a.tick_failure = None;
    assert_eq!(
        a.companion_chat_queue(id).unwrap().current.unwrap().phase,
        crate::core::companion_chat::CompanionChatPhase::Planning
    );
    assert!(!a.companion.runners.contains_key(&id));
    let after_task = match &a.residents.runtimes[&ActorKey::Companion(id)].aux {
        ActorAux::Companion { task, .. } => task.clone(),
        _ => unreachable!(),
    };
    assert_eq!(after_task, before_task);
    assert!(a.take_decided_chat_facts().is_empty());
    assert_eq!(a.companion.chat.external_lifecycle_used(), 0);
}

/// The Running-entry start tick reads the same settled world time the
/// expiry check reads, as Go stamps and expires on one world clock.
/// Before the first tick freezes an environment the settled clock is
/// the metadata world time, never the completed-tick count, so a task
/// installed then neither expires on its first pass nor runs long.
#[test]
fn runner_install_start_tick_reads_the_expiry_clock() {
    let mut a = fresh();
    let session = logged(&mut a);
    let (id, name) = amu();
    a.configure_companion_chat(&[(id, name)]).unwrap();
    a.residents.actors.push(companion_actor(id));
    a.residents
        .runtimes
        .insert(ActorKey::Companion(id), companion_runtime(id));
    a.residents.environment = None;
    a.metadata.world_time_ticks = 50_000;
    a.next_tick = 7;
    a.submit(session, chat("@阿木 dig")).unwrap();
    a.prepare_companion_chat().unwrap();
    assert_eq!(a.take_decided_chat_facts().len(), 1);
    a.take_companion_chat_planning(id)
        .unwrap()
        .expect("planning receipt");
    let expiry_clock = a.settled_read().unwrap().world_time();
    assert_eq!(expiry_clock, 50_000);
    let plan = AgentPlan::try_new(
        "去目标".to_owned(),
        vec![PlanStep::GoTo { x: 10, y: 65, z: 8 }],
    )
    .unwrap();
    assert!(
        a.install_companion_chat_plan_with_timeout(
            id,
            1,
            plan,
            crate::core::companion_runner::TaskTimeoutMinutes::try_new(1).unwrap(),
        )
        .unwrap()
    );
    let task = match &a
        .residents
        .runtimes
        .get(&ActorKey::Companion(id))
        .expect("companion runtime")
        .aux
    {
        ActorAux::Companion { task, .. } => task.clone(),
        _ => unreachable!(),
    };
    assert_eq!(task.start_tick, expiry_clock);
    assert_eq!(
        task.deadline_ticks,
        expiry_clock + super::super::companion_runner::TICKS_PER_MINUTE
    );
    // The first runner pass on the same clock leaves the task running.
    a.advance_companion_runners(Vec::new()).unwrap();
    assert!(a.companion_chat_queue(id).unwrap().current.is_some());
    assert!(
        !a.take_decided_chat_facts().iter().any(|fact| matches!(
            fact.body,
            ChatBody::Task {
                state: TaskState::TimedOut,
                ..
            }
        )),
        "no timeout on the install clock"
    );
}

/// A go-to install stamps the real deadline, and expiry finishes
/// only the current task: the companion, its inventory, and the
/// pending FIFO survive, with the terminal fact visible.
#[test]
fn runner_timeout_finishes_only_current_task() {
    let mut a = fresh();
    let session = logged(&mut a);
    let (id, name) = amu();
    a.configure_companion_chat(&[(id, name)]).unwrap();
    a.residents.actors.push(companion_actor(id));
    a.residents
        .runtimes
        .insert(ActorKey::Companion(id), companion_runtime(id));
    a.submit(session, chat("@阿木 dig")).unwrap();
    a.prepare_companion_chat().unwrap();
    assert_eq!(a.take_decided_chat_facts().len(), 1);
    a.take_companion_chat_planning(id)
        .unwrap()
        .expect("planning receipt");
    let plan = AgentPlan::try_new(
        "去目标".to_owned(),
        vec![PlanStep::GoTo { x: 10, y: 65, z: 8 }],
    )
    .unwrap();
    assert!(
        a.install_companion_chat_plan_with_timeout(
            id,
            1,
            plan,
            crate::core::companion_runner::TaskTimeoutMinutes::try_new(1).unwrap(),
        )
        .unwrap()
    );
    let task = match &a
        .residents
        .runtimes
        .get(&ActorKey::Companion(id))
        .expect("companion runtime")
        .aux
    {
        ActorAux::Companion { task, .. } => task.clone(),
        _ => unreachable!(),
    };
    assert_eq!(task.deadline_ticks, task.start_tick + 1200);
    assert_ne!(task.deadline_ticks, 0);
    // Queue a second command behind the running task.
    a.submit(session, chat("@阿木 next")).unwrap();
    a.prepare_companion_chat().unwrap();
    let inventory_before = a
        .residents
        .inventories
        .get(&ActorKey::Companion(id))
        .cloned();
    // World time reaches the deadline: the task times out.
    a.metadata.world_time_ticks = task.deadline_ticks;
    let output = a.advance_companion_runners(Vec::new()).unwrap();
    assert!(output.actions.is_empty());
    let queue = a.companion_chat_queue(id).unwrap();
    assert!(queue.current.is_none(), "timed-out task leaves the slot");
    assert_eq!(queue.pending.len(), 1, "pending FIFO is unaffected");
    assert!(
        a.residents
            .actors
            .iter()
            .any(|actor| actor.key == ActorKey::Companion(id)),
        "companion persists after timeout"
    );
    assert_eq!(
        a.residents.inventories.get(&ActorKey::Companion(id)),
        inventory_before.as_ref(),
        "inventory is byte-identical after timeout"
    );
    let stored = match &a
        .residents
        .runtimes
        .get(&ActorKey::Companion(id))
        .expect("companion runtime")
        .aux
    {
        ActorAux::Companion { task, .. } => task.clone(),
        _ => unreachable!(),
    };
    assert_eq!(stored.state, COMPANION_TASK_TIMED_OUT);
    let facts = a.take_decided_chat_facts();
    assert!(
        facts.iter().any(|fact| matches!(
            fact.body,
            ChatBody::Task {
                state: TaskState::TimedOut,
                ..
            }
        )),
        "terminal TimedOut fact is visible: {facts:?}"
    );
}

/// Without Ready chunks the path grid defers: no request is issued,
/// no failure is recorded, and the task stays Running.
#[test]
fn runner_path_grid_not_ready_defers_without_failure() {
    let mut a = fresh();
    let session = logged(&mut a);
    let (id, name) = amu();
    a.configure_companion_chat(&[(id, name)]).unwrap();
    a.residents.actors.push(companion_actor(id));
    a.residents
        .runtimes
        .insert(ActorKey::Companion(id), companion_runtime(id));
    a.submit(session, chat("@阿木 dig")).unwrap();
    a.prepare_companion_chat().unwrap();
    assert_eq!(a.take_decided_chat_facts().len(), 1);
    a.take_companion_chat_planning(id)
        .unwrap()
        .expect("planning receipt");
    let plan = AgentPlan::try_new(
        "去目标".to_owned(),
        vec![PlanStep::GoTo { x: 10, y: 65, z: 8 }],
    )
    .unwrap();
    assert!(
        a.install_companion_chat_plan_with_timeout(
            id,
            1,
            plan,
            crate::core::companion_runner::TaskTimeoutMinutes::try_new(10).unwrap(),
        )
        .unwrap()
    );
    for _ in 0..3 {
        let output = a.advance_companion_runners(Vec::new()).unwrap();
        assert!(output.path_requests.is_empty());
        assert!(output.actions.is_empty());
    }
    let queue = a.companion_chat_queue(id).unwrap();
    assert!(queue.current.is_some(), "deferred task stays running");
    let runner = a.companion.runners.get(&id).expect("runner present");
    assert_eq!(runner.consecutive_failures(), 0);
    assert!(!runner.path_outstanding());
}

/// Restore keeps mine and place steps in their original positions,
/// so the stored step index still names the same step.
#[test]
fn stored_plan_steps_restore_mine_and_place_in_order() {
    let mut task = StoredCompanionTask {
        command: "build".to_owned(),
        state: COMPANION_TASK_RUNNING,
        start_tick: 3,
        deadline_ticks: 99,
        ..StoredCompanionTask::default()
    };
    task.plan_steps = vec![
        StoredPlanStep::GoTo(BlockPos::new(1, 64, 2)),
        StoredPlanStep::Mine(BlockPos::new(3, 64, 4)),
        StoredPlanStep::Place {
            target: BlockPos::new(5, 64, 6),
            block: 2,
        },
        StoredPlanStep::GoTo(BlockPos::new(7, 64, 8)),
    ];
    assert_eq!(
        AuthorityState::stored_plan_steps(&task),
        vec![
            PlanStep::GoTo { x: 1, y: 64, z: 2 },
            PlanStep::Mine { x: 3, y: 64, z: 4 },
            PlanStep::Place {
                x: 5,
                y: 64,
                z: 6,
                block: PlanBlock::Stone,
            },
            PlanStep::GoTo { x: 7, y: 64, z: 8 },
        ]
    );
}

/// A restored mine-only task still expires exactly at the deadline
/// tick, before its approach starts.
#[test]
fn restored_mine_only_task_still_times_out() {
    let mut a = fresh();
    let (id, name) = amu();
    let actor = companion_actor(id);
    let raw = storage::PlayerId::from_bytes(id.bytes());
    let loaded = storage::CompanionSave {
        revision: 1,
        agent_namespace_id: raw,
        records: vec![match &actor.body {
            ActorBody::Companion(body) => body.clone(),
            _ => unreachable!(),
        }],
        lifecycles: vec![storage::StoredCompanionLifecycle {
            id: raw,
            active: true,
            memory_epoch: 1,
            memory_revision: 0,
            memory_operation_id: Default::default(),
            summary: String::new(),
            tombstone_operation_id: Default::default(),
        }],
        queues: vec![storage::StoredCompanionQueue {
            id: raw,
            has_current: true,
            current: StoredCompanionTask {
                command: "mine".to_owned(),
                state: COMPANION_TASK_RUNNING,
                plan_steps: vec![StoredPlanStep::Mine(BlockPos::new(9, 65, 8))],
                start_tick: 7,
                deadline_ticks: 50,
                ..StoredCompanionTask::default()
            },
            pending: Vec::new(),
        }],
    };
    let (book, tasks) = CompanionChatBook::from_persisted(&[(id, name)], &loaded).unwrap();
    a.companion.chat = book;
    a.residents.actors.push(actor);
    let mut runtime = companion_runtime(id);
    if let ActorAux::Companion {
        generation, task, ..
    } = &mut runtime.aux
    {
        *generation = tasks[&id].0;
        *task = tasks[&id].1.clone();
    }
    a.residents
        .runtimes
        .insert(ActorKey::Companion(id), runtime);
    a.metadata.world_time_ticks = 50;
    let output = a.advance_companion_runners(Vec::new()).unwrap();
    assert!(output.actions.is_empty());
    assert!(a.companion_chat_queue(id).unwrap().current.is_none());
    let stored = match &a
        .residents
        .runtimes
        .get(&ActorKey::Companion(id))
        .expect("companion runtime")
        .aux
    {
        ActorAux::Companion { task, .. } => task.clone(),
        _ => unreachable!(),
    };
    assert_eq!(stored.state, COMPANION_TASK_TIMED_OUT);
}

/// Stopping a task clears its runner state: a later task installed
/// through the plain seam pathfinds with a fresh generation and
/// deadline instead of inheriting a dangling outstanding request.
#[test]
fn stop_clears_runner_state_for_the_next_task() {
    let mut a = fresh();
    let session = logged(&mut a);
    let (id, name) = amu();
    a.configure_companion_chat(&[(id, name)]).unwrap();
    a.residents.actors.push(companion_actor(id));
    a.residents
        .runtimes
        .insert(ActorKey::Companion(id), companion_runtime(id));
    a.submit(session, chat("@阿木 follow")).unwrap();
    a.prepare_companion_chat().unwrap();
    assert_eq!(a.take_decided_chat_facts().len(), 1);
    a.take_companion_chat_planning(id)
        .unwrap()
        .expect("planning receipt");
    assert!(
        a.install_companion_chat_plan_with_timeout(
            id,
            1,
            follow_plan(),
            crate::core::companion_runner::TaskTimeoutMinutes::try_new(10).unwrap(),
        )
        .unwrap()
    );
    // Give the runner a stale deadline and a dangling request.
    a.companion
        .runners
        .insert(id, TaskRunner::installed(1, 9999));
    let player =
        PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let steps = vec![PlanStep::Follow { player_id: player }];
    let effects = a.companion.runners.get_mut(&id).unwrap().on_tick(
        &steps,
        &RunnerTick {
            tick: 5,
            world_time: 0,
            position: [8.5, 65.0, 8.5],
            velocity: [0.0; 3],
            on_ground: true,
            follow: FollowObservation::Online {
                position: [30.5, 65.0, 8.5],
            },
            current_revisions: Vec::new(),
            interaction: super::super::companion_runner::InteractionObservation::default(),
        },
    );
    assert_eq!(effects.len(), 1);
    assert!(a.companion.runners.get(&id).unwrap().path_outstanding());
    // Stop the follow task; its runner state must leave with it.
    a.submit(session, chat("@阿木 停止")).unwrap();
    a.prepare_companion_chat().unwrap();
    assert!(
        !a.companion.runners.contains_key(&id),
        "stop must clear the runner state"
    );
    // A new task through the plain install seam runs normally.
    a.submit(session, chat("@阿木 dig")).unwrap();
    a.prepare_companion_chat().unwrap();
    a.take_companion_chat_planning(id)
        .unwrap()
        .expect("planning receipt");
    let plan = AgentPlan::try_new(
        "去目标".to_owned(),
        vec![PlanStep::GoTo { x: 10, y: 65, z: 8 }],
    )
    .unwrap();
    assert!(a.install_companion_chat_plan(id, 2, plan).unwrap());
    let output = a.advance_companion_runners(Vec::new()).unwrap();
    assert!(output.actions.is_empty());
    let runner = a.companion.runners.get(&id).expect("fresh runner");
    assert_eq!(runner.generation(), 2);
    assert_eq!(runner.deadline_ticks(), 0);
    assert!(
        !runner.path_outstanding(),
        "grid deferral clears the request"
    );
    assert_eq!(runner.consecutive_failures(), 0);
    assert!(a.companion_chat_queue(id).unwrap().current.is_some());
}

/// Preparing at the extreme tick captures that exact source tick with
/// checked generation and event ids: nothing wraps or panics.
#[test]
fn extreme_tick_captures_max_source_tick_without_wrap() {
    let mut a = fresh();
    let session = logged(&mut a);
    let (id, name) = amu();
    a.configure_companion_chat(&[(id, name)]).unwrap();
    a.next_tick = u64::MAX;
    a.submit(session, chat("@阿木 dig")).unwrap();
    a.prepare_companion_chat().unwrap();
    let current = a
        .companion_chat_queue(id)
        .unwrap()
        .current
        .expect("current task");
    assert_eq!(current.source_tick, u64::MAX);
    assert_eq!(current.generation, 1);
    assert_eq!(a.next_tick, u64::MAX);
}
#[test]
fn restored_padded_terminal_fact_consumes_id_and_preserves_later_publication() {
    let mut a = fresh();
    logged(&mut a);
    let (id, name) = amu();
    let actor = companion_actor(id);
    let ActorBody::Companion(body) = &actor.body else {
        unreachable!()
    };
    let raw = storage::PlayerId::from_bytes(id.bytes());
    let loaded = storage::CompanionSave {
        revision: 1,
        agent_namespace_id: raw,
        records: vec![body.clone()],
        lifecycles: vec![storage::StoredCompanionLifecycle {
            id: raw,
            active: true,
            memory_epoch: 1,
            memory_revision: 0,
            memory_operation_id: Default::default(),
            summary: String::new(),
            tombstone_operation_id: Default::default(),
        }],
        queues: vec![storage::StoredCompanionQueue {
            id: raw,
            has_current: true,
            current: StoredCompanionTask {
                command: " follow ".into(),
                state: COMPANION_TASK_RUNNING,
                plan_steps: vec![StoredPlanStep::Follow(raw)],
                start_tick: 7,
                ..Default::default()
            },
            pending: vec!["dig".into()],
        }],
    };
    let (book, tasks) = CompanionChatBook::from_persisted(&[(id, name.clone())], &loaded).unwrap();
    let issuer = book.queue_view(id).unwrap().current.unwrap().issuer;
    a.companion.chat = book;
    a.residents.actors.push(actor);
    let mut runtime = companion_runtime(id);
    if let ActorAux::Companion {
        generation, task, ..
    } = &mut runtime.aux
    {
        *generation = tasks[&id].0;
        *task = tasks[&id].1.clone();
    }
    a.residents
        .runtimes
        .insert(ActorKey::Companion(id), runtime);
    assert!(
        a.finish_companion_chat_task(id, 1, TaskState::Completed)
            .unwrap()
    );
    a.companion
        .chat
        .push_decided(DecidedChatFact::broadcast(
            issuer.player_id,
            issuer.player_name,
            ChatBody::Task {
                companion: domain::CompanionSpeaker::new(id, name),
                command: CommandText::try_from_canonical("dig".into()).unwrap(),
                state: TaskState::Progress,
            },
        ))
        .unwrap();
    let outcome = super::super::publication_project::TickOutcome {
        source_inputs: None,
        block_batches: Vec::new(),
        resyncs: Vec::new(),
        quiet_passive_removals: BTreeSet::new(),
        inventory_dirty: BTreeSet::new(),
        crafting_dirty: BTreeSet::new(),
    };
    let published = a.project_tick_publication(0, &outcome);
    let chat: Vec<_> = published
        .iter()
        .filter_map(|event| match event.event() {
            domain::Event::Chat(chat) => Some(chat),
            _ => None,
        })
        .collect();
    assert_eq!(chat.len(), 1);
    assert_eq!(chat[0].event_id(), 2);
    assert_eq!(a.companion.next_chat_event_id, 3);
    let queue = a.companion_chat_queue(id).unwrap();
    assert!(queue.current.is_none());
    assert_eq!(queue.pending[0].0.as_str(), "dig");
    assert!(a.companion.chat.decided.is_empty());
}

#[test]
fn follow_drift_requests_path_on_drift_tick_without_deferral() {
    let mut a = fresh();
    let session = logged(&mut a);
    let (id, name) = amu();
    let player_id =
        PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let mut player_save = canonical_player(player_id, "Ada").unwrap();
    player_save.current.position = [18.5, 65.0, 8.5];
    a.residents.actors.push(
        ActorRecord::try_new(
            ActorKey::Player(session),
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new([18.5, 65.0, 8.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground: true,
            }),
            LookAngles::try_new(0.0, 0.0).unwrap(),
            SurvivalState::try_new(SurvivalStateParts {
                health: 20,
                oxygen: 300,
                hunger: 20,
                saturation_zero: false,
                armor_points: 0,
            })
            .unwrap(),
            ActorBody::Player(player_save),
        )
        .unwrap(),
    );
    let flat = storage::Chunk {
        sections: (0..24)
            .map(|index| storage::ContainerSnapshot {
                kind: storage::StorageKind::Single,
                bits: 0,
                single: if index < 8 { 2 } else { 0 },
                palette: Vec::new(),
                packed: Vec::new(),
            })
            .collect(),
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    };
    for cz in -1..=1 {
        for cx in -1..=1 {
            let key = ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(cx, cz),
            };
            a.residents
                .ready
                .insert(key, ReadyChunk::try_new(key, 1, 1, flat.clone()).unwrap());
        }
    }
    a.configure_companion_chat(&[(id, name)]).unwrap();
    a.residents.actors.push(companion_actor(id));
    a.residents
        .runtimes
        .insert(ActorKey::Companion(id), companion_runtime(id));
    a.submit(session, chat("@阿木 follow")).unwrap();
    a.prepare_companion_chat().unwrap();
    a.take_companion_chat_planning(id)
        .unwrap()
        .expect("planning receipt");
    assert!(
        a.install_companion_chat_plan_with_timeout(
            id,
            1,
            follow_plan(),
            crate::core::companion_runner::TaskTimeoutMinutes::try_new(10).unwrap(),
        )
        .unwrap()
    );
    let first = a.advance_companion_runners(Vec::new()).unwrap();
    assert_eq!(first.path_requests.len(), 1);
    assert_eq!(first.path_requests[0].goal, BlockPos::new(18, 65, 8));
    let delivered = vec![crate::core::companion_runner::CompanionPathOutcome {
        companion: id,
        generation: 1,
        outcome: crate::core::companion_runner::PathOutcome::Found {
            waypoints: vec![BlockPos::new(10, 65, 8), BlockPos::new(18, 65, 8)],
            revisions: vec![(ChunkPos::new(0, 0), 1)],
            reached: true,
        },
    }];
    let walking = a.advance_companion_runners(delivered).unwrap();
    assert!(walking.path_requests.is_empty());
    assert!(a.companion.runners.get(&id).unwrap().has_path());
    // Target drifts past FOLLOW_REPLAN_DRIFT_BLOCKS while the runner still holds a path.
    let player = a
        .residents
        .actors
        .iter_mut()
        .find(|actor| actor.key == ActorKey::Player(session))
        .unwrap();
    player.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([22.5, 65.0, 8.5]).unwrap(),
        velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
        on_ground: true,
    });
    let drifted = a.advance_companion_runners(Vec::new()).unwrap();
    assert_eq!(drifted.path_requests.len(), 1);
    assert_eq!(drifted.path_requests[0].goal, BlockPos::new(22, 65, 8));
    assert!(a.companion.runners.get(&id).unwrap().path_outstanding());
}
