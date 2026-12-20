use super::*;

fn go_to(x: i32, y: i32, z: i32) -> PlanStep {
    PlanStep::GoTo { x, y, z }
}

fn tick(tick: u64, world_time: u64, position: [f32; 3]) -> RunnerTick {
    RunnerTick {
        tick,
        world_time,
        position,
        velocity: [0.0; 3],
        on_ground: true,
        follow: FollowObservation::NotFollow,
        current_revisions: Vec::new(),
        interaction: InteractionObservation::default(),
    }
}

#[test]
fn deadline_stamped_at_running_entry_not_before() {
    // 10 minutes at 1200 ticks per minute from the entry world time.
    assert_eq!(task_deadline_ticks(500, 10, false), 500 + 12_000);
    assert_eq!(task_deadline_ticks(0, 1, false), 1200);
    // Follow-tail plans keep the zero exemption.
    assert_eq!(task_deadline_ticks(500, 10, true), 0);
    // Unset minutes fall back to the default.
    assert_eq!(task_deadline_ticks(0, 0, false), 12_000);
}

#[test]
fn task_timeout_accepts_only_the_go_config_range() {
    // Go config.go validates taskTimeoutMinutes to 1..=60 and
    // defaults an absent key to 10.
    for minutes in [0, MAX_TIMEOUT_MINUTES + 1, u32::MAX] {
        assert_eq!(
            TaskTimeoutMinutes::try_new(minutes),
            Err(ServerError::InvalidInput {
                field: "task_timeout_minutes"
            })
        );
    }
    for minutes in MIN_TIMEOUT_MINUTES..=MAX_TIMEOUT_MINUTES {
        assert_eq!(TaskTimeoutMinutes::try_new(minutes).unwrap().get(), minutes);
    }
    assert_eq!(TaskTimeoutMinutes::DEFAULT.get(), DEFAULT_TIMEOUT_MINUTES);
    assert_eq!(DEFAULT_TIMEOUT_MINUTES, 10);
}

#[test]
fn timeout_is_pure_tick_comparison() {
    let steps = vec![go_to(3, 64, 0)];
    let mut runner = TaskRunner::installed(1, task_deadline_ticks(100, 1, false));
    let before = runner.on_tick(&steps, &tick(10, 100 + 1199, [0.5, 64.0, 0.5]));
    assert!(!matches!(before.as_slice(), [RunnerEffect::Finish(_)]));
    let at = runner.on_tick(&steps, &tick(11, 100 + 1200, [0.5, 64.0, 0.5]));
    assert_eq!(at, vec![RunnerEffect::Finish(TaskState::TimedOut)]);
    // A zero deadline never expires.
    let mut exempt = TaskRunner::installed(1, 0);
    let never = exempt.on_tick(&steps, &tick(12, u64::MAX - 1, [0.5, 64.0, 0.5]));
    assert!(!matches!(never.as_slice(), [RunnerEffect::Finish(_)]));
}

/// Timing out is terminal for the runner: it reports `TimedOut` once,
/// then every later pass and any late path outcome for the search it
/// had in flight yields nothing, so the finish can never repeat or be
/// followed by movement.
#[test]
fn timeout_finishes_the_runner_exactly_once() {
    let steps = vec![go_to(3, 64, 0)];
    let deadline = task_deadline_ticks(100, 1, false);
    let mut runner = TaskRunner::installed(1, deadline);
    let first = runner.on_tick(&steps, &tick(10, 100, [0.5, 64.0, 0.5]));
    assert!(
        matches!(first.as_slice(), [RunnerEffect::RequestPath { .. }]),
        "{first:?}"
    );
    let at = runner.on_tick(&steps, &tick(11, deadline, [0.5, 64.0, 0.5]));
    assert_eq!(at, vec![RunnerEffect::Finish(TaskState::TimedOut)]);
    assert!(runner.is_finished());
    for later in 1..=3 {
        let quiet = runner.on_tick(
            &steps,
            &tick(11 + later, deadline + later, [0.5, 64.0, 0.5]),
        );
        assert!(
            quiet.is_empty(),
            "pass {later} after the timeout: {quiet:?}"
        );
    }
    let late = runner.on_path_outcome(
        15,
        1,
        PathOutcome::Found {
            waypoints: vec![BlockPos::new(0, 64, 0), BlockPos::new(3, 64, 0)],
            revisions: Vec::new(),
            reached: true,
        },
    );
    assert!(late.is_empty(), "{late:?}");
    let after = runner.on_tick(&steps, &tick(16, deadline + 6, [0.5, 64.0, 0.5]));
    assert!(after.is_empty(), "{after:?}");
}

