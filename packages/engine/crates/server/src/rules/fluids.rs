//! Fluid rescan and update scheduling over a caller-owned schedule.
//!
//! This provider owns the fluid phases: boundary rescans that seed the update
//! queues, bounded per-dimension updates with deterministic carry, and the
//! requeue that keeps flowing water moving. The pending queues live in the
//! caller-owned [`FluidSchedule`], because the frozen [`RuleCall`] record
//! cannot carry queue contents and [`TickContext`] exposes no queue port; the
//! serial tick reducer owns the schedule value and calls [`rescan_active_chunks`] on
//! [`RulePhase::FluidRescan`] then [`update`] on [`RulePhase::FluidUpdate`],
//! exactly like the acquisition provider's caller-owned want ledger feeds its
//! batch body after the mailbox drain.
//!
//! Mirrored Go rows, each cited at its site:
//!
//! - `packages/server/fluid/queue.go` (`Queue.Advance`, `lessPos`,
//!   `Enqueue`): due order `(due, chunkX, chunkZ, y, z, x)` with earliest-due
//!   dedup, the tick-start snapshot, per-dimension budgets, unchanged due
//!   ticks on carry, and requeue of each changed cell plus its six neighbors.
//! - `packages/server/fluid/rules.go` (`strongerWrite`, `Replaceable`): fluid
//!   beats air on conflict and the stronger (smaller) level wins between
//!   fluids, independent of enumeration order.
//! - `packages/server/sim/realm/environment.go` (`AdvanceFluids`,
//!   `runFluidRescans`, `rescanChunkFluids`, `dropOutOfScope`): a Ready chunk
//!   entering scope queues one center scan and four adjacent edge planes;
//!   out-of-scope work drops its cursor and carried work resumes next tick.
//! - `packages/server/fluid/rescan_native.go` and the engine rescan kernel:
//!   uniform sections shortcut at a cost of one cell while dense sections
//!   charge per cell; sections are the atomic unit, so a scope exit never
//!   leaves a half-scanned section behind.
//!
//! Work accounting: every selected update item charges one
//! [`WorkKind::FluidUpdates`] unit through [`TickContext::charge`], stale
//! skips included, so the frozen per-dimension ceiling bounds evaluated items
//! directly. Each rescan section charges one [`WorkKind::RescanCells`] call of
//! up to 4096 cells through the frozen section-aware ceiling, which authorizes
//! a section only below the target and permits the final section to overshoot
//! by at most 4095 cells. A refused charge never fails the tick: the unstarted
//! item or section carries with its original due tick or cursor, so carried
//! work is never lost and never double-processed. Per-target commits use the
//! accepted system transaction, with a complete drop batch for displaced plants.

use std::collections::{BTreeMap, BTreeSet};

use domain::{BlockPos, ChunkPos, Dimension, FiniteVec3, RejectReason};
use engine::native::contracts::fluid::{FluidEvalOp, FluidWrites, NeighborSlot};
use engine::native::contracts::{
    FluidRescanOp, KernelError, RescanRange, RescanRequest, RescanScratch, RescanSection,
    RescanView,
};
use engine::native::fluid_eval::{MAX_BATCH_ITEMS, NativeFluidEval};
use engine::native::fluid_rescan::NativeFluidRescan;

use super::crops::environment_plant_outputs;
use crate::core::contracts::{
    BlockObservation, BlockWrite, ChunkKey, DropBatch, DropSource, PhaseReport, RescanWork,
    RuleCall, RulePhase, RuleReject, ServerError, SystemRule, WorkKind,
};
use crate::core::state::TickContext;

/// Air cell, the only block a stale queue item or an undiscovered neighbor can
/// hold while still mattering to the schedule (`core.AirID`,
/// `packages/shared/core/block.go`).
const AIR: u16 = 0;

/// Unobserved or out-of-range world read, the sealed stand-in the Go rescan
/// side reads as `Barrier` (`packages/server/sim/realm/environment.go`,
/// `encodeRescanSkirtColumn`): never replaceable, never enqueued.
const BARRIER: u16 = 1;

/// First fluid block number: the still-water source (`core.WaterSourceID`).
const WATER_SOURCE: u16 = 27;

/// Last fluid block number: the weakest flow (`core.WaterLevel7ID`). Fluid is
/// the eight continuous numbers source through level seven, mirroring Go
/// `core.IsFluid` in `packages/shared/core/fluid.go`.
const WATER_LEVEL_7: u16 = 34;

/// Cells along one section edge (`core.SectionSize`,
/// `packages/shared/core/pos.go`).
const SECTION_SIZE: i32 = 16;

/// Cells in one chunk section: the largest single rescan charge, matching the
/// frozen section ceiling (`core.SectionSize` cubed).
const SECTION_CELLS: usize = 4096;
const WORLD_MIN_Y: i32 = -64;
const WORLD_SECTIONS: usize = 24;
const RESCAN_PLANES: [RescanPlane; 5] = [
    RescanPlane::Chunk,
    RescanPlane::PosX,
    RescanPlane::NegX,
    RescanPlane::PosZ,
    RescanPlane::NegZ,
];

