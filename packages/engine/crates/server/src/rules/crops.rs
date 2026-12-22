//! Actor trampling of farmland and snow-layer footprints.
//!
//! This provider owns the two batch phases that run after movement and before
//! random sampling in the frozen tick order (`Trample` then `SnowFootprint`,
//! the same write region Go reaches through `SettleTramples` and
//! `SettleSnowFootprints` in `packages/server/sim/entity/tick.go`: after
//! subscription reconciliation, before the random tick). Mirrored Go rows,
//! each cited at its site:
//!
//! - `packages/server/sim/entity/trample.go` (`noteTrampleLanding`): a
//!   player's landing edge — airborne the previous authority tick, grounded
//!   this tick, the same judgment as fall damage — collects every support-
//!   layer cell its collision box horizontally covers. The support layer sits
//!   at `floor(y - 1e-4)` (`physics.GroundProbe`, the existing ground-probe
//!   tolerance, reused so trample and physics read the same scale), the half
//!   width is `physics.PlayerWidth`/2 = 0.3, and coverage is strict
//!   (positive-measure) intersection, so at most a 2x2 column overlap is
//!   collected, enumerated X outer then Z with append-only staging.
//! - The same file (`settleTrampleCell`): settlement reads fresh, so a cell
//!   an earlier candidate already reverted reads as non-farmland and passes —
//!   same-cell duplicates settle exactly once regardless of order. A bare
//!   cell reverts farmland to dirt through the accepted transaction and MUST
//!   NOT mint a drop; a crop cell consumes the crop drop-capacity permitting,
//!   and a full drop budget abandons the whole cell silently (the
//!   `RejectDropCapacity`-shaped all-or-nothing of
//!   `TestTrampleCapacityFailureKeepsCellIntact`).
//! - The same file (`commitTrample`): the crop-bearing path commits two
//!   ordered single writes — ground revert first, crop removal second — and
//!   only a fully landed pair lets the prepared drop commit. The second-write
//!   refusal is the frozen exceptional fault row: ground→dirt stands while
//!   the crop and the drop stay uncommitted, silently. That outcome is why
//!   this path is an ordered stage and never one all-or-nothing transaction.
//! - `packages/server/sim/entity/snow_footprint.go` (`noteSnowFootprint`,
//!   `settleSnowFootprints`): players and passives share one mechanism. Each
//!   grounded tick accumulates the actor's horizontal travel; crossing the
//!   0.6-block stride samples the foot cell (`blockPosOf`, floor of each
//!   component — deliberately without the ground-probe subtraction, because
//!   the entity stands inside the snow-layer cell above its support).
//!   Airborne ticks accumulate nothing and reset nothing, the last sampled
//!   cell is remembered until the actor leaves it, and one call registers at
//!   most one cell, so an entity writes at most one cell per tick. Settlement
//!   reads fresh and lowers one tier (tier 1 shatters to air) through the
//!   accepted transaction, silently skipping non-snow, unobserved and
//!   refused cells.
//!
//! Actual source-player landing capture runs after native motion and fall settlement,
//! before Safe and late death. Its private fixed batch travels with the exclusive
//! source player book and settles copied coordinates here in the original write region.
//! The legacy public collector excludes those sessions and retains its fixture contract
//! for other players. Every settlement reads fresh, preserving duplicate idempotence.
//! Actual source players retain an inline travel/cell tracker and at most eight copied
//! Snow candidates in their exclusive book. Capture precedes Safe/death; reset clears
//! only the tracker, and fresh late settlement preserves original coordinates.
//! Legacy collection excludes actual source players. The per-tick generic schedule
//! retains source-disabled fixture behavior; passive Snow integration remains open.
//! Snow settlement follows trample settlement and precedes random sampling, so a
//! reverted cell is no longer farmland when the sampler visits it.
//!
//! Environmental plant removal owns its exact output policy. The accepted
//! world transaction settles the crop write and output batch together; the
//! preceding ground write remains independently committed on a crop fault.

use std::collections::BTreeMap;

use domain::{BlockPos, Dimension, FiniteVec3};
use storage::ItemStack;

use super::harvest;
use crate::core::actor_placement::TRAMPLE_CELLS_PER_PLAYER;
use crate::core::contracts::MAX_PLAYERS;
use crate::core::contracts::{
    ActorKey, ActorLifecycle, BlockObservation, BlockWrite, DropBatch, DropSource, PhaseReport,
    Resource, RuleCall, RulePhase, ServerError, SystemRule,
};
use crate::core::state::TickContext;