#[test]
fn single_outstanding_and_cooldown_and_third_failure() {
    let steps = vec![go_to(10, 64, 0)];
    let mut runner = TaskRunner::installed(7, 0);
    let first = runner.on_tick(&steps, &tick(100, 0, [0.5, 64.0, 0.5]));
    assert_eq!(
        first,
        vec![RunnerEffect::RequestPath {
            generation: 7,
            goal: BlockPos::new(10, 64, 0)
        }]
    );
    // No second request while one is outstanding.
    assert!(
        runner
            .on_tick(&steps, &tick(101, 0, [0.5, 64.0, 0.5]))
            .is_empty()
    );
    // First failure: cooldown until tick 121, no request before it.
    assert!(
        runner
            .on_path_outcome(101, 7, PathOutcome::Failed)
            .is_empty()
    );
    assert!(
        runner
            .on_tick(&steps, &tick(120, 0, [0.5, 64.0, 0.5]))
            .is_empty()
    );
    assert_eq!(
        runner
            .on_tick(&steps, &tick(121, 0, [0.5, 64.0, 0.5]))
            .len(),
        1
    );
    assert!(
        runner
            .on_path_outcome(121, 7, PathOutcome::Failed)
            .is_empty()
    );
    assert_eq!(
        runner
            .on_tick(&steps, &tick(141, 0, [0.5, 64.0, 0.5]))
            .len(),
        1
    );
    // Third consecutive failure finishes as path unreachable.
    let third = runner.on_path_outcome(141, 7, PathOutcome::Failed);
    assert_eq!(
        third,
        vec![RunnerEffect::Finish(TaskState::Failed(
            TaskFailure::PathUnreachable
        ))]
    );
    // A fresh runner for the next task starts with a full budget.
    let mut next = TaskRunner::installed(8, 0);
    assert_eq!(next.consecutive_failures(), 0);
    assert_eq!(
        next.on_tick(&steps, &tick(142, 0, [0.5, 64.0, 0.5])).len(),
        1
    );
}

#[test]
fn stale_outcome_discarded_and_defer_costs_no_failure() {
    let steps = vec![go_to(10, 64, 0)];
    let mut runner = TaskRunner::installed(3, 0);
    let _ = runner.on_tick(&steps, &tick(1, 0, [0.5, 64.0, 0.5]));
    // Wrong generation: discarded, request still outstanding.
    assert!(
        runner
            .on_path_outcome(1, 99, PathOutcome::Failed)
            .is_empty()
    );
    assert!(runner.path_outstanding());
    assert_eq!(runner.consecutive_failures(), 0);
    // Grid-not-ready deferral clears the request at no failure cost.
    runner.defer_outstanding();
    assert!(!runner.path_outstanding());
    assert_eq!(runner.consecutive_failures(), 0);
    assert_eq!(
        runner.on_tick(&steps, &tick(2, 0, [0.5, 64.0, 0.5])).len(),
        1
    );
}

