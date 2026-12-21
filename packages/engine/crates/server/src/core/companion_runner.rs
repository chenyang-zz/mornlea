//! Pure companion task runner transitions.
//!
//! The runner is a value state machine: it receives the current tick, the
//! world time, the companion pose and any path outcome delivered at this
//! tick boundary, and returns effects for the caller to apply. It never
//! waits, spawns threads, reads a clock, or touches authority state, so
//! the same inputs always produce the same effects. Pending path work and
//! its deferral live with the runtime caller; this module only decides.
//!
//! The numbers mirror the Go runner one to one: a task deadline is the
//! world time at Running entry plus the timeout minutes converted at
//! 1200 ticks per minute, a follow-tail plan keeps a zero deadline and
//! never expires, path replans wait a fixed 20-tick cooldown, and the
//! third consecutive path failure ends the task as path unreachable.
//!
//! Mine and place steps run through the same runner in plan step order,
//! mirroring the Go interaction runner one to one: the companion first
//! paths to a standing cell adjacent to the target with the go_to movement
//! semantics, then the interaction phase holds mining or submits one
//! placement per tick and judges completion only from settled authority
//! observations. The block rules themselves (reach ray, mineability, break
//! timing, product crediting, placement validity and debit) stay with the
//! authority mining and placement providers; this module never reimplements
//! them, it only decides which action to submit and how to read the result.

use domain::{BlockPos, CompanionId, TaskFailure, TaskState};
use engine::native::contracts::pathfind::PathGrid;

use super::contracts::{CompanionAction, PlanBlock, PlanStep, ServerError};

mod observations;
pub use observations::{
    FollowObservation, InteractionObservation, MiningObservation, PathOutcome, RunnerEffect,
    RunnerSubmission, RunnerTick, TaskTimeoutMinutes, plan_follow_tail, task_deadline_ticks,
};
mod interaction;
mod navigation;
use navigation::{AIR_BLOCK, arrived, drifted, within_follow_distance};
pub(crate) use navigation::{DescentSteer, descent_steer, waypoint_arrived};
pub use navigation::{
    interaction_goal, move_toward, plan_block_id, standing_cell, within_interaction_reach,
};
mod pathfinding;
pub(crate) use pathfinding::world_path_table;
pub use pathfinding::{
    CompanionPathOutcome, CompanionPathRequest, CompanionRunnerOutput, build_path_grid,
};

/// World ticks in one minute at the fixed 20 ticks per second rate.
pub const TICKS_PER_MINUTE: u64 = 1200;
/// Default timeout minutes when the frozen value carries the unset form.
pub const DEFAULT_TIMEOUT_MINUTES: u32 = 10;
/// Fixed cooldown between path replans, in ticks.
pub const PATH_REPLAN_COOLDOWN_TICKS: u64 = 20;
/// Consecutive path failures that end a task as path unreachable.
pub const MAX_CONSECUTIVE_PATH_FAILURES: u32 = 3;
/// Horizontal distance within which a follower holds position.
pub const FOLLOW_DISTANCE_BLOCKS: f32 = 4.0;
/// Follower path goal drift, in blocks, that discards the current path.
pub const FOLLOW_REPLAN_DRIFT_BLOCKS: f32 = 2.0;
/// Horizontal arrival radius around a waypoint centre, in blocks.
pub const WAYPOINT_ARRIVAL_RADIUS: f32 = 0.35;
/// Vertical arrival tolerance around a waypoint's standing height, in blocks.
pub const WAYPOINT_VERTICAL_TOLERANCE: f32 = 0.5;

/// Smallest accepted task timeout, in minutes (Go `ValidateTaskTimeoutMinutes`).
pub const MIN_TIMEOUT_MINUTES: u32 = 1;
/// Largest accepted task timeout, in minutes (Go `ValidateTaskTimeoutMinutes`).
pub const MAX_TIMEOUT_MINUTES: u32 = 60;

#[derive(Clone, Debug, PartialEq)]
struct ActivePath {
    waypoints: Vec<BlockPos>,
    revisions: Vec<(domain::ChunkPos, u64)>,
    waypoint: usize,
    reached: bool,
}

impl ActivePath {
    fn advance_arrived(
        &mut self,
        position: [f32; 3],
        velocity: [f32; 3],
        on_ground: bool,
    ) -> (bool, Option<BlockPos>) {
        let mut made_progress = false;
        while self.waypoint < self.waypoints.len()
            && arrived(position, velocity, on_ground, self.waypoints[self.waypoint])
        {
            if self.reached || self.waypoint > 0 {
                made_progress = true;
            }
            self.waypoint += 1;
        }
        (made_progress, self.waypoints.get(self.waypoint).copied())
    }
}

