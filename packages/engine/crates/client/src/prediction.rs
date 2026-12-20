//! The prediction and correction seam's state owner and replay provider.
//!
//! The player prediction state is the immutable projection input the
//! `player-view` projection borrows: the checked confirmed pose, the
//! explicitly attributed predicted pose, the last correction, the finite
//! look ray, the movement intent and the accepted source mining state. It
//! carries no elapsed local time, because authoritative mining progress is
//! never reconstructed from it.
//!
//! `PredictionReplay` owns the replay half: an epoch-scoped journal of
//! pending predicted steps keyed by the admission owner's issued sequence,
//! acknowledge-once authoritative corrections, rejection removal, and the
//! replay of the remaining entries in sequence order from the latest
//! confirmed state. Every step — prediction and replay alike — runs through
//! the frozen F1 numerical kernel (`engine`'s native physics step,
//! the accepted port of the Go integrator), never a locally re-derived
//! integrator: the sweep envelope supplied to the kernel is the caller half
//! of that frozen ABI, mirrored operation-for-operation from the accepted
//! rule. The world facts the ABI needs beside the control — the borrowed
//! collision grid and the body-in-fluid bit — come from the borrowed
//! confirmed world or the legacy caller-supplied grid. World views rebuild
//! bounded grids at each actual step and ray position, without owning a
//! second block mirror. Each step and replay walks the accepted engine
//! raycast kernel along the confirmed and predicted poses' look rays,
//! recording the first target cell each reaches, stamped with the confirmed base's revision; no grid is read
//! outside step time and no hit is ever invented.

use crate::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, ObservationKey, SessionEpoch,
};
use crate::presentation::{Correction, CorrectionReason, FiniteRay, MovementIntent, Pose};
use crate::session::WorldConfirmed;

mod mining;
mod player_state;
mod world;
pub use player_state::PlayerProjectionState;
mod replay;
use domain::{
    BlockPos, Dimension, LookAngles, MiningState, PlayerControl, PlayerControlParts, PlayerState,
};
use engine::native::contracts::raycast::{
    RayBlockMode, RayBox, RayError, RayFluidMode, RayShape, RayWorld,
};
use engine::native::contracts::{
    CollisionGrid, KernelError, PhysicsControls, PhysicsState, PhysicsTuning,
};
use engine::native::physics::PreparedMotion;
use engine::native::raycast::{clip_world, look_direction, ray_segment};
pub use mining::MiningFeedback;
use mining::Swing;
use replay::run::{effective_control, physics_controls, ray_target_grid, ray_target_world};
use world::BorrowedEnvironment;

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

/// The frozen per-frame fixed-step ceiling: one rendered frame may consume at
/// most five predicted steps, the accepted Go predictor's frozen
/// `maxPredictionSteps`. The ceiling-plus-one step rejects with a typed
/// `Capacity` before any journal or state mutation.
pub const MAX_STEPS_PER_FRAME: u16 = 5;

/// The frozen F1 default tuning snapshot, transcribed from the accepted Go
/// `DefaultTunables` values the authoritative server and the accepted
/// predictor step with. No second tuning surface exists on this owner: every
/// prediction and replay step runs with exactly these values.
pub const F1_DEFAULT_TUNING: PhysicsTuning = PhysicsTuning {
    fixed_delta_seconds: 0.05,
    step_height: 0.6,
    walk_speed: 4.3,
    ground_acceleration: 40.0,
    ground_deceleration: 50.0,
    air_acceleration: 8.0,
    jump_speed: 8.4,
    gravity: 32.0,
    terminal_fall_speed: 78.4,
    fluid_gravity: 6.4,
    fluid_sink_speed: 3.0,
    fluid_ascend_speed: 4.0,
    fluid_horizontal_drag: 0.8,
    sprint_speed_multiplier: 1.3,
    sneak_speed_multiplier: 0.3,
};

