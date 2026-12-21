use super::*;

/// A task run timeout frozen at startup, in minutes.
///
/// Only values in `1..=60` construct, the range the Go config loader
/// accepts, so a production install can never carry the unset or an
/// out-of-range value. The value is plain data: once a holder is built
/// from it there is no way to change it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskTimeoutMinutes(u32);

impl TaskTimeoutMinutes {
    /// The Go default used when the config key is absent.
    pub const DEFAULT: Self = Self(DEFAULT_TIMEOUT_MINUTES);

    /// Accepts exactly `1..=60` minutes.
    pub fn try_new(minutes: u32) -> Result<Self, ServerError> {
        if (MIN_TIMEOUT_MINUTES..=MAX_TIMEOUT_MINUTES).contains(&minutes) {
            Ok(Self(minutes))
        } else {
            Err(ServerError::InvalidInput {
                field: "task_timeout_minutes",
            })
        }
    }

    /// The minutes value.
    pub fn get(self) -> u32 {
        self.0
    }
}

/// Deadline for a task entering Running: the entry world time plus the
/// timeout converted to ticks. A follow-tail plan keeps zero, which the
/// expiry check treats as exempt. An unset minute value falls back to
/// the default, matching the Go conversion.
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

/// A path outcome delivered at a tick boundary. Both search failures
/// (unreachable and budget exhausted) share this one failure form,
/// matching the Go runner, which handles them identically.
#[derive(Clone, Debug, PartialEq)]
pub enum PathOutcome {
    /// Ordered waypoints from start toward goal, with the chunk revisions
    /// the search grid carried, for per-tick revalidation.
    Found {
        /// Ordered waypoints from start toward goal.
        waypoints: Vec<BlockPos>,
        /// Chunk revisions carried by the searched grid.
        revisions: Vec<(domain::ChunkPos, u64)>,
        /// Whether the final waypoint reached the requested goal rather than a partial frontier.
        reached: bool,
    },
    /// The search produced no path.
    Failed,
}

/// Follow target observation for one tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FollowObservation {
    /// The current step is not a follow step.
    NotFollow,
    /// The target is online and in the companion's dimension.
    Online { position: [f32; 3] },
    /// The target is offline or in another dimension; `offline` selects
    /// between failing the task (offline) and holding position (other
    /// dimension), matching the Go follow runner.
    Away { offline: bool },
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
    /// Standing cell adjacent to the target the approach paths to.
    pub approach_goal: BlockPos,
    /// Current block at the target, or `None` while its chunk is not Ready.
    pub target_block: Option<u16>,
    /// The companion's settled mining progress.
    pub mining: Option<MiningObservation>,
    /// Whether the authority settled this companion's mine on `target` in the previous tick.
    pub mining_completed: bool,
    /// Whether the saturated product would not fit the companion inventory,
    /// judged by the same resolver the mining provider settles with.
    pub capacity_exceeded: bool,
    /// Whether the companion inventory holds at least one item that places
    /// the planned block.
    pub holds_item: bool,
    /// Eye height above the feet, from the frozen tunables.
    pub eye_height: f32,
    /// Interaction reach, from the frozen tunables.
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

/// Inputs for one runner tick, all read by the caller at the boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct RunnerTick {
    /// Completed-tick count at this boundary.
    pub tick: u64,
    /// Authoritative world time in ticks.
    pub world_time: u64,
    /// Companion position at this boundary.
    pub position: [f32; 3],
    /// Companion velocity at this boundary, in blocks per second.
    pub velocity: [f32; 3],
    /// Whether the companion is currently supported by ground collision.
    pub on_ground: bool,
    /// Follow target observation for the current step.
    pub follow: FollowObservation,
    /// Current revisions of the chunks around the companion, read at
    /// this tick boundary; a carried path revision missing here fails
    /// closed.
    pub current_revisions: Vec<(domain::ChunkPos, u64)>,
    /// Mine/place observations for the current step.
    pub interaction: InteractionObservation,
}

/// One effect the caller applies, in the order returned.
#[derive(Clone, Debug, PartialEq)]
pub enum RunnerEffect {
    /// Ask the runtime to search for a path to this goal. At most one
    /// request per task is outstanding at any time.
    RequestPath { generation: u64, goal: BlockPos },
    /// Submit this single movement action for the companion this tick.
    Move(CompanionAction),
    /// Submit this single mine hold, mine release, or placement action for
    /// the companion this tick.
    Interact(CompanionAction),
    /// A non-final step finished; the stored step index advances.
    StepProgress { step_index: usize },
    /// The task reached a terminal state through the finish path.
    Finish(TaskState),
}
