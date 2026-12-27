//! Pure companion task runner transitions.

use domain::{BlockPos, CompanionId, TaskFailure, TaskState};
use engine::native::contracts::pathfind::PathGrid;

use super::actor_navigation::{DescentSteer, descent_steer, waypoint_arrived, world_path_table};
pub use super::actor_navigation::{WAYPOINT_ARRIVAL_RADIUS, WAYPOINT_VERTICAL_TOLERANCE};
use super::contracts::{CompanionAction, PlanBlock, PlanStep, ServerError};

mod observations;
pub use observations::{
    FollowObservation, InteractionObservation, MiningObservation, PathOutcome, RunnerEffect,
    RunnerSubmission, RunnerTick, TaskTimeoutMinutes, plan_follow_tail, task_deadline_ticks,
};
mod interaction;
mod navigation;
use navigation::{AIR_BLOCK, drifted, within_follow_distance};
pub use navigation::{
    interaction_goal, move_toward, plan_block_id, standing_cell, within_interaction_reach,
};
mod pathfinding;
pub use pathfinding::{
    CompanionPathOutcome, CompanionPathRequest, CompanionRunnerOutput, build_path_grid,
};

pub const TICKS_PER_MINUTE: u64 = 1200;
pub const DEFAULT_TIMEOUT_MINUTES: u32 = 10;
pub const PATH_REPLAN_COOLDOWN_TICKS: u64 = 20;
pub const MAX_CONSECUTIVE_PATH_FAILURES: u32 = 3;
pub const FOLLOW_DISTANCE_BLOCKS: f32 = 4.0;
pub const FOLLOW_REPLAN_DRIFT_BLOCKS: f32 = 2.0;

pub const MIN_TIMEOUT_MINUTES: u32 = 1;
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
            && waypoint_arrived(position, velocity, on_ground, self.waypoints[self.waypoint])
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
            mine_block: 0,
            mining_held: false,
        }
    }

    /// Restores step index and deadline with a full failure budget; mine/place steps restart from approach.
    pub fn restored(generation: u64, step_index: usize, deadline_ticks: u64) -> Self {
        Self {
            step_index,
            ..Self::installed(generation, deadline_ticks)
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn step_index(&self) -> usize {
        self.step_index
    }

    /// Stamped deadline in world ticks; zero means exempt.
    pub fn deadline_ticks(&self) -> u64 {
        self.deadline_ticks
    }

    pub fn has_path(&self) -> bool {
        self.path.is_some()
    }

    pub fn path_outstanding(&self) -> bool {
        self.outstanding
    }

    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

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

    /// Advances the task by one tick, checking expiry before movement and releasing stale mining holds.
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
                    self.interact_step = Some(self.step_index);
                    self.interaction_ready = false;
                    self.mine_progress = 0.0;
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

    fn fail(&mut self, reason: TaskFailure) -> Vec<RunnerEffect> {
        self.finished = true;
        vec![RunnerEffect::Finish(TaskState::Failed(reason))]
    }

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