/// One tick's captured source trample candidates: every live source player
/// contributes at most one landing worth of support cells.
pub(crate) const SOURCE_TRAMPLE_CAPACITY: usize = MAX_PLAYERS as usize * TRAMPLE_CELLS_PER_PLAYER;
/// One tick's captured source Snow candidates: the per-player tracker admits
/// at most one fresh cell per tick.
pub(crate) const SOURCE_SNOW_CAPACITY: usize = MAX_PLAYERS as usize;
const _: () = assert!(SOURCE_TRAMPLE_CAPACITY >= MAX_PLAYERS as usize * TRAMPLE_CELLS_PER_PLAYER);
const _: () = assert!(SOURCE_SNOW_CAPACITY >= MAX_PLAYERS as usize);

/// Air cell (`core.AirID`, `packages/shared/core/block.go`).
const AIR: u16 = 0;

/// Dirt, the trampled farmland's revert target (`core.DirtID`).
const DIRT: u16 = 3;

/// Dry farmland (`core.FarmlandDryID`).
const FARMLAND_DRY: u16 = 35;

/// Wet farmland (`core.FarmlandWetID`).
const FARMLAND_WET: u16 = 36;

/// Mature wheat (`core.WheatStage7ID`).
const WHEAT_MATURE: u16 = 44;

/// First snow-layer form (`core.SnowLayer1BlockID`).
const SNOW_LAYER_FIRST: u16 = 85;

/// Last snow-layer form (`core.SnowLayer4BlockID`).
const SNOW_LAYER_LAST: u16 = 88;

/// Ground-support probe tolerance (`physics.GroundProbe`,
/// `packages/shared/physics/types.go`): keeps a foot at an exact block top on
/// the support block below.
const GROUND_PROBE: f32 = 1e-4;

/// Player half width (`physics.PlayerWidth`/2 = 0.3): at most two columns per
/// axis are strictly covered.
const HALF_WIDTH: f32 = 0.3;

/// Horizontal travel that triggers one footprint sample
/// (`snowFootprintStride`, `packages/server/sim/entity/snow_footprint.go`).
const SNOW_STRIDE: f32 = 0.6;

/// Reports whether a block number is dry or wet farmland (`core.IsFarmland`,
/// `packages/shared/core/farming.go`).
fn is_farmland(block: u16) -> bool {
    (FARMLAND_DRY..=FARMLAND_WET).contains(&block)
}

/// Reports whether a block number is any crop stage — wheat, potato or
/// carrot (`core.IsCrop`, `packages/shared/core/farming.go`; 45 is the solid
/// workbench between the ranges).
fn is_crop(block: u16) -> bool {
    (37..=44).contains(&block) || (46..=53).contains(&block) || (54..=61).contains(&block)
}

/// One collected footprint candidate cell. Collection records geometry only
/// (`tramplePendingCell` / `snowFootprintCell`): whether the cell is
/// farmland or snow is decided by the settlement's fresh reads, and the
/// dimension travels with the position because a bare `BlockPos` cannot name
/// one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FootprintCell {
    pub dimension: Dimension,
    pub pos: BlockPos,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrampleCandidate {
    pub cell: FootprintCell,
    pub fall_distance: f32,
}

const TRAMPLE_SALT: u64 = 0x7a4d_0e1b_5f2c_8a91;

/// Settlement outcome of one trample candidate's [`commit_trample`], the
/// three-way shape of the Go `commitTrample` bool plus its ground-first
/// side effect:
///
/// - `Complete`: both writes and the prepared crop output landed.
/// - `GroundOnly`: the ground revert landed but the crop write was refused —
///   the frozen second-write fault row. Ground→dirt stands; the crop and the
///   drop stay uncommitted; nothing surfaces to the caller (Go returns
///   `false` and discards the prepared drop batch).
/// - `Refused`: nothing committed; the whole cell is abandoned silently.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrampleCommit {
    Complete,
    GroundOnly,
    Refused,
}

/// The frozen batch entry for both footprint phases.
///
/// Actual source trample candidates arrive through the private source book; legacy
/// footprints use a caller-owned schedule. This entry stages no work, like the other
/// batch entries. Any other shape retains the shared no-effect refusal.
pub fn run(_ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if (!matches!(call.phase, RulePhase::Trample | RulePhase::SnowFootprint))
        || call.actor.is_some()
        || call.command.is_some()
        || call.internal.is_some()
    {
        return Ok(PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0,
        });
    }
    Ok(PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    })
}

