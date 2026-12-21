//! Pure mine/place executor transitions, scenario by scenario against
//! the Go interaction runner (`advanceInteractionRunner`,
//! `holdCompanionMining`, `submitCompanionPlacement`,
//! `releaseFinishedMining` in `packages/server/server/companion_interact.go`).
use super::*;
use crate::core::contracts::PlanBlock;

const AT_GOAL: [f32; 3] = [9.5, 0.0, 8.5];

fn target_pos() -> BlockPos {
    BlockPos::new(10, 0, 8)
}

fn goal_pos() -> BlockPos {
    BlockPos::new(9, 0, 8)
}

fn mine() -> PlanStep {
    PlanStep::Mine { x: 10, y: 0, z: 8 }
}

fn place() -> PlanStep {
    PlanStep::Place {
        x: 10,
        y: 0,
        z: 8,
        block: PlanBlock::Dirt,
    }
}

fn observed(tick: u64, position: [f32; 3], interaction: InteractionObservation) -> RunnerTick {
    RunnerTick {
        tick,
        world_time: 0,
        position,
        velocity: [0.0; 3],
        on_ground: true,
        follow: FollowObservation::NotFollow,
        current_revisions: Vec::new(),
        interaction,
    }
}

fn sight(block: Option<u16>) -> InteractionObservation {
    InteractionObservation {
        approach_goal: goal_pos(),
        target_block: block,
        mining: None,
        mining_completed: false,
        capacity_exceeded: false,
        holds_item: true,
        eye_height: 1.62,
        reach: 6.0,
    }
}

fn mining(observed_block: u16, progress: f32) -> Option<MiningObservation> {
    Some(MiningObservation {
        target: target_pos(),
        observed_block,
        progress,
    })
}

/// Drives the approach: request toward the adjacent goal, deliver a
/// one-cell path, then the arrival tick switches to interaction
/// without submitting anything.
fn approached(steps: &[PlanStep], runner: &mut TaskRunner) {
    let request = runner.on_tick(steps, &observed(1, AT_GOAL, sight(Some(3))));
    assert_eq!(
        request,
        vec![RunnerEffect::RequestPath {
            generation: 1,
            goal: goal_pos()
        }]
    );
    let _ = runner.on_path_outcome(
        1,
        1,
        PathOutcome::Found {
            waypoints: vec![goal_pos()],
            revisions: Vec::new(),
            reached: true,
        },
    );
    assert!(
        runner
            .on_tick(steps, &observed(2, AT_GOAL, sight(Some(3))))
            .is_empty(),
        "the arrival tick submits no action"
    );
    assert!(runner.interaction_ready());
}

#[test]
fn mine_step_paths_to_the_adjacent_cell_before_holding() {
    let steps = vec![mine()];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    let hold = runner.on_tick(&steps, &observed(3, AT_GOAL, sight(Some(3))));
    assert_eq!(
        hold,
        vec![RunnerEffect::Interact(CompanionAction::MineHold {
            target: target_pos()
        })]
    );
    // The interaction phase never asks for another path.
    let mut progressing = sight(Some(3));
    progressing.mining = mining(3, 0.2);
    let again = runner.on_tick(&steps, &observed(4, AT_GOAL, progressing));
    assert_eq!(
        again,
        vec![RunnerEffect::Interact(CompanionAction::MineHold {
            target: target_pos()
        })]
    );
}

