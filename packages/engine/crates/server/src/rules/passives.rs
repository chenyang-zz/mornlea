//! Passive lifecycle: spawn admission, the priority chain, grazing,
//! temptation and deathless removal.
//!
//! This provider owns the [`RulePhase::PassiveStepDeaths`] batch. One call
//! advances the whole passive set for one tick in the frozen Go order
//! (`advancePassives` plus the death settle that follows it in
//! `packages/server/sim/entity/entity.go`): resident admission, at most one
//! spawn candidate, movement, graze events, then death settlement.
//!
//! Mirrored Go rows, each cited at its site:
//!
//! - `packages/server/sim/entity/passive_spawn.go` (`advancePassiveSpawn`,
//!   `passiveSpawnColumnSpot`, `passiveNearLimitExceeded`): overworld daytime
//!   anchors only, the global cap 32 as the cheapest precondition, one derived
//!   candidate per tick, the shared integer-derived radius 24..48 column, a
//!   grass-supported two-air column, the local cap of 6 passives inside a
//!   player's 48-block radius, the candidate hash id with the 64-rehash
//!   budget, and the `fresh` newborn that skips its first movement tick.
//! - `packages/server/sim/entity/passive.go` (`passiveStepInput`,
//!   `advancePassiveMovement`, `passiveIdleLookTarget`, `RestorePassive`,
//!   `settlePassiveDeaths`, `turnYawToward`, `outsideHomeNeighborhood`): the
//!   priority chain submerged dry-turn, shoreline avoidance, flee 60, graze
//!   freeze, wheat temptation, idle look, wander; movement through the same F1
//!   physics kernels as players with the home-neighborhood rollback and the
//!   fall-out removal; restore admission that re-anchors home and zeroes every
//!   transient; death settled once with no late resurrection.
//! - `packages/server/sim/entity/passive_tempt.go` (`passiveTemptTarget`):
//!   wheat in the authoritative selected hotbar slot within 8 blocks
//!   inclusive, nearest holder first with the ascending-session tie, the 2.5
//!   stop distance.
//! - `packages/server/sim/entity/passive_graze.go`
//!   (`advancePassiveGrazeOne`, `tryStartPassiveGraze`,
//!   `settlePassiveGraze`): the 20-tick event counting the trigger tick, the
//!   support/ready aborts, and the single-cell grass-to-dirt settlement.
//! - `packages/server/updates/sampler.go` (`PassiveGrazeHit`,
//!   `SplitMix64`, `HostileCandidateHash`): the 1-in-600 roll under salt
//!   `0x51ab3e4d07c3f291` and the candidate hash chain.
//! - `packages/shared/core/day_phase.go` and `season.go`
//!   (`EffectiveDayPhaseAt`, `DayArcTicks`, `YearPhaseAt`): the only seasonal
//!   day-phase path, mirrored wholesale; `phaseIsDay` in
//!   `packages/server/sim/entity/hostile.go` pins the daytime window.
//! - `packages/shared/physics/step.go`, `collision.go`, `submersion.go` and
//!   `types.go` (`StepWithTunables`, `stepSweepBounds`, `stepPrismFor`,
//!   `encodeStepInput`, `SubmersionFlagsWithTunables`,
//!   `BlockCollisionBoxes`): the kernel-facing sweep, prism, grid and
//!   submersion mirrors, identical in shape to the accepted player-motion
//!   plumbing.
//!
//! Deliberate boundaries. Graze settlement commits through the accepted
//! system-transaction entry under [`SystemRule::PassiveGraze`]; the overlay's
//! observation-backed reads stand in for the whole-chunk readiness gate the
//! serial reducer owns together with chunk acquisition. Death settlement owns
//! the fixed beef loot beside the terminal record; fall-out removal stays
//! lootless. Damage entry, flee triggering and melee belong to the combat
//! nodes; this provider consumes the flee lane the aux carries.

use domain::items::{ITEM_RAW_BEEF, ITEM_WHEAT};
use domain::{
    BlockPos, ChunkPos, Dimension, FiniteVec3, LookAngles, MotionState, MotionStateParts,
    SurvivalState, SurvivalStateParts,
};
use engine::native::contracts::physics::{MobMoveInput, PhysicsState};
use storage::{ItemStack, PassiveMob};