/// Legacy trample body: collects landing edges of staged active players outside actual
/// source sessions in slice order and settles the whole pending batch, then clears the
/// pending buffer (never carried across ticks, like Go `settleTramples`).
///
/// Each candidate is examined with fresh reads, so a candidate whose ground
/// an earlier candidate in the same batch already reverted reads as
/// non-farmland and passes — the dual-landing idempotence. `examined` counts
/// collected candidates, `applied` counts candidates whose ground revert
/// committed (including the second-write fault row, where the ground revert
/// is the part that stands), `carried` stays zero because the batch never
/// splits, and `rejected` stays zero: trampling has no refusal channel, only
/// silent skips (`settleTrampleCell`).
pub fn settle_tramples(
    schedule: &mut FootprintSchedule,
    ctx: &mut TickContext<'_>,
) -> Result<PhaseReport, ServerError> {
    if ctx.read().environment().is_none() {
        return Err(ServerError::InvalidInput {
            field: "environment",
        });
    }
    collect_trample_landings(schedule, ctx);
    let cells = std::mem::take(&mut schedule.trample_pending);
    let mut applied = 0usize;
    for candidate in &cells {
        if settle_trample_cell(ctx, candidate) {
            applied += 1;
        }
    }
    Ok(PhaseReport {
        examined: cells.len(),
        applied,
        carried: 0,
        rejected: 0,
    })
}

/// Collects legacy landing edges in slice order, excluding actual source sessions
/// (`noteTrampleLanding`, called on the same edge as fall damage). The
/// post-motion pose supplies the landed position; the pre-step snapshot
/// supplies the airborne prior tick. Candidates append X outer then Z inner,
/// at most 2x2 cells per actor.
fn collect_trample_landings(schedule: &mut FootprintSchedule, ctx: &TickContext<'_>) {
    let view = ctx.read();
    for actor in view.actors() {
        if actor.lifecycle != ActorLifecycle::Active || !actor.motion.on_ground() {
            continue;
        }
        let ActorKey::Player(session) = actor.key else {
            // Only players trample farmland; passives graze it (Go collects
            // landing edges in the player advance loop only).
            continue;
        };
        if ctx.source_player_death_deferred(session) {
            continue;
        }
        let Some(pre) = view.pre_step_motion(actor.key) else {
            // No certified pre-step pose: the landing edge cannot be judged.
            continue;
        };
        if pre.on_ground() {
            continue;
        }
        let fall_distance = ctx.landed_fall_distance(actor.key).unwrap_or_else(|| {
            (pre.position().get()[1] - actor.motion.position().get()[1]).max(0.0)
        });
        append_covered_cells(
            &mut schedule.trample_pending,
            actor.dimension,
            actor.motion.position().get(),
            fall_distance,
        );
    }
}

/// Appends every strictly covered support-layer cell of one landed position,
/// the `noteTrampleLanding` geometry: support Y at `floor(y - 1e-4)`, column
/// overlap `floor(x - 0.3) ..= ceil(x + 0.3) - 1` (zero-measure edge contact
/// excluded), X outer then Z inner.
fn append_covered_cells(
    out: &mut Vec<TrampleCandidate>,
    dimension: Dimension,
    position: [f32; 3],
    fall_distance: f32,
) {
    let support_y = (position[1] - GROUND_PROBE).floor() as i32;
    let first_x = (position[0] - HALF_WIDTH).floor() as i32;
    let last_x = (position[0] + HALF_WIDTH).ceil() as i32 - 1;
    let first_z = (position[2] - HALF_WIDTH).floor() as i32;
    let last_z = (position[2] + HALF_WIDTH).ceil() as i32 - 1;
    for x in first_x..=last_x {
        for z in first_z..=last_z {
            out.push(TrampleCandidate {
                cell: FootprintCell {
                    dimension,
                    pos: BlockPos::new(x, support_y, z),
                },
                fall_distance,
            });
        }
    }
}

/// Settles copied source candidates in order through the existing fresh-cell transactions.
/// Environment and capacity refusal precede all reads; actor eligibility belongs to capture.
pub(crate) fn settle_captured_tramples(
    cells: &[TrampleCandidate],
    ctx: &mut TickContext<'_>,
) -> Result<PhaseReport, ServerError> {
    if ctx.read().environment().is_none() {
        return Err(ServerError::InvalidInput {
            field: "environment",
        });
    }
    if cells.len() > SOURCE_TRAMPLE_CAPACITY {
        return Err(ServerError::Capacity {
            resource: Resource::TrampleCells,
            limit: SOURCE_TRAMPLE_CAPACITY,
            observed: cells.len(),
        });
    }
    let mut applied = 0;
    for candidate in cells {
        if settle_trample_cell(ctx, candidate) {
            applied += 1;
        }
    }
    Ok(PhaseReport {
        examined: cells.len(),
        applied,
        carried: 0,
        rejected: 0,
    })
}

fn trample_passes(ctx: &TickContext<'_>, candidate: &TrampleCandidate) -> bool {
    if candidate.fall_distance <= 0.5 {
        return false;
    }
    let Some(environment) = ctx.read().environment() else {
        return false;
    };
    let roll = crate::rules::random_blocks::roll(
        environment.seed,
        ctx.read().tick(),
        candidate.cell.dimension,
        candidate.cell.pos,
        TRAMPLE_SALT,
    );
    let roll_float = ((roll >> 40) as f32) / ((1_u32 << 24) as f32);
    roll_float < candidate.fall_distance - 0.5
}

