//! Actor trampling of farmland and snow-layer footprints.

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

pub(crate) const SOURCE_TRAMPLE_CAPACITY: usize = MAX_PLAYERS as usize * TRAMPLE_CELLS_PER_PLAYER;
pub(crate) const SOURCE_SNOW_CAPACITY: usize = MAX_PLAYERS as usize;
const _: () = assert!(SOURCE_TRAMPLE_CAPACITY >= MAX_PLAYERS as usize * TRAMPLE_CELLS_PER_PLAYER);
const _: () = assert!(SOURCE_SNOW_CAPACITY >= MAX_PLAYERS as usize);

const AIR: u16 = domain::blocks::AIR;
const DIRT: u16 = domain::blocks::DIRT;
const FARMLAND_DRY: u16 = domain::blocks::FARMLAND_DRY;
const FARMLAND_WET: u16 = domain::blocks::FARMLAND_WET;
const WHEAT_MATURE: u16 = domain::blocks::WHEAT_MATURE;
const SNOW_LAYER_FIRST: u16 = domain::blocks::SNOW_LAYER_1;
const SNOW_LAYER_LAST: u16 = domain::blocks::SNOW_LAYER_4;

const GROUND_PROBE: f32 = 1e-4;
const HALF_WIDTH: f32 = 0.3;
const SNOW_STRIDE: f32 = 0.6;

fn is_farmland(block: u16) -> bool {
    (FARMLAND_DRY..=FARMLAND_WET).contains(&block)
}

fn is_crop(block: u16) -> bool {
    (37..=44).contains(&block) || (46..=53).contains(&block) || (54..=61).contains(&block)
}

/// One collected footprint candidate cell.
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

/// Settlement outcome of [`commit_trample`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrampleCommit {
    Complete,
    GroundOnly,
    Refused,
}

/// The frozen batch entry for both footprint phases.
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

/// Collects landing edges of staged active players outside actual source sessions and settles
/// the pending trample batch.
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

fn collect_trample_landings(schedule: &mut FootprintSchedule, ctx: &TickContext<'_>) {
    let view = ctx.read();
    for actor in view.actors() {
        if actor.lifecycle != ActorLifecycle::Active || !actor.motion.on_ground() {
            continue;
        }
        let ActorKey::Player(session) = actor.key else {
            continue;
        };
        if ctx.source_player_death_deferred(session) {
            continue;
        }
        let Some(pre) = view.pre_step_motion(actor.key) else {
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

fn settle_trample_cell(ctx: &mut TickContext<'_>, candidate: &TrampleCandidate) -> bool {
    let cell = &candidate.cell;
    let Some(ground) = ctx.read().observation(cell.dimension, cell.pos) else {
        return false;
    };
    if !is_farmland(ground.block) {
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
        return commit_trample(ctx, ground, None) == TrampleCommit::Complete;
    };
    commit_trample(ctx, ground, Some(crop)) != TrampleCommit::Refused
}

/// Commits a farmland revert to dirt, then removes any crop above it with its drop batch.
/// Returns [`TrampleCommit::GroundOnly`] if the ground write commits and the crop write fails.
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