#[test]
fn mine_completion_needs_progress_evidence_else_world_changed() {
    let steps = vec![mine()];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    for step in 1..=4u64 {
        let mut progressing = sight(Some(3));
        progressing.mining = mining(3, step as f32 * 0.2);
        let _ = runner.on_tick(&steps, &observed(2 + step, AT_GOAL, progressing));
    }
    let mut completed = sight(Some(0));
    completed.mining_completed = true;
    let done = runner.on_tick(&steps, &observed(9, AT_GOAL, completed));
    assert_eq!(done, vec![RunnerEffect::Finish(TaskState::Completed)]);

    let mut one_tick = TaskRunner::installed(1, 0);
    approached(&steps, &mut one_tick);
    let mut instant = sight(Some(0));
    instant.mining_completed = true;
    assert_eq!(
        one_tick.on_tick(&steps, &observed(3, AT_GOAL, instant)),
        vec![RunnerEffect::Finish(TaskState::Completed)]
    );

    let mut other = TaskRunner::installed(1, 0);
    approached(&steps, &mut other);
    let removed = other.on_tick(&steps, &observed(3, AT_GOAL, sight(Some(0))));
    assert_eq!(
        removed,
        vec![RunnerEffect::Finish(TaskState::Failed(
            TaskFailure::WorldChanged
        ))]
    );
}

#[test]
fn mine_progress_regression_fails_world_changed() {
    let steps = vec![mine()];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    let mut progressing = sight(Some(2));
    progressing.mining = mining(2, 0.1);
    let _ = runner.on_tick(&steps, &observed(3, AT_GOAL, progressing));
    let mut replaced = sight(Some(3));
    replaced.mining = mining(3, 0.2);
    assert_eq!(
        runner.on_tick(&steps, &observed(4, AT_GOAL, replaced)),
        vec![RunnerEffect::Finish(TaskState::Failed(
            TaskFailure::WorldChanged
        ))]
    );
}

#[test]
fn saturated_mine_without_capacity_fails_inventory_full() {
    let steps = vec![mine()];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    let mut saturated = sight(Some(3));
    saturated.mining = mining(3, 1.0);
    // Capacity still available: keep holding (the settlement retries).
    assert_eq!(
        runner.on_tick(&steps, &observed(3, AT_GOAL, saturated)),
        vec![RunnerEffect::Interact(CompanionAction::MineHold {
            target: target_pos()
        })]
    );
    saturated.capacity_exceeded = true;
    assert_eq!(
        runner.on_tick(&steps, &observed(4, AT_GOAL, saturated)),
        vec![RunnerEffect::Finish(TaskState::Failed(
            TaskFailure::InventoryFull
        ))]
    );
}

#[test]
fn advancing_past_a_mine_step_releases_the_hold() {
    let steps = vec![mine(), PlanStep::GoTo { x: 9, y: 0, z: 8 }];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    let mut last = sight(Some(3));
    last.mining = mining(3, 0.8);
    let _ = runner.on_tick(&steps, &observed(3, AT_GOAL, last));
    let mut completed = sight(Some(0));
    completed.mining_completed = true;
    let advanced = runner.on_tick(&steps, &observed(4, AT_GOAL, completed));
    assert_eq!(
        advanced,
        vec![
            RunnerEffect::StepProgress { step_index: 1 },
            RunnerEffect::Interact(CompanionAction::MineRelease),
        ]
    );
}

#[test]
fn unready_target_chunk_waits_without_judgement() {
    let steps = vec![mine()];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    assert!(
        runner
            .on_tick(&steps, &observed(3, AT_GOAL, sight(None)))
            .is_empty()
    );
    assert!(!runner.is_finished());
}

#[test]
fn place_submits_once_in_reach_and_completes_on_observed_block() {
    let steps = vec![place()];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    assert_eq!(
        runner.on_tick(&steps, &observed(3, AT_GOAL, sight(Some(0)))),
        vec![RunnerEffect::Interact(CompanionAction::Place {
            target: target_pos(),
            block: 3
        })]
    );
    assert_eq!(
        runner.on_tick(&steps, &observed(4, AT_GOAL, sight(Some(3)))),
        vec![RunnerEffect::Finish(TaskState::Completed)]
    );
}

#[test]
fn place_out_of_reach_waits_without_submitting() {
    let steps = vec![place()];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    let mut short = sight(Some(0));
    short.reach = 0.5;
    assert!(
        runner
            .on_tick(&steps, &observed(3, AT_GOAL, short))
            .is_empty()
    );
    assert!(!runner.is_finished());
}