#[test]
fn path_result_moves_only_on_a_later_tick() {
    let steps = vec![go_to(1, 64, 0), go_to(2, 64, 0)];
    let mut runner = TaskRunner::installed(1, 0);
    let _ = runner.on_tick(&steps, &tick(1, 0, [0.5, 64.0, 0.5]));
    // Delivering the result produces no movement by itself.
    let delivered = runner.on_path_outcome(
        1,
        1,
        PathOutcome::Found {
            waypoints: vec![BlockPos::new(0, 64, 0), BlockPos::new(1, 64, 0)],
            revisions: Vec::new(),
            reached: true,
        },
    );
    assert!(delivered.is_empty());
    // The next tick moves toward the first unreached waypoint.
    let moved = runner.on_tick(&steps, &tick(2, 0, [0.5, 64.0, 0.5]));
    assert!(matches!(moved.as_slice(), [RunnerEffect::Move(_)]));
    // Reaching the final waypoint of step one reports progress.
    let progress = runner.on_tick(&steps, &tick(3, 0, [1.5, 64.0, 0.5]));
    assert_eq!(progress, vec![RunnerEffect::StepProgress { step_index: 1 }]);
    // The second step requests a fresh path, then completes the task.
    let _ = runner.on_tick(&steps, &tick(4, 0, [1.5, 64.0, 0.5]));
    let _ = runner.on_path_outcome(
        4,
        1,
        PathOutcome::Found {
            waypoints: vec![BlockPos::new(2, 64, 0)],
            revisions: Vec::new(),
            reached: true,
        },
    );
    let done = runner.on_tick(&steps, &tick(5, 0, [2.5, 64.0, 0.5]));
    assert_eq!(done, vec![RunnerEffect::Finish(TaskState::Completed)]);
}

#[test]
fn stale_path_revisions_discard_without_strike_and_cool_down() {
    let steps = vec![go_to(10, 64, 0)];
    let mut runner = TaskRunner::installed(1, 0);
    let _ = runner.on_tick(&steps, &tick(10, 0, [0.5, 64.0, 0.5]));
    let _ = runner.on_path_outcome(
        10,
        1,
        PathOutcome::Found {
            waypoints: vec![BlockPos::new(5, 64, 0), BlockPos::new(10, 64, 0)],
            revisions: vec![(domain::ChunkPos::new(0, 0), 5)],
            reached: true,
        },
    );
    // The world underfoot changed after the result returned: the
    // path is discarded, a 20-tick cooldown starts, no strike lands.
    let mut changed = tick(11, 0, [0.5, 64.0, 0.5]);
    changed.current_revisions = vec![(domain::ChunkPos::new(0, 0), 6)];
    assert!(runner.on_tick(&steps, &changed).is_empty());
    assert!(!runner.has_path());
    assert_eq!(runner.consecutive_failures(), 0);
    assert!(
        runner
            .on_tick(&steps, &tick(30, 0, [0.5, 64.0, 0.5]))
            .is_empty()
    );
    assert_eq!(
        runner.on_tick(&steps, &tick(31, 0, [0.5, 64.0, 0.5])).len(),
        1
    );
}

#[test]
fn matching_path_revisions_consume_normally() {
    let steps = vec![go_to(10, 64, 0)];
    let mut runner = TaskRunner::installed(1, 0);
    let _ = runner.on_tick(&steps, &tick(10, 0, [0.5, 64.0, 0.5]));
    let _ = runner.on_path_outcome(
        10,
        1,
        PathOutcome::Found {
            waypoints: vec![BlockPos::new(5, 64, 0), BlockPos::new(10, 64, 0)],
            revisions: vec![(domain::ChunkPos::new(0, 0), 5)],
            reached: true,
        },
    );
    let mut current = tick(11, 0, [0.5, 64.0, 0.5]);
    current.current_revisions = vec![(domain::ChunkPos::new(0, 0), 5)];
    let moved = runner.on_tick(&steps, &current);
    assert!(matches!(moved.as_slice(), [RunnerEffect::Move(_)]));

    // A missing current revision also fails closed, without a strike.
    let mut missing = tick(12, 0, [0.5, 64.0, 0.5]);
    missing.current_revisions = Vec::new();
    assert!(runner.on_tick(&steps, &missing).is_empty());
    assert!(!runner.has_path());
    assert_eq!(runner.consecutive_failures(), 0);
}