use crate::core::actor_motion::{DEFAULT_BODY_HEIGHT, step_mob, submersion_state};
use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockWrite, ChunkKey,
    DropBatch, DropSource, EnvironmentState, PhaseReport, RuleCall, RuleEffect, RulePhase,
    ServerError, SessionKey, SystemRule,
};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::environment::effective_day_phase_at;

// -- Frozen numeric contract (`passive.go`, `passive_spawn.go`,
// `passive_tempt.go`, `passive_graze.go`, `packages/server/updates/sampler.go`).
// Each value is locked by the Go boundary tests; none scales with world size.

/// Global passive cap (`maxPassives`, `passive.go`).
const MAX_PASSIVES: u64 = 32;
/// Flee duration after one effective hit (`passiveFleeDurationTicks`). The
/// damage entry that arms the lane belongs to the combat nodes; the frozen
/// duration lives beside the chain that consumes and aborts on it.
#[allow(dead_code)]
const FLEE_DURATION_TICKS: u16 = 60;
/// Idle-look horizontal radius (`passiveIdleLookRadius`).
const IDLE_LOOK_RADIUS: f32 = 6.0;
/// Bounded turn per tick (`passiveIdleLookMaxTurn`).
const MAX_TURN: f32 = 0.2;
/// Wander heading segment length (`passiveWanderSegmentTicks`).
const WANDER_SEGMENT_TICKS: u64 = 40;
/// Motion stop before the body enters fluid (`passiveWaterLookaheadBlocks`).
const WATER_LOOKAHEAD: f32 = 1.5;
/// Second-block dry probe (`passiveDryProbeOffsetBlocks`).
const DRY_PROBE_OFFSET_BLOCKS: i32 = 2;
/// Temptation radius, boundary inclusive (`passiveTemptRadius`).
const TEMPT_RADIUS: f32 = 8.0;
/// Squared stop distance (`passiveTemptStopDistance` 2.5, squared in place).
const TEMPT_STOP_SQ: f32 = 2.5 * 2.5;
/// Graze event duration including the trigger tick
/// (`passiveGrazeDurationTicks`).
const GRAZE_DURATION_TICKS: u16 = 20;
/// Graze roll salt (`PassiveGrazeRollSalt`, `packages/server/updates/sampler.go`).
const GRAZE_SALT: u64 = 0x51ab_3e4d_07c3_f291;
/// Graze roll denominator (`PassiveGrazePeriodTicks`).
const GRAZE_PERIOD: u64 = 600;
/// Passives allowed within one active player's near radius
/// (`maxPassivesNearPlayer`, `passive_spawn.go`).
const NEAR_CAP: u64 = 6;
/// Near-radius in blocks (`maxPassivesNearRadius`).
const NEAR_RADIUS: f32 = 48.0;
/// Minimum candidate column distance (`hostileSpawnMinRadius`, the shared
/// window `passive_spawn.go` reuses).
const SPAWN_MIN_RADIUS: i64 = 24;
/// Rehash budget for a conflicting candidate id (`passiveSpawnMaxRehashes`).
const SPAWN_REHASH_BUDGET: u64 = 64;
/// Full health (Horizon Cow max health, `storage::passive::MAX_HEALTH`).
const MAX_HEALTH: u8 = 10;

// -- World constants mirrored from the frozen Go tables.

/// Lowest world Y, inclusive (`core.MinY`, `packages/shared/core/pos.go`).
const MIN_Y: i32 = -64;
/// Highest world Y, exclusive (`core.MaxY`).
const MAX_Y: i32 = 320;
/// Air (`core.AirID`, `packages/shared/core/block.go`).
const AIR: u16 = 0;
/// Grass support (`core.GrassID`).
const GRASS: u16 = 4;
/// Settlement product (`core.DirtID`).
const DIRT: u16 = 3;
/// Fluid range (`core.IsFluid`, `packages/shared/core/fluid.go`).
const FLUID_FIRST: u16 = 27;
const FLUID_LAST: u16 = 34;

// -- Physics mirrors (`packages/shared/physics/types.go`, `collision.go`).

/// Ground support probe (`GroundProbe`).
const GROUND_PROBE: f32 = 1e-4;

/// Probe order fixed to +Z, +X, -Z, -X (`passiveDryProbeOffsets`, `passive.go`);
/// full ordered enumeration keeps selection deterministic.
const DRY_PROBE_OFFSETS: [(i32, i32); 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];