/// Per-task runner state. It is created when a task enters Running (or
/// restored from its stored form) and dropped when the task finishes, so
/// failure counters never leak into the next task.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskRunner {
    generation: u64,
    step_index: usize,
    deadline_ticks: u64,
    path: Option<ActivePath>,
    consecutive_failures: u32,
    replan_at: Option<u64>,
    outstanding: bool,
    follow_goal: Option<BlockPos>,
    finished: bool,
    interact_step: Option<usize>,
    interaction_ready: bool,
    mine_progress: f32,
    mine_last_delta: f32,
    mine_block: u16,
    mining_held: bool,
}

impl TaskRunner {
    /// Fresh state for a task entering Running with its stamped deadline.
    pub fn installed(generation: u64, deadline_ticks: u64) -> Self {
        Self {
            generation,
            step_index: 0,
            deadline_ticks,
            path: None,
            consecutive_failures: 0,
            replan_at: None,
            outstanding: false,
            follow_goal: None,
            finished: false,
            interact_step: None,
            interaction_ready: false,
            mine_progress: 0.0,
            mine_last_delta: 0.0,
            mine_block: 0,
            mining_held: false,
        }
    }

    /// State restored from a stored running task: step index and deadline
    /// carry over, while the failure budget starts full and a mine or place
    /// step restarts from its approach, matching the Go restore discipline.
    pub fn restored(generation: u64, step_index: usize, deadline_ticks: u64) -> Self {
        Self {
            step_index,
            ..Self::installed(generation, deadline_ticks)
        }
    }

    /// The generation this runner serves; stale deliveries are discarded.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Current step index within the installed plan.
    pub fn step_index(&self) -> usize {
        self.step_index
    }

    /// Stamped deadline in world ticks; zero means exempt.
    pub fn deadline_ticks(&self) -> u64 {
        self.deadline_ticks
    }

    /// Whether the runner currently holds a usable path.
    pub fn has_path(&self) -> bool {
        self.path.is_some()
    }

    /// Whether a path request is currently outstanding.
    pub fn path_outstanding(&self) -> bool {
        self.outstanding
    }

    /// Consecutive path failures recorded for this task.
    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    /// Whether this runner already produced a terminal effect.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Whether the current mine or place step finished its approach and is
    /// in the interaction phase.
    pub fn interaction_ready(&self) -> bool {
        self.interaction_ready && self.interact_step == Some(self.step_index)
    }

    /// Applies one path outcome delivered at a tick boundary. Outcomes
    /// for another generation, or with nothing outstanding, are discarded
    /// without touching the failure budget.
    pub fn on_path_outcome(
        &mut self,
        tick: u64,
        generation: u64,
        outcome: PathOutcome,
    ) -> Vec<RunnerEffect> {
        if self.finished || generation != self.generation || !self.outstanding {
            return Vec::new();
        }
        self.outstanding = false;
        match outcome {
            PathOutcome::Found {
                waypoints,
                revisions,
                reached,
            } if !waypoints.is_empty() && (reached || waypoints.len() >= 2) => {
                self.path = Some(ActivePath {
                    waypoints,
                    revisions,
                    waypoint: 0,
                    reached,
                });
                self.replan_at = None;
                Vec::new()
            }
            PathOutcome::Found { .. } | PathOutcome::Failed => {
                self.path = None;
                self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                if self.consecutive_failures >= MAX_CONSECUTIVE_PATH_FAILURES {
                    self.finished = true;
                    vec![RunnerEffect::Finish(TaskState::Failed(
                        TaskFailure::PathUnreachable,
                    ))]
                } else {
                    self.replan_at = Some(tick.saturating_add(PATH_REPLAN_COOLDOWN_TICKS));
                    Vec::new()
                }
            }
        }
    }

    /// Clears an outstanding request without recording a failure, used
    /// when the tick-boundary grid was not ready and the search was
    /// deferred before it ever ran.
    pub fn defer_outstanding(&mut self) {
        self.outstanding = false;
    }

    /// Advances the task by one tick. Expiry is judged first, before any
    /// movement, matching the Go tick order. A mining hold left behind by a
    /// step the task has moved past is released in the same pass.
    pub fn on_tick(&mut self, steps: &[PlanStep], input: &RunnerTick) -> Vec<RunnerEffect> {
        let mut effects = self.advance(steps, input);
        self.release_finished_mining(steps, &mut effects);
        effects
    }

