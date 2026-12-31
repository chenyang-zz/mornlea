use crate::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, ObservationKey, SessionEpoch,
};
use crate::presentation::{Correction, CorrectionReason, FiniteRay, MovementIntent, Pose};
use crate::session::WorldConfirmed;

mod mining;
mod player_state;
pub(crate) mod queries;
mod world;
pub use player_state::{PlayerProjectionParts, PlayerProjectionState};
pub use queries::{CrosshairTarget, TargetedBlock, query_camera_pullback, query_crosshair_target};
mod replay;
use domain::mining::DEFAULT_EYE_HEIGHT;
use domain::{
    BlockPos, Dimension, LocomotionState, LookAngles, MiningState, PlayerControl, PlayerPose,
    PlayerState,
};
use engine::native::contracts::physics::{
    MoveLocomotion, MovePose, PhysicsState, PhysicsTuning, PlayerMoveInput,
};
use engine::native::contracts::raycast::{
    RayBlockMode, RayError, RayFluidMode, RayShape, RayWorld,
};
use engine::native::physics::step_player_world;
use engine::native::raycast::{clip_world, look_direction, ray_segment};
pub use mining::MiningFeedback;
use mining::{AdvanceInput, PredictedMining};
use replay::run::ray_target_world;
use world::{BorrowedEnvironment, StepInput};

/// One accepted prediction journal observation, keyed by epoch and local
/// sequence. A rejected input removes its pending entry; an acknowledged one
/// confirms exactly once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JournalEntry {
    epoch: SessionEpoch,
    sequence: u64,
    acknowledged: bool,
}

impl JournalEntry {
    pub fn try_new(
        epoch: SessionEpoch,
        sequence: u64,
        acknowledged: bool,
    ) -> Result<Self, ClientError> {
        if sequence == 0 {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            epoch,
            sequence,
            acknowledged,
        })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn acknowledged(&self) -> bool {
        self.acknowledged
    }
}

pub const MAX_STEPS_PER_FRAME: u16 = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepWitness {
    sequence: u64,
    pose: Pose,
    velocity: [f32; 3],
    on_ground: bool,
    clipped: [bool; 3],
    used_step: bool,
    hit_unknown: bool,
}

impl StepWitness {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn pose(&self) -> &Pose {
        &self.pose
    }

    pub fn velocity(&self) -> [f32; 3] {
        self.velocity
    }

    pub fn on_ground(&self) -> bool {
        self.on_ground
    }

    pub fn clipped(&self) -> [bool; 3] {
        self.clipped
    }

    pub fn used_step(&self) -> bool {
        self.used_step
    }

    pub fn hit_unknown(&self) -> bool {
        self.hit_unknown
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CorrectionWitness {
    acknowledged: usize,
    replayed: usize,
    reset: bool,
}

impl CorrectionWitness {
    pub fn try_new(acknowledged: usize, replayed: usize, reset: bool) -> Result<Self, ClientError> {
        Ok(Self {
            acknowledged,
            replayed,
            reset,
        })
    }

    pub fn acknowledged(&self) -> usize {
        self.acknowledged
    }

    pub fn replayed(&self) -> usize {
        self.replayed
    }

    pub fn reset(&self) -> bool {
        self.reset
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RejectedPrediction {
    epoch: SessionEpoch,
    sequence: u64,
}

impl RejectedPrediction {
    pub fn try_new(epoch: SessionEpoch, sequence: u64) -> Result<Self, ClientError> {
        if sequence == 0 {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self { epoch, sequence })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }
}

#[derive(Clone)]
struct PendingStep {
    mined: Option<(BlockPos, u16)>,
    tool_slot: domain::HotbarSlot,
    held: u16,
    mining_active: bool,
    mining_mode: domain::mining::MiningMode,
    sequence: u64,
    control: PlayerControl,
    bow_drawing: bool,
    post_position: [f32; 3],
    post_fall_distance: f32,
}

#[derive(Clone)]
struct ConfirmedBase {
    mining_base: PredictedMining,
    revision: ConfirmedRevision,
    dimension: Dimension,
    state: PhysicsState,
    locomotion: LocomotionState,
    fall_distance: f32,
    look: LookAngles,
    mining: MiningState,
    hunger: u8,
    health: u8,
    ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayTarget {
    position: BlockPos,
    source_revision: ConfirmedRevision,
}

impl RayTarget {
    pub fn try_new(
        position: BlockPos,
        source_revision: ConfirmedRevision,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            position,
            source_revision,
        })
    }

    pub fn position(&self) -> BlockPos {
        self.position
    }

    pub fn source_revision(&self) -> ConfirmedRevision {
        self.source_revision
    }
}

#[derive(Clone, Copy, Default)]
struct SnowStride {
    position: Option<[f32; 3]>,
    travel: f32,
}

impl SnowStride {
    fn observe(&mut self, state: PhysicsState, foot_block: Option<u16>) -> bool {
        let previous = self.position.replace(state.position);
        let Some(previous) = previous else {
            return false;
        };
        let dx = state.position[0] - previous[0];
        let dz = state.position[2] - previous[2];
        let horizontal = f64::from(dx * dx + dz * dz).sqrt() as f32;
        if horizontal > 8.0 || !state.on_ground {
            return false;
        }
        self.travel += horizontal;
        if self.travel < 0.8 {
            return false;
        }
        self.travel = 0.0;
        foot_block.is_some_and(|block| (85..=88).contains(&block))
    }
}

#[derive(Clone)]
pub struct PredictionReplay {
    epoch: SessionEpoch,
    limits: ClientLimits,
    confirmed: Option<ConfirmedBase>,
    predicted: Option<PhysicsState>,
    predicted_locomotion: Option<LocomotionState>,
    predicted_fall_distance: Option<f32>,
    pending: Vec<PendingStep>,
    selected_slot: domain::HotbarSlot,
    held: u16,
    mining_mode: domain::mining::MiningMode,
    has_arrows: bool,
    container_open: bool,
    mining: PredictedMining,
    issued_high_water: u64,
    admitted_high_water: u64,
    last_acknowledged: u64,
    last_server_tick: u64,
    correction: Option<Correction>,
    frame_steps: u16,
    confirmed_target: Option<RayTarget>,
    predicted_target: Option<RayTarget>,
    snow_stride: SnowStride,
    snow_cues: Vec<u64>,
    snow_sampled: bool,
}

#[cfg(test)]
#[path = "prediction/world_tests.rs"]
mod world_tests;