#[test]
fn follow_moves_toward_target_and_holds_when_close() {
    let player =
        domain::PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1])
            .unwrap();
    let steps = vec![PlanStep::Follow { player_id: player }];
    let mut runner = TaskRunner::installed(1, task_deadline_ticks(0, 10, true));
    assert_eq!(runner.deadline_ticks(), 0);
    let mut input = tick(1, 5000, [0.5, 64.0, 0.5]);
    input.follow = FollowObservation::Online {
        position: [10.5, 64.0, 0.5],
    };
    let request = runner.on_tick(&steps, &input);
    assert_eq!(
        request,
        vec![RunnerEffect::RequestPath {
            generation: 1,
            goal: BlockPos::new(10, 64, 0)
        }]
    );
    let _ = runner.on_path_outcome(
        1,
        1,
        PathOutcome::Found {
            waypoints: vec![BlockPos::new(5, 64, 0)],
            revisions: Vec::new(),
            reached: true,
        },
    );
    let moved = runner.on_tick(&steps, &input);
    assert!(matches!(moved.as_slice(), [RunnerEffect::Move(_)]));
    // Inside follow distance the companion holds and never completes.
    input.position = [7.5, 64.0, 0.5];
    assert!(runner.on_tick(&steps, &input).is_empty());
    // Offline target fails the follow task as world changed.
    input.follow = FollowObservation::Away { offline: true };
    let failed = runner.on_tick(&steps, &input);
    assert_eq!(
        failed,
        vec![RunnerEffect::Finish(TaskState::Failed(
            TaskFailure::WorldChanged
        ))]
    );
}

#[test]
fn partial_path_replans_without_advancing_then_fails_unreachable_at_wall() {
    let steps = vec![go_to(10, 64, 0), go_to(12, 64, 0)];
    let mut runner = TaskRunner::installed(1, 0);
    assert_eq!(
        runner.on_tick(&steps, &tick(1, 0, [0.5, 64.0, 0.5])),
        vec![RunnerEffect::RequestPath {
            generation: 1,
            goal: BlockPos::new(10, 64, 0),
        }]
    );
    assert!(
        runner
            .on_path_outcome(
                1,
                1,
                PathOutcome::Found {
                    waypoints: vec![BlockPos::new(0, 64, 0), BlockPos::new(4, 64, 0)],
                    revisions: Vec::new(),
                    reached: false,
                },
            )
            .is_empty()
    );
    let moved = runner.on_tick(&steps, &tick(2, 0, [0.5, 64.0, 0.5]));
    assert!(matches!(moved.as_slice(), [RunnerEffect::Move(_)]));

    // Exhausting the partial frontier replans immediately instead of advancing step_index.
    let replan = runner.on_tick(&steps, &tick(3, 0, [4.5, 64.0, 0.5]));
    assert_eq!(runner.step_index(), 0);
    assert!(!runner.is_finished());
    assert_eq!(
        replan,
        vec![RunnerEffect::RequestPath {
            generation: 1,
            goal: BlockPos::new(10, 64, 0),
        }]
    );

    // Three consecutive failures at the wall terminate with PathUnreachable.
    assert!(runner.on_path_outcome(3, 1, PathOutcome::Failed).is_empty());
    assert_eq!(
        runner.on_tick(&steps, &tick(23, 0, [4.5, 64.0, 0.5])).len(),
        1
    );
    assert!(
        runner
            .on_path_outcome(23, 1, PathOutcome::Failed)
            .is_empty()
    );
    assert_eq!(
        runner.on_tick(&steps, &tick(43, 0, [4.5, 64.0, 0.5])).len(),
        1
    );
    assert_eq!(
        runner.on_path_outcome(43, 1, PathOutcome::Failed),
        vec![RunnerEffect::Finish(TaskState::Failed(
            TaskFailure::PathUnreachable
        ))]
    );
}