/// The batch entry: exactly the [`RulePhase::PassiveStepDeaths`] batch shape
/// advances the lifecycle; every other shape refuses without effect. Counting:
/// `examined` adds one derived spawn candidate plus each active resident once
/// per pass (movement, graze); `applied` counts staged effects; `rejected`
/// counts candidates refused after derivation; `carried` is always zero
/// because nothing carries between ticks.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    run_with_snow(ctx, None, call)
}

/// The serial reducer's batch entry: the body is identical to the public
/// legacy entry, plus the retained Snow book's three touch points — resident
/// registration after spawn and before movement, per-resident capture after
/// each accepted step, and the death-side tracker forget. The public `run`
/// keeps the exact book-less observable behavior.
pub(crate) fn run_with_snow(
    ctx: &mut TickContext<'_>,
    mut snow: Option<&mut PassiveSnowBook>,
    call: RuleCall<'_>,
) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::PassiveStepDeaths
        || call.actor.is_some()
        || call.command.is_some()
        || call.internal.is_some()
    {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    // The tick-start environment snapshot names the seed, clock and tunables
    // this batch consumes; a missing snapshot is a reducer sequencing bug,
    // refused before any staging so a failed batch leaves nothing behind.
    let environment = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "passive lifecycle snapshot",
        })?;
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    admit_residents(ctx, &mut report, snow.as_deref_mut())?;
    advance_spawn(ctx, &environment, &mut report, snow.as_deref_mut())?;
    // Every current resident registers after spawn and before movement —
    // fresh newborns and graze-frozen cows included, so the retained book owns
    // the whole resident set from its first tick. The movement loop reuses the
    // same resident snapshot with no second collection.
    let keys = resident_keys(ctx);
    if let Some(book) = snow.as_deref_mut() {
        register_snow_residents(ctx, book, &keys)?;
    }
    for key in keys {
        advance_movement(ctx, key, &environment, &mut report, snow.as_deref_mut())?;
        report.examined += 1;
    }
    for key in resident_keys(ctx) {
        advance_graze(ctx, key, &environment, &mut report)?;
        report.examined += 1;
    }
    settle_deaths(ctx, &mut report, snow)?;
    Ok(report)
}

// ---------------------------------------------------------------------
// Retained passive Snow capture (the retained mirror of the source row)
// ---------------------------------------------------------------------

// ---------------------------------------------------------------------
// Residents and admission
// ---------------------------------------------------------------------

// ---------------------------------------------------------------------
// Spawn admission (`advancePassiveSpawn`, `passive_spawn.go`)
// ---------------------------------------------------------------------

// ---------------------------------------------------------------------
// Movement (`advancePassiveMovement` and `passiveStepInput`, `passive.go`)
// ---------------------------------------------------------------------

// -- Temptation and idle look (`passive_tempt.go`, `passive.go`).

// -- Water safety probes (`passive.go`, cited per row).

// ---------------------------------------------------------------------
// Grazing (`advancePassiveGrazeOne`, `passive_graze.go`)
// ---------------------------------------------------------------------

// ---------------------------------------------------------------------
// Death settlement (`settlePassiveDeaths`, `passive.go`)
// ---------------------------------------------------------------------

// ---------------------------------------------------------------------
// Staging helpers
// ---------------------------------------------------------------------

// ---------------------------------------------------------------------
// Pure mirrors, each citing its Go row.
// ---------------------------------------------------------------------

/// `Sampler.SplitMix64` (`packages/server/updates/sampler.go`), the shared
/// integer hash primitive of every random face.
fn splitmix64(x: u64) -> u64 {
    let mut x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Foot block of a body position (`blockPosOf`, `packages/server/sim/entity/hostile.go`).
fn block_of(position: [f32; 3]) -> BlockPos {
    BlockPos::new(
        position[0].floor() as i32,
        position[1].floor() as i32,
        position[2].floor() as i32,
    )
}

fn is_fluid(block: u16) -> bool {
    (FLUID_FIRST..=FLUID_LAST).contains(&block)
}

mod snow;
pub(crate) use self::snow::{PassiveSnowBook, settle_snow};
use self::snow::{capture_passive_snow, register_snow_residents};
mod spawning;
use self::spawning::{admit_residents, advance_spawn, resident_keys};
mod movement;
use self::movement::{Pose, active_players, advance_movement, horizontal_distance_sq};
mod grazing;
use self::grazing::advance_graze;
mod deaths;
use self::deaths::{
    settle_deaths, stage_dead, stage_newborn_runtime, stage_passive, stage_runtime,
};