/// The confirmed-hunger floor below which sprinting never boosts the target
/// speed. The accepted predictor gates its sprint bit by the mirrored hunger
/// with the same threshold as the authority, so a hungry client predicting a
/// sprint and the authority walking it can never diverge step after step.
const HUNGER_SPRINT_FLOOR: u8 = 6;

/// The per-call world facts the frozen F1 step ABI requires beside the
/// control: the borrowed collision grid around the body and the body-in-fluid
/// bit. Legacy grid callers supply these facts directly; the private world
/// adapter derives them from the confirmed mirror at each actual position.
#[derive(Clone, Copy)]
pub struct StepEnvironment<'a> {
    grid: CollisionGrid<'a>,
    body_in_fluid: bool,
}

impl<'a> StepEnvironment<'a> {
    pub fn new(grid: CollisionGrid<'a>, body_in_fluid: bool) -> Self {
        Self {
            grid,
            body_in_fluid,
        }
    }

    pub fn grid(&self) -> &CollisionGrid<'a> {
        &self.grid
    }

    pub fn body_in_fluid(&self) -> bool {
        self.body_in_fluid
    }
}

/// The outcome of one predicted fixed step: the sequence it attests, the
/// attributed predicted pose, the kernel state's velocity and ground bit, and
/// the frozen kernel's clip/step/unknown flags.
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

/// The counts of one authoritative correction: how many pending predictions
/// the acknowledgement confirmed, how many remaining entries the replay
/// re-applied, and whether the correction was an authoritative reset that
/// cleared the journal instead of acknowledging it.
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

/// The attribution key of one removed pending prediction: the epoch and input
/// sequence the audio family's predicted-cue dedup keys carry, so a rejected
/// input cancels its cue attribution exactly once. No cue id or device
/// concept exists on this owner.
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

/// One journaled pending prediction: the sequence the admission owner issued
/// for the step beside the effective control actually stepped — the sprint
/// bit already gated by the confirmed hunger, exactly the input the accepted
/// predictor journals after gating — so replay reproduces the original step
/// bit-for-bit.
#[derive(Clone)]
struct PendingStep {
    mined: Option<(BlockPos, u16)>,
    held: u16,
    sequence: u64,
    control: PlayerControl,
}

/// The latest confirmed authoritative base a replay starts from: the kernel
/// state, the authority's look, mining and hunger, the confirmed revision of
/// the observation that carried it, and whether the authority was ready.
#[derive(Clone)]
struct ConfirmedBase {
    swing: Option<Swing>,
    revision: ConfirmedRevision,
    dimension: Dimension,
    state: PhysicsState,
    look: LookAngles,
    mining: MiningState,
    hunger: u8,
    ready: bool,
}

/// One recorded ray-target hit: the world cell the accepted raycast kernel
/// reached and the confirmed revision of the base whose borrowed grid the
/// hit was observed against. The position is a checked domain block
/// position; no face, distance or block identity is invented here, because
/// the projection seam consumes only the target cell and its source.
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

/// Matches the presentation stride rule without contributing gameplay state.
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

/// The prediction journal and authoritative correction replay owner.
///
/// The journal is this owner's replay state by epoch and sequence — the
/// admission owner's accepted-input journal stays read-only to it and the
/// caller wires each admitted sequence to `predict_step`. Acknowledgement is
/// idempotent-once: a re-delivered observation with the same server tick is
/// a no-op, and a stale tick never rolls anything back. A rejection removes
/// its pending prediction and publishes the removed attribution key. Every
/// mutation of the journal — acknowledgement, rejection, reset — rebuilds
/// the attributed predicted pose by replaying the remaining entries in
/// sequence order from the latest confirmed state through the frozen kernel.
/// A correction from another epoch rejects with `StaleEpoch` before any
/// state changes, so an old epoch can never affect a new one.
#[derive(Clone)]
pub struct PredictionReplay {
    epoch: SessionEpoch,
    limits: ClientLimits,
    confirmed: Option<ConfirmedBase>,
    predicted: Option<PhysicsState>,
    pending: Vec<PendingStep>,
    held: u16,
    swing: Option<Swing>,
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