#[test]
fn degenerate_partial_path_counts_as_failure() {
    let steps = vec![go_to(10, 64, 0)];
    let mut runner = TaskRunner::installed(1, 0);
    let _ = runner.on_tick(&steps, &tick(1, 0, [0.5, 64.0, 0.5]));
    assert!(
        runner
            .on_path_outcome(
                1,
                1,
                PathOutcome::Found {
                    waypoints: vec![BlockPos::new(0, 64, 0)],
                    revisions: Vec::new(),
                    reached: false,
                },
            )
            .is_empty()
    );
    assert!(!runner.has_path());
    assert_eq!(runner.consecutive_failures(), 1);
    assert!(
        runner
            .on_tick(&steps, &tick(20, 0, [0.5, 64.0, 0.5]))
            .is_empty()
    );
    assert_eq!(
        runner.on_tick(&steps, &tick(21, 0, [0.5, 64.0, 0.5])).len(),
        1
    );
    assert!(
        runner
            .on_path_outcome(
                21,
                1,
                PathOutcome::Found {
                    waypoints: Vec::new(),
                    revisions: Vec::new(),
                    reached: true,
                },
            )
            .is_empty()
    );
    assert_eq!(runner.consecutive_failures(), 2);
}

#[test]
fn partial_start_waypoint_keeps_failure_count_while_forward_step_resets_it() {
    let steps = vec![go_to(10, 64, 0)];
    let mut runner = TaskRunner::installed(1, 0);
    // Accumulate two failures first.
    let _ = runner.on_tick(&steps, &tick(1, 0, [0.5, 64.0, 0.5]));
    let _ = runner.on_path_outcome(1, 1, PathOutcome::Failed);
    let _ = runner.on_tick(&steps, &tick(21, 0, [0.5, 64.0, 0.5]));
    let _ = runner.on_path_outcome(21, 1, PathOutcome::Failed);
    assert_eq!(runner.consecutive_failures(), 2);

    // Deliver a partial path; consuming waypoints[0] at the start cell does not reset failures.
    let _ = runner.on_tick(&steps, &tick(41, 0, [0.5, 64.0, 0.5]));
    let _ = runner.on_path_outcome(
        41,
        1,
        PathOutcome::Found {
            waypoints: vec![BlockPos::new(0, 64, 0), BlockPos::new(1, 64, 0)],
            revisions: Vec::new(),
            reached: false,
        },
    );
    let moved = runner.on_tick(&steps, &tick(42, 0, [0.5, 64.0, 0.5]));
    assert!(matches!(moved.as_slice(), [RunnerEffect::Move(_)]));
    assert_eq!(runner.consecutive_failures(), 2);

    // Reaching waypoints[1] demonstrates forward progress and resets failures.
    let replan = runner.on_tick(&steps, &tick(43, 0, [1.5, 64.0, 0.5]));
    assert_eq!(runner.consecutive_failures(), 0);
    assert_eq!(
        replan,
        vec![RunnerEffect::RequestPath {
            generation: 1,
            goal: BlockPos::new(10, 64, 0),
        }]
    );
}

#[test]
fn drop_waypoint_requires_vertical_and_grounded_arrival() {
    let steps = vec![go_to(1, 61, 0)];
    let mut runner = TaskRunner::installed(1, 0);
    let _ = runner.on_tick(&steps, &tick(1, 0, [0.45, 64.0, 0.5]));
    let _ = runner.on_path_outcome(
        1,
        1,
        PathOutcome::Found {
            waypoints: vec![BlockPos::new(1, 61, 0)],
            revisions: Vec::new(),
            reached: true,
        },
    );

    // Horizontally inside 0.35 of (1.5, 0.5), but still standing on the upper ledge at y=64.
    let upper = runner.on_tick(&steps, &tick(2, 0, [1.18, 64.0, 0.5]));
    assert!(!runner.is_finished());
    assert!(matches!(upper.as_slice(), [RunnerEffect::Move(_)]));

    // Still falling through the vertical band of the landing waypoint: do not finish early.
    let mut falling = tick(3, 0, [1.5, 61.3, 0.5]);
    falling.velocity = [0.0, -9.6, 0.0];
    falling.on_ground = false;
    let mid_fall = runner.on_tick(&steps, &falling);
    assert!(!runner.is_finished());
    assert!(mid_fall.is_empty());

    // Landed on the lower cell: complete now.
    let done = runner.on_tick(&steps, &tick(4, 0, [1.5, 61.0, 0.5]));
    assert_eq!(done, vec![RunnerEffect::Finish(TaskState::Completed)]);
}