#[test]
fn place_failure_reasons_follow_go() {
    let steps = vec![place()];
    let mut occupied = TaskRunner::installed(1, 0);
    approached(&steps, &mut occupied);
    assert_eq!(
        occupied.on_tick(&steps, &observed(3, AT_GOAL, sight(Some(2)))),
        vec![RunnerEffect::Finish(TaskState::Failed(
            TaskFailure::WorldChanged
        ))]
    );
    let mut empty = TaskRunner::installed(1, 0);
    approached(&steps, &mut empty);
    let mut without = sight(Some(0));
    without.holds_item = false;
    assert_eq!(
        empty.on_tick(&steps, &observed(3, AT_GOAL, without)),
        vec![RunnerEffect::Finish(TaskState::Failed(
            TaskFailure::InventoryFull
        ))]
    );
}

#[test]
fn timeout_during_mine_still_times_out() {
    let steps = vec![mine()];
    let mut runner = TaskRunner::installed(1, 1200);
    approached(&steps, &mut runner);
    let mut late = observed(3, AT_GOAL, sight(Some(3)));
    late.interaction.mining = None;
    late.world_time = 1200;
    assert_eq!(
        runner.on_tick(&steps, &late),
        vec![RunnerEffect::Finish(TaskState::TimedOut)]
    );
}

#[test]
fn restored_interaction_restarts_from_the_approach() {
    let steps = vec![PlanStep::GoTo { x: 9, y: 0, z: 8 }, mine()];
    let mut runner = TaskRunner::restored(1, 1, 0);
    assert!(!runner.interaction_ready());
    // Even with sim progress visible, a restored step re-approaches.
    let mut visible = sight(Some(3));
    visible.mining = mining(3, 0.6);
    assert_eq!(
        runner.on_tick(&steps, &observed(1, AT_GOAL, visible)),
        vec![RunnerEffect::RequestPath {
            generation: 1,
            goal: goal_pos()
        }]
    );
}

#[test]
fn interaction_goal_order_and_fallback_follow_go() {
    // Only +Z at the same layer stands: -X, +X and -Z feet are solid.
    let world = |pos: BlockPos| -> Option<u16> {
        if pos.y() < 0 {
            return Some(2);
        }
        if pos.y() == 0
            && (pos == BlockPos::new(9, 0, 8)
                || pos == BlockPos::new(11, 0, 8)
                || pos == BlockPos::new(10, 0, 7))
        {
            return Some(2);
        }
        Some(0)
    };
    assert_eq!(
        interaction_goal(target_pos(), world),
        BlockPos::new(10, 0, 9)
    );
    // Same layer first, -X before +X.
    assert_eq!(
        interaction_goal(target_pos(), |pos| Some(if pos.y() < 0 { 2 } else { 0 })),
        goal_pos()
    );
    // Nothing stands (everything unready): the +X sentinel.
    assert_eq!(
        interaction_goal(target_pos(), |_| None),
        BlockPos::new(11, 0, 8)
    );
}

#[test]
fn upper_layer_wins_over_lower_when_the_same_layer_is_blocked() {
    // -X column: solid up to y=0, so (9,1,8) stands one layer up.
    // +X column: solid only at y=-2, so (11,-1,8) stands one layer down.
    // -Z and +Z columns are solid throughout. No same-layer cell stands
    // (-X feet solid, +X has no support), so Go picks dy=+1 before dy=-1.
    let world = |pos: BlockPos| -> Option<u16> {
        match (pos.x(), pos.z()) {
            (9, 8) => Some(if pos.y() <= 0 { 2 } else { 0 }),
            (11, 8) => Some(if pos.y() == -2 { 2 } else { 0 }),
            (10, 7) | (10, 9) => Some(2),
            _ => Some(if pos.y() < -2 { 2 } else { 0 }),
        }
    };
    assert_eq!(
        interaction_goal(target_pos(), world),
        BlockPos::new(9, 1, 8)
    );
}