    fn advance(&mut self, steps: &[PlanStep], input: &RunnerTick) -> Vec<RunnerEffect> {
        if self.finished {
            return Vec::new();
        }
        if self.deadline_ticks != 0 && input.world_time >= self.deadline_ticks {
            self.finished = true;
            self.path = None;
            return vec![RunnerEffect::Finish(TaskState::TimedOut)];
        }
        let Some(step) = steps.get(self.step_index) else {
            return Vec::new();
        };
        let interaction = matches!(step, PlanStep::Mine { .. } | PlanStep::Place { .. });
        let goal = match step {
            PlanStep::GoTo { x, y, z } => BlockPos::new(*x, *y, *z),
            PlanStep::Follow { .. } => match self.follow_goal_for(input) {
                Ok(goal) => goal,
                Err(effects) => return effects,
            },
            PlanStep::Mine { .. } | PlanStep::Place { .. } => {
                if self.interact_step != Some(self.step_index) {
                    // A new interaction step (or a leftover from an earlier
                    // one): its interaction memory starts over from the
                    // approach.
                    self.interact_step = Some(self.step_index);
                    self.interaction_ready = false;
                    self.mine_progress = 0.0;
                    self.mine_last_delta = 0.0;
                    self.mine_block = 0;
                }
                if self.interaction_ready {
                    return self.interact(steps, step, input);
                }
                input.interaction.approach_goal
            }
        };
        let is_follow = matches!(step, PlanStep::Follow { .. });
        if self.outstanding {
            return Vec::new();
        }
        // Every tick revalidates the carried path against the current
        // settled window before any waypoint is consumed: a missing or
        // changed revision discards the path and starts the fixed
        // cooldown, without counting a path failure.
        if self.path.is_some() && !self.path_still_valid(input) {
            self.path = None;
            self.follow_goal = None;
            self.replan_at = Some(input.tick.saturating_add(PATH_REPLAN_COOLDOWN_TICKS));
            return Vec::new();
        }
        if self.path.is_none() {
            if self.replan_at.is_some_and(|at| input.tick < at) {
                return Vec::new();
            }
            self.outstanding = true;
            if is_follow {
                self.follow_goal = Some(goal);
            }
            return vec![RunnerEffect::RequestPath {
                generation: self.generation,
                goal,
            }];
        }
        let (made_progress, next_target) = self
            .path
            .as_mut()
            .expect("active path checked above")
            .advance_arrived(input.position, input.velocity, input.on_ground);
        if made_progress {
            self.consecutive_failures = 0;
        }
        let Some(target) = next_target else {
            let reached = self.path.take().is_some_and(|active| active.reached);
            self.follow_goal = None;
            if is_follow || !reached {
                self.outstanding = true;
                if is_follow {
                    self.follow_goal = Some(goal);
                }
                return vec![RunnerEffect::RequestPath {
                    generation: self.generation,
                    goal,
                }];
            }
            if interaction {
                // The approach reached the adjacent standing cell. No
                // action is submitted on this tick; the interaction starts
                // on the next one, keeping the one-tick observation lag.
                self.interaction_ready = true;
                self.replan_at = None;
                return Vec::new();
            }
            return self.advance_step(steps);
        };
        match navigation::steer_toward(input.position, input.velocity, input.on_ground, target) {
            Some(action) => vec![RunnerEffect::Move(action)],
            None => Vec::new(),
        }
    }

    /// Marks the current step done: a non-final step reports progress and
    /// the final one completes the task.
    fn advance_step(&mut self, steps: &[PlanStep]) -> Vec<RunnerEffect> {
        self.step_index += 1;
        if self.step_index >= steps.len() {
            self.finished = true;
            return vec![RunnerEffect::Finish(TaskState::Completed)];
        }
        vec![RunnerEffect::StepProgress {
            step_index: self.step_index,
        }]
    }

    /// Ends the task with a failure reason through the finish path.
    fn fail(&mut self, reason: TaskFailure) -> Vec<RunnerEffect> {
        self.finished = true;
        vec![RunnerEffect::Finish(TaskState::Failed(reason))]
    }

    /// Whether the carried path may still be used: the waypoint cursor
    /// must be inside the path and every carried chunk revision must be
    /// present with the same value in the current window.
    fn path_still_valid(&self, input: &RunnerTick) -> bool {
        let Some(active) = &self.path else {
            return false;
        };
        if active.waypoint >= active.waypoints.len() {
            return false;
        }
        active.revisions.iter().all(|(chunk, revision)| {
            input
                .current_revisions
                .iter()
                .any(|(current, value)| current == chunk && value == revision)
        })
    }

    /// Resolves the dynamic follow goal for this tick, or the effects
    /// that end or hold the task when there is no goal to chase.
    fn follow_goal_for(&mut self, input: &RunnerTick) -> Result<BlockPos, Vec<RunnerEffect>> {
        match input.follow {
            FollowObservation::Online { position } => {
                if within_follow_distance(input.position, position) {
                    self.path = None;
                    self.follow_goal = None;
                    return Err(Vec::new());
                }
                let goal = standing_cell(position);
                if self.path.is_some()
                    && self
                        .follow_goal
                        .is_some_and(|known| drifted(known, position))
                {
                    // The target moved on: drop the stale path and let the
                    // caller search again toward the current goal.
                    self.path = None;
                    self.follow_goal = Some(goal);
                }
                Ok(goal)
            }
            FollowObservation::Away { offline: true } => {
                self.finished = true;
                self.path = None;
                Err(vec![RunnerEffect::Finish(TaskState::Failed(
                    TaskFailure::WorldChanged,
                ))])
            }
            FollowObservation::Away { offline: false } | FollowObservation::NotFollow => {
                self.path = None;
                self.follow_goal = None;
                Err(Vec::new())
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod interaction_tests;