/// Dimensions in sorted order, the same order the Go realm advances its
/// per-dimension fluid queues (`sortedFluidDimensions` in
/// `packages/server/sim/realm/environment.go`).
const SORTED_DIMENSIONS: [Dimension; 2] = [Dimension::OVERWORLD, Dimension::DEPTHS];

/// Offsets of the six face neighbors in Go `sixNeighbors` order
/// (`packages/server/fluid/rules.go`): above, below, then the four horizontal
/// directions.
const SIX_NEIGHBORS: [(i32, i32, i32); 6] = [
    (0, 1, 0),
    (0, -1, 0),
    (1, 0, 0),
    (-1, 0, 0),
    (0, 0, 1),
    (0, 0, -1),
];

/// Reports whether a block number is any fluid, mirroring Go `core.IsFluid`.
fn is_fluid(block: u16) -> bool {
    (WATER_SOURCE..=WATER_LEVEL_7).contains(&block)
}

/// Fluid strength rank, mirroring Go `core.FluidLevel`: the source reads as
/// zero and each flow reads as its distance from the source, so a smaller rank
/// is stronger water. Only meaningful for blocks where [`is_fluid`] holds.
fn fluid_level(block: u16) -> u8 {
    if block == WATER_SOURCE {
        0
    } else {
        (block - WATER_SOURCE) as u8
    }
}

/// Merges two candidate writes to the same target cell, mirroring Go
/// `strongerWrite` (`packages/server/fluid/rules.go`): a fluid candidate beats
/// air, and between two fluids the stronger (smaller) level wins with ties
/// keeping the earlier candidate. The fold is order-independent, so the merged
/// result never depends on evaluation or decode order.
fn stronger_write(first: u16, second: u16) -> u16 {
    match (is_fluid(first), is_fluid(second)) {
        (true, false) => first,
        (false, true) => second,
        (false, false) => first,
        (true, true) => {
            if fluid_level(first) <= fluid_level(second) {
                first
            } else {
                second
            }
        }
    }
}

/// Maps one queue dimension to its per-dimension budget slot. Only the two
/// authority dimensions exist, so the mapping is total over every dimension a
/// staged key can name.
fn dimension_slot(dimension: Dimension) -> usize {
    match dimension.get() {
        0 => 0,
        _ => 1,
    }
}

/// Chunk column containing a world position, the same arithmetic shift the
/// accepted replay helpers use to derive staged chunk keys.
fn chunk_of(pos: BlockPos) -> ChunkPos {
    ChunkPos::new(pos.x() >> 4, pos.z() >> 4)
}

/// World position of one neighbor slot relative to the evaluated cell,
/// mirroring the kernel slot layout (self, above, below, +x, -x, +z, -z).
fn slot_pos(center: BlockPos, slot: NeighborSlot) -> Option<BlockPos> {
    let (dx, dy, dz) = match slot {
        NeighborSlot::SelfCell => (0, 0, 0),
        NeighborSlot::Above => (0, 1, 0),
        NeighborSlot::Below => (0, -1, 0),
        NeighborSlot::PosX => (1, 0, 0),
        NeighborSlot::NegX => (-1, 0, 0),
        NeighborSlot::PosZ => (0, 0, 1),
        NeighborSlot::NegZ => (0, 0, -1),
    };
    Some(BlockPos::new(
        center.x().checked_add(dx)?,
        center.y().checked_add(dy)?,
        center.z().checked_add(dz)?,
    ))
}

/// Due-order key for one queued fluid cell: `(due, chunkX, chunkZ, y, z, x)`.
/// The single fluid kind needs no tiebreak beyond the position itself.
type DueOrderKey = (u64, i32, i32, i32, i32, i32);