fn grid_from_block_at(block_at: impl Fn(BlockPos) -> u16) -> PathGrid {
    use engine::native::contracts::pathfind::PathCell;

    let origin = PathCell { x: 8, y: -3, z: 6 };
    let size = [5u32, 7u32, 5u32];
    let mut blocks = Vec::with_capacity((size[0] * size[1] * size[2]) as usize);
    for lx in 0..size[0] as i32 {
        for lz in 0..size[2] as i32 {
            for ly in 0..size[1] as i32 {
                blocks.push(block_at(BlockPos::new(
                    origin.x + lx,
                    origin.y + ly,
                    origin.z + lz,
                )));
            }
        }
    }
    PathGrid::try_new(
        origin,
        size,
        blocks.into_boxed_slice(),
        world_path_table(),
        Vec::new(),
    )
    .unwrap()
}

#[test]
fn interaction_goal_skips_non_solid_support_and_falls_back_to_wadeable_water() {
    use engine::native::contracts::pathfind::PathCell;

    let dry_world = |pos: BlockPos| -> u16 {
        if pos == BlockPos::new(9, -1, 8) {
            27
        } else if pos == BlockPos::new(11, -1, 8) {
            84
        } else if pos == BlockPos::new(10, -1, 7) {
            62
        } else if pos.y() < 0 {
            2
        } else {
            0
        }
    };
    let dry_goal = interaction_goal(target_pos(), |pos| Some(dry_world(pos)));
    assert_eq!(dry_goal, BlockPos::new(10, 0, 9));
    let dry_grid = grid_from_block_at(dry_world);
    assert!(engine::native::pathfind::is_standing(
        &dry_grid,
        PathCell {
            x: dry_goal.x(),
            y: dry_goal.y(),
            z: dry_goal.z(),
        }
    ));

    let water_world = |pos: BlockPos| -> u16 {
        if pos.y() < -1 {
            2
        } else if pos.y() == -1 {
            27
        } else {
            0
        }
    };
    let water_goal = interaction_goal(target_pos(), |pos| Some(water_world(pos)));
    assert_eq!(water_goal, BlockPos::new(9, -1, 8));
    let water_grid = grid_from_block_at(water_world);
    assert!(engine::native::pathfind::is_standing(
        &water_grid,
        PathCell {
            x: water_goal.x(),
            y: water_goal.y(),
            z: water_goal.z(),
        }
    ));
}

fn mine_twice(first: (u16, f32), second: (u16, f32)) -> Vec<RunnerEffect> {
    let steps = vec![mine()];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    let mut seen = sight(Some(3));
    seen.mining = mining(first.0, first.1);
    let _ = runner.on_tick(&steps, &observed(3, AT_GOAL, seen));
    let mut next = sight(Some(3));
    next.mining = mining(second.0, second.1);
    runner.on_tick(&steps, &observed(4, AT_GOAL, next))
}

#[test]
fn changed_required_ticks_fail_world_changed_without_regression() {
    let world_changed = vec![RunnerEffect::Finish(TaskState::Failed(
        TaskFailure::WorldChanged,
    ))];
    assert_eq!(mine_twice((2, 0.1), (3, 0.2)), world_changed);
    assert_eq!(mine_twice((2, 0.1), (3, 0.4)), world_changed);
    assert_eq!(
        mine_twice((2, 0.1), (2, 0.2)),
        vec![RunnerEffect::Interact(CompanionAction::MineHold {
            target: target_pos()
        })]
    );
}

fn emptied_after(elapsed: u32, completed: bool) -> Vec<RunnerEffect> {
    let steps = vec![mine()];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    let mut seen = sight(Some(3));
    seen.mining = mining(3, elapsed as f32 * 0.2);
    let _ = runner.on_tick(&steps, &observed(3, AT_GOAL, seen));
    let mut emptied = sight(Some(0));
    emptied.mining_completed = completed;
    runner.on_tick(&steps, &observed(4, AT_GOAL, emptied))
}