/// Settles one trample candidate with fresh reads (`settleTrampleCell`).
/// Returns whether the ground revert committed — the part of the settlement
/// that stands even on the second-write fault row.
fn settle_trample_cell(ctx: &mut TickContext<'_>, candidate: &TrampleCandidate) -> bool {
    let cell = &candidate.cell;
    let Some(ground) = ctx.read().observation(cell.dimension, cell.pos) else {
        // Unobserved (unloaded or unready) cell: silently skipped, the Go
        // `!ready` arm.
        return false;
    };
    if !is_farmland(ground.block) {
        // Already settled this tick, or never farmland: the idempotence that
        // makes same-cell duplicates settle exactly once.
        return false;
    }
    if !trample_passes(ctx, candidate) {
        return false;
    }
    let Some(crop_pos) = cell
        .pos
        .y()
        .checked_add(1)
        .map(|y| BlockPos::new(cell.pos.x(), y, cell.pos.z()))
    else {
        return false;
    };
    let crop = ctx.read().observation(cell.dimension, crop_pos);
    let Some(crop) = crop.filter(|observed| is_crop(observed.block)) else {
        // Bare farmland: revert to dirt through the accepted transaction; the
        // conversion itself MUST NOT mint a drop.
        return commit_trample(ctx, ground, None) == TrampleCommit::Complete;
    };
    commit_trample(ctx, ground, Some(crop)) != TrampleCommit::Refused
}

/// Commits one trample candidate's block writes as an ordered stage, the
/// exact `commitTrample` shape: the ground revert commits first, then the crop
/// removal and prepared output settle in one bounded transaction.
///
/// The crop-bearing path deliberately does not use one all-or-nothing
/// two-write transaction: the frozen second-write fault row requires that a
/// refused crop write leave the ground→dirt revert standing with the crop and
/// the drop uncommitted, which is exactly what the Go source's sequential
/// `SetBlock` pair produces (`commitTrample` returns `false` after the ground
/// `recordChange`, discarding the prepared drop batch). The batch body calls
/// this right after its fresh reads, so the stage runs atomically per write;
/// the fault row is reached when a crop basis captured before an interleaving
/// same-tick write fails validation at commit — the exposure window the
/// source's collect-then-settle split exists for.
///
/// A ground-write refusal abandons the whole cell (`Refused`, Go's ground arm
/// with nothing recorded); an unregistered replacement is unreachable for the
/// frozen constants and maps to the same silent abandonment.
pub fn commit_trample(
    ctx: &mut TickContext<'_>,
    ground: BlockObservation,
    crop: Option<BlockObservation>,
) -> TrampleCommit {
    let crop_batch = if let Some(crop) = crop {
        let Some(environment) = ctx.read().environment() else {
            return TrampleCommit::Refused;
        };
        let Some(stacks) = environment_plant_outputs(
            environment.seed,
            ctx.read().tick(),
            crop.key.dimension,
            crop.pos,
            crop.block,
        ) else {
            return TrampleCommit::Refused;
        };
        let Some(batch) = plant_drop_batch(ctx, crop, stacks) else {
            return TrampleCommit::Refused;
        };
        if ctx.read().check_drop_batch(&batch).is_err() {
            return TrampleCommit::Refused;
        }
        Some(batch)
    } else {
        None
    };
    let Ok(ground_write) = BlockWrite::try_new(ground, DIRT) else {
        return TrampleCommit::Refused;
    };
    if ctx
        .transaction()
        .try_system(SystemRule::Footprint, vec![ground_write])
        .is_err()
    {
        return TrampleCommit::Refused;
    }
    let Some(crop) = crop else {
        return TrampleCommit::Complete;
    };
    let Ok(crop_write) = BlockWrite::try_new(crop, AIR) else {
        return TrampleCommit::GroundOnly;
    };
    if ctx
        .transaction()
        .try_system_with_drops(
            SystemRule::Footprint,
            vec![crop_write],
            crop_batch.expect("crop batch preflighted"),
        )
        .is_err()
    {
        // The exceptional second-write fault row: ground→dirt stands, the
        // crop write and the drop stay uncommitted, nothing surfaces.
        return TrampleCommit::GroundOnly;
    }
    TrampleCommit::Complete
}

mod snow;
pub(crate) use self::snow::settle_captured_source_snow;
pub use self::snow::{FootprintSchedule, settle_snow_footprints};
#[cfg(test)]
mod source_snow_tests;
#[cfg(test)]
mod source_trample_tests;

mod plant_drops;
pub(crate) use self::plant_drops::environment_plant_outputs;
use self::plant_drops::plant_drop_batch;
