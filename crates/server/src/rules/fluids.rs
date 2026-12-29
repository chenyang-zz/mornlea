use std::collections::{BTreeSet, HashMap};

use domain::{BlockPos, ChunkPos, Dimension, FiniteVec3, RejectReason};
use engine::native::contracts::KernelError;
use engine::native::contracts::fluid::{FluidTargetAction, RescanRange};
use engine::native::fluid_eval::tick_fluid_cell;
use engine::native::fluid_rescan::scan_rescan_section;

use crate::core::contracts::{
    BlockWrite, ChunkKey, DropBatch, DropSource, PhaseReport, RescanWork, RuleCall, RuleReject,
    ServerError, SystemRule, WorkKind,
};
use crate::core::state::{AuthorityFluidReader, AuthorityFluidRescanReader, TickContext};

const SECTION_SIZE: i32 = 16;
const SECTION_CELLS: usize = 4096;
const WORLD_SECTIONS: usize = 24;
const RESCAN_PLANES: [RescanPlane; 5] = [
    RescanPlane::Chunk,
    RescanPlane::PosX,
    RescanPlane::NegX,
    RescanPlane::PosZ,
    RescanPlane::NegZ,
];
const SORTED_DIMENSIONS: [Dimension; 2] = [Dimension::OVERWORLD, Dimension::DEPTHS];
const SIX_NEIGHBORS: [(i32, i32, i32); 6] = [
    (0, 1, 0),
    (0, -1, 0),
    (1, 0, 0),
    (-1, 0, 0),
    (0, 0, 1),
    (0, 0, -1),
];

fn dimension_slot(dimension: Dimension) -> usize {
    match dimension.get() {
        0 => 0,
        _ => 1,
    }
}

fn chunk_of(pos: BlockPos) -> ChunkPos {
    ChunkPos::new(pos.x() >> 4, pos.z() >> 4)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct QueueEntry {
    due: u64,
    chunk_x: i32,
    chunk_z: i32,
    pos: BlockPos,
}

impl QueueEntry {
    fn key(self) -> (u64, i32, i32, i32, i32, i32) {
        (
            self.due,
            self.chunk_x,
            self.chunk_z,
            self.pos.y(),
            self.pos.z(),
            self.pos.x(),
        )
    }
}

#[derive(Clone, Debug, Default)]
struct FluidQueue {
    heap: Vec<QueueEntry>,
    index: HashMap<BlockPos, usize>,
}

impl FluidQueue {
    fn swap(&mut self, a: usize, b: usize) {
        self.heap.swap(a, b);
        self.index.insert(self.heap[a].pos, a);
        self.index.insert(self.heap[b].pos, b);
    }

    fn sift_up(&mut self, mut i: usize) {
        while i > 0 {
            let parent = (i - 1) / 2;
            if self.heap[i].key() < self.heap[parent].key() {
                self.swap(i, parent);
                i = parent;
            } else {
                break;
            }
        }
    }

    fn sift_down(&mut self, mut i: usize) {
        let len = self.heap.len();
        loop {
            let left = i * 2 + 1;
            if left >= len {
                break;
            }
            let right = left + 1;
            let smallest = if right < len && self.heap[right].key() < self.heap[left].key() {
                right
            } else {
                left
            };
            if self.heap[smallest].key() < self.heap[i].key() {
                self.swap(i, smallest);
                i = smallest;
            } else {
                break;
            }
        }
    }

    fn insert(&mut self, pos: BlockPos, due: u64) -> bool {
        if let Some(&idx) = self.index.get(&pos) {
            if self.heap[idx].due <= due {
                return false;
            }
            self.heap[idx].due = due;
            self.sift_up(idx);
            return true;
        }
        let chunk = chunk_of(pos);
        let idx = self.heap.len();
        self.heap.push(QueueEntry {
            due,
            chunk_x: chunk.x(),
            chunk_z: chunk.z(),
            pos,
        });
        self.index.insert(pos, idx);
        self.sift_up(idx);
        true
    }

    fn pop_due(&mut self, now: u64) -> Option<(BlockPos, u64)> {
        let first = self.heap.first()?;
        if first.due > now {
            return None;
        }
        let last = self.heap.len() - 1;
        let entry = self.heap.swap_remove(0);
        self.index.remove(&entry.pos);
        if last > 0 {
            self.index.insert(self.heap[0].pos, 0);
            self.sift_down(0);
        }
        Some((entry.pos, entry.due))
    }

    fn count_due(&self, now: u64) -> usize {
        self.heap.iter().filter(|e| e.due <= now).count()
    }

    fn due(&self, pos: BlockPos) -> Option<u64> {
        self.index.get(&pos).map(|&idx| self.heap[idx].due)
    }

    fn len(&self) -> usize {
        self.heap.len()
    }
}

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

#[derive(Clone, Debug, Default)]
pub struct FluidSchedule {
    fluid: [FluidQueue; 2],
    rescans: Vec<RescanWork>,
    auto_rescans: Vec<ChunkScanCursor>,
    active_scope: Option<Vec<ChunkKey>>,
    scope_scratch: Vec<ChunkKey>,
    due_batch: Vec<BlockPos>,
    rescan_emitted: Vec<[i32; 3]>,
}

impl FluidSchedule {
    pub fn new() -> Self {
        Self::default()
    }

    fn in_scope(&self, dimension: Dimension, pos: BlockPos) -> bool {
        self.active_scope.as_deref().is_none_or(|scope| {
            scope
                .binary_search(&ChunkKey {
                    dimension,
                    pos: chunk_of(pos),
                })
                .is_ok()
        })
    }

    pub fn enqueue_fluid(&mut self, key: ChunkKey, pos: BlockPos, due: u64) {
        self.fluid[dimension_slot(key.dimension)].insert(pos, due);
    }

    fn enqueue_fluid_checked(&mut self, key: ChunkKey, pos: BlockPos, due: u64) -> bool {
        self.fluid[dimension_slot(key.dimension)].insert(pos, due)
    }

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

    pub fn pending_fluid(&self, dimension: Dimension) -> usize {
        self.fluid[dimension_slot(dimension)].len()
    }

    pub fn fluid_due(&self, dimension: Dimension, pos: BlockPos) -> Option<u64> {
        self.fluid[dimension_slot(dimension)].due(pos)
    }

    pub fn pending_rescans(&self) -> usize {
        self.rescans.len() + self.auto_rescans.len()
    }

    pub fn rescan_queue(&self) -> &[RescanWork] {
        &self.rescans
    }
}

pub fn run(_ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    let _ = call.phase;
    Ok(PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    })
}

pub(crate) fn fluid_due_for(
    dimension: Dimension,
    block: u16,
    now: u64,
    base_delay: u64,
) -> Option<u64> {
    let kind = world::block_fluid_info(block).fluid_kind()?;
    let delay = world::fluid_delay_ticks(kind, dimension, base_delay);
    Some(now.saturating_add(delay))
}

mod reactions;
pub use self::reactions::settle_changed_reactions;
use self::reactions::{settle_lava_reaction_at, settle_reactions_around};
mod rescan;
pub use self::rescan::{rescan, rescan_active_chunks};
mod scan;
use self::scan::{checked_add_pos, is_uniform_section, scan_section};
mod update;
pub use self::update::update;