#[test]
fn emptied_target_completes_only_with_completion_receipt() {
    let world_changed = vec![RunnerEffect::Finish(TaskState::Failed(
        TaskFailure::WorldChanged,
    ))];
    assert_eq!(emptied_after(2, false), world_changed);
    assert_eq!(emptied_after(4, false), world_changed);
    assert_eq!(
        emptied_after(4, true),
        vec![RunnerEffect::Finish(TaskState::Completed)]
    );
}

#[test]
fn a_second_place_step_approaches_its_own_target_first() {
    let second_goal = BlockPos::new(12, 0, 5);
    let steps = vec![
        place(),
        PlanStep::Place {
            x: 13,
            y: 0,
            z: 5,
            block: PlanBlock::Dirt,
        },
    ];
    let mut runner = TaskRunner::installed(1, 0);
    approached(&steps, &mut runner);
    assert_eq!(
        runner.on_tick(&steps, &observed(3, AT_GOAL, sight(Some(0)))),
        vec![RunnerEffect::Interact(CompanionAction::Place {
            target: target_pos(),
            block: 3
        })]
    );
    assert_eq!(
        runner.on_tick(&steps, &observed(4, AT_GOAL, sight(Some(3)))),
        vec![RunnerEffect::StepProgress { step_index: 1 }]
    );
    // The second step starts from its own approach: no inherited
    // in-position state, so it paths before any placement.
    let mut next = sight(Some(0));
    next.approach_goal = second_goal;
    assert_eq!(
        runner.on_tick(&steps, &observed(5, AT_GOAL, next)),
        vec![RunnerEffect::RequestPath {
            generation: 1,
            goal: second_goal
        }]
    );
    assert!(!runner.interaction_ready());
}

#[test]
fn partial_path_on_mine_and_place_never_enters_interaction_ready() {
    for step in [mine(), place()] {
        let steps = vec![step];
        let mut runner = TaskRunner::installed(1, 0);
        let req1 = runner.on_tick(&steps, &observed(1, [0.5, 0.0, 8.5], sight(Some(3))));
        assert_eq!(
            req1,
            vec![RunnerEffect::RequestPath {
                generation: 1,
                goal: goal_pos(),
            }]
        );
        let delivered = runner.on_path_outcome(
            1,
            1,
            PathOutcome::Found {
                waypoints: vec![BlockPos::new(0, 0, 8), BlockPos::new(4, 0, 8)],
                revisions: Vec::new(),
                reached: false,
            },
        );
        assert!(delivered.is_empty());
        let moved = runner.on_tick(&steps, &observed(2, [0.5, 0.0, 8.5], sight(Some(3))));
        assert!(matches!(moved.as_slice(), [RunnerEffect::Move(_)]));
        assert!(!runner.interaction_ready());

        let replan = runner.on_tick(&steps, &observed(3, [4.5, 0.0, 8.5], sight(Some(3))));
        assert_eq!(
            replan,
            vec![RunnerEffect::RequestPath {
                generation: 1,
                goal: goal_pos(),
            }]
        );
        assert!(!runner.interaction_ready());

        let _ = runner.on_path_outcome(
            3,
            1,
            PathOutcome::Found {
                waypoints: vec![BlockPos::new(4, 0, 8), goal_pos()],
                revisions: Vec::new(),
                reached: true,
            },
        );
        let approach = runner.on_tick(&steps, &observed(4, [4.5, 0.0, 8.5], sight(Some(3))));
        assert!(matches!(approach.as_slice(), [RunnerEffect::Move(_)]));
        assert!(!runner.interaction_ready());
        assert!(
            runner
                .on_tick(&steps, &observed(5, AT_GOAL, sight(Some(3))))
                .is_empty()
        );
        assert!(runner.interaction_ready());
    }
}