/// Sorted-commit key for one merged write target:
/// `(chunkX, chunkZ, y, z, x)`, mirroring Go `lessPos`.
type SortedTargetKey = (i32, i32, i32, i32, i32);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ChunkScanCursor {
    key: ChunkKey,
    plane: usize,
    section: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RescanPlane {
    Chunk,
    PosX,
    NegX,
    PosZ,
    NegZ,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RescanBounds {
    key: ChunkKey,
    range: RescanRange,
}

/// One dimension's due queue: the full due order as the map key with a
/// position index for earliest-due dedup, the same two-sided structure as Go's
/// unified scheduler domain (indexed heap plus per-position dedup in
/// `packages/server/updates`).
#[derive(Clone, Debug, Default)]
struct FluidQueue {
    by_due: BTreeMap<DueOrderKey, (ChunkKey, BlockPos)>,
    due_by_pos: BTreeMap<(ChunkKey, BlockPos), u64>,
}

impl FluidQueue {
    /// Enqueues one cell, keeping the earlier due tick when the cell is
    /// already queued, mirroring Go `Enqueue` ("only earlier, never later").
    /// Reports whether the queue changed.
    fn insert(&mut self, key: ChunkKey, pos: BlockPos, due: u64) -> bool {
        if let Some(&held) = self.due_by_pos.get(&(key, pos)) {
            if held <= due {
                return false;
            }
            self.by_due.remove(&order_key(held, key, pos));
        }
        self.by_due.insert(order_key(due, key, pos), (key, pos));
        self.due_by_pos.insert((key, pos), due);
        true
    }

    /// Removes and returns the earliest-due item at or before `now`, or
    /// nothing when no item is due. Removal on pop means a popped item can
    /// never be processed twice.
    fn pop_due(&mut self, now: u64) -> Option<(ChunkKey, BlockPos, u64)> {
        let (&order, &(key, pos)) = self.by_due.first_key_value()?;
        if order.0 > now {
            return None;
        }
        self.by_due.remove(&order);
        self.due_by_pos.remove(&(key, pos));
        Some((key, pos, order.0))
    }

    /// Counts the queued items still due at `now` without disturbing them.
    fn count_due(&self, now: u64) -> usize {
        self.by_due
            .keys()
            .take_while(|order| order.0 <= now)
            .count()
    }
}

/// Builds the due-order key for one queued cell.
fn order_key(due: u64, key: ChunkKey, pos: BlockPos) -> DueOrderKey {
    (due, key.pos.x(), key.pos.z(), pos.y(), pos.z(), pos.x())
}

/// Caller-owned fluid schedule: the pending update queues plus the pending
/// rescan cursors. The serial tick reducer holds this value across ticks;
/// each provider call removes the work it starts and leaves the rest
/// untouched, so carried work resumes next tick with its original due tick or
/// cursor.
#[derive(Clone, Debug, Default)]
pub struct FluidSchedule {
    fluid: [FluidQueue; 2],
    rescans: Vec<RescanWork>,
    auto_rescans: Vec<ChunkScanCursor>,
    // Standalone updates can use the caller's observations directly. Live
    // ticks always install a scope, including an empty one after players leave.
    active_scope: Option<BTreeSet<ChunkKey>>,
}

impl FluidSchedule {
    /// Creates an empty schedule with no pending work in either dimension.
    pub fn new() -> Self {
        Self::default()
    }

    fn in_scope(&self, dimension: Dimension, pos: BlockPos) -> bool {
        self.active_scope.as_ref().is_none_or(|scope| {
            scope.contains(&ChunkKey {
                dimension,
                pos: chunk_of(pos),
            })
        })
    }

    /// Enqueues one fluid update, keeping the earlier due tick on duplicates.
    pub fn enqueue_fluid(&mut self, key: ChunkKey, pos: BlockPos, due: u64) {
        self.fluid[dimension_slot(key.dimension)].insert(key, pos, due);
    }

    /// Enqueues one section rescan. A chunk already awaiting rescan keeps its
    /// recorded cursor, mirroring Go `enqueueChunk` first-wins dedup.
    pub fn enqueue_rescan(&mut self, work: RescanWork) {
        if !self.rescans.iter().any(|held| held.key == work.key) {
            self.rescans.push(work);
        }
    }

    fn enqueue_chunk_rescan(&mut self, key: ChunkKey) {
        if self.auto_rescans.iter().any(|work| work.key == key)
            || self.rescans.iter().any(|work| work.key == key)
        {
            return;
        }
        self.auto_rescans.push(ChunkScanCursor {
            key,
            plane: 0,
            section: 0,
        });
    }

    /// Counts the queued fluid items of one dimension, due or not.
    pub fn pending_fluid(&self, dimension: Dimension) -> usize {
        self.fluid[dimension_slot(dimension)].due_by_pos.len()
    }

    /// Reports the queued due tick of one cell, if it is queued.
    pub fn fluid_due(&self, dimension: Dimension, pos: BlockPos) -> Option<u64> {
        let key = ChunkKey {
            dimension,
            pos: chunk_of(pos),
        };
        self.fluid[dimension_slot(dimension)]
            .due_by_pos
            .get(&(key, pos))
            .copied()
    }

    /// Counts explicit section items and automatic chunk requests still pending.
    pub fn pending_rescans(&self) -> usize {
        self.rescans.len() + self.auto_rescans.len()
    }

    /// Views explicitly queued section rescans in scan order.
    pub fn rescan_queue(&self) -> &[RescanWork] {
        &self.rescans
    }
}

/// The frozen batch entry for both fluid phases.
///
/// The schedule value travels with the serial reducer rather than the tick
/// context, so this entry stages nothing and reports zero work for the two
/// well-shaped batch calls, exactly like the acquisition entry whose
/// completions arrive through its own drain body. Any other shape is the
/// shared no-effect refusal: no charge, no staging, no commit.
pub fn run(_ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::FluidRescan && call.phase != RulePhase::FluidUpdate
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

impl FluidSchedule {
    /// Inserts one fluid item, reporting whether the queue changed. The
    /// section scanner uses the checked form to count genuine discoveries.
    fn enqueue_fluid_checked(&mut self, key: ChunkKey, pos: BlockPos, due: u64) -> bool {
        self.fluid[dimension_slot(key.dimension)].insert(key, pos, due)
    }
}

mod rescan;
use self::rescan::rescan_error;
pub use self::rescan::{rescan, rescan_active_chunks};
mod scan;
use self::scan::{RescanInput, checked_add_pos, is_uniform_section, scan_section};
mod update;
pub use self::update::update;
