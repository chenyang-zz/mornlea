use super::*;

/// Startup-frozen task run timeout in minutes (`1..=60`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskTimeoutMinutes(u32);

impl TaskTimeoutMinutes {
    pub const DEFAULT: Self = Self(DEFAULT_TIMEOUT_MINUTES);

    /// Accepts `1..=60` minutes.
    pub fn try_new(minutes: u32) -> Result<Self, ServerError> {
        if (MIN_TIMEOUT_MINUTES..=MAX_TIMEOUT_MINUTES).contains(&minutes) {
            Ok(Self(minutes))
        } else {
            Err(ServerError::InvalidInput {
                field: "task_timeout_minutes",
            })
        }
    }

    pub fn get(self) -> u32 {
        self.0
    }
}

/// Returns the world-tick deadline for Running entry, or `0` (exempt) for follow-tail plans.
/// A zero `timeout_minutes` falls back to `DEFAULT_TIMEOUT_MINUTES`.
pub fn task_deadline_ticks(world_time: u64, timeout_minutes: u32, follow_tail: bool) -> u64 {
    if follow_tail {
        return 0;
    }
    let minutes = if timeout_minutes < 1 {
        DEFAULT_TIMEOUT_MINUTES
    } else {
        timeout_minutes
    };
    world_time.saturating_add(u64::from(minutes).saturating_mul(TICKS_PER_MINUTE))
}

/// Whether a plan ends in a follow step, the only timeout-exempt shape.
pub fn plan_follow_tail(steps: &[PlanStep]) -> bool {
    matches!(steps.last(), Some(PlanStep::Follow { .. }))
}

/// What one runner action submission did, in pass order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunnerSubmission {
    /// Companions whose action was queued for the next tick.
    pub admitted: Vec<CompanionId>,
    /// Companions whose action the ordinary checks refused, with the reason.
    pub refused: Vec<(CompanionId, ServerError)>,
}

/// Path outcome delivered at a tick boundary; unreachable and budget-exhausted both map to `Failed`.
#[derive(Clone, Debug, PartialEq)]
pub enum PathOutcome {
    Found {
        waypoints: Vec<BlockPos>,
        revisions: Vec<(domain::ChunkPos, u64)>,
        /// Whether the final waypoint reached the requested goal rather than a partial frontier.
        reached: bool,
    },
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FollowObservation {
    NotFollow,
    Online {
        position: [f32; 3],
    },
    /// `offline` distinguishes failing the task (offline) from holding position (other dimension).
    Away {
        offline: bool,
    },
}

/// The companion's settled mining progress at this boundary, as the
/// authority mining provider left it after the previous tick. Absent
/// means no active progress (released, cleared, or just settled).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MiningObservation {
    pub target: BlockPos,
    pub observed_block: u16,
    pub progress: f32,
}

/// Settled observations a mine or place step reads at this boundary. The
/// caller fills it only while the current step is a mine or place step;
/// every other step ignores it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InteractionObservation {
    pub approach_goal: BlockPos,
    /// Current block at the target, or `None` while its chunk is not Ready.
    pub target_block: Option<u16>,
    pub mining: Option<MiningObservation>,
    pub mining_completed: bool,
    pub capacity_exceeded: bool,
    pub holds_item: bool,
    pub eye_height: f32,
    pub reach: f32,
}

impl Default for InteractionObservation {
    fn default() -> Self {
        Self {
            approach_goal: BlockPos::new(0, 0, 0),
            target_block: None,
            mining: None,
            mining_completed: false,
            capacity_exceeded: false,
            holds_item: false,
            eye_height: 0.0,
            reach: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunnerTick {
    pub tick: u64,
    pub world_time: u64,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub on_ground: bool,
    pub follow: FollowObservation,
    /// Current chunk revisions around the companion; any missing carried revision fails closed.
    pub current_revisions: Vec<(domain::ChunkPos, u64)>,
    pub interaction: InteractionObservation,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunnerEffect {
    /// At most one request per task is outstanding at any time.
    RequestPath {
        generation: u64,
        goal: BlockPos,
    },
    Move(CompanionAction),
    Interact(CompanionAction),
    StepProgress {
        step_index: usize,
    },
    Finish(TaskState),
}
