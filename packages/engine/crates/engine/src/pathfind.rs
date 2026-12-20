use crate::native::contracts::pathfind::{
    PathCell, PathError, PathGrid, PathResult, PathRevision, PathScratch, PathType,
};
mod buffers;
use buffers::*;
mod classify;
use classify::{GridView, mob_path_type};
mod expand;
use expand::SearchView;
mod heap;
use heap::*;

/// Address of a local cell in Y-fast order, or `None` when a local coordinate
/// lies outside the sizes or the address arithmetic would overflow.
pub fn flat_index(size: [u32; 3], x: u32, y: u32, z: u32) -> Option<usize> {
    if x >= size[0] || y >= size[1] || z >= size[2] {
        return None;
    }
    let column = (x as usize)
        .checked_mul(size[2] as usize)?
        .checked_add(z as usize)?;
    column
        .checked_mul(size[1] as usize)?
        .checked_add(y as usize)
}

#[inline]
fn local_coords(grid: &PathGrid, x: i32, y: i32, z: i32) -> Option<(u32, u32, u32)> {
    let origin = grid.origin();
    let size = grid.size();
    let lx = i64::from(x) - i64::from(origin.x);
    let ly = i64::from(y) - i64::from(origin.y);
    let lz = i64::from(z) - i64::from(origin.z);
    if lx < 0
        || ly < 0
        || lz < 0
        || lx >= i64::from(size[0])
        || ly >= i64::from(size[1])
        || lz >= i64::from(size[2])
    {
        return None;
    }
    Some((lx as u32, ly as u32, lz as u32))
}

#[inline]
pub(super) fn local_index(size: [u32; 3], lx: u32, ly: u32, lz: u32) -> u32 {
    (lx * size[2] + lz) * size[1] + ly
}

/// Block id stored at world coordinates, or `None` outside the grid.
pub fn block_at(grid: &PathGrid, x: i32, y: i32, z: i32) -> Option<u16> {
    let (lx, ly, lz) = local_coords(grid, x, y, z)?;
    let index = local_index(grid.size(), lx, ly, lz) as usize;
    grid.blocks.get(index).copied()
}

/// Raw `PathType` of the block stored at world coordinates, or `Blocked` outside the grid.
pub fn block_path_type(grid: &PathGrid, x: i32, y: i32, z: i32) -> PathType {
    match block_at(grid, x, y, z) {
        Some(id) => grid.passability.path_type(id),
        None => PathType::Blocked,
    }
}

/// Whether the cell at world coordinates is in the grid and marked passable.
pub fn is_passable(grid: &PathGrid, x: i32, y: i32, z: i32) -> bool {
    block_path_type(grid, x, y, z).is_passable()
}

/// Effective 1x2x1 actor `PathType` with feet at `cell`, or `Blocked` outside the grid.
pub fn node_path_type(grid: &PathGrid, cell: PathCell) -> PathType {
    let Some((lx, ly, lz)) = local_coords(grid, cell.x, cell.y, cell.z) else {
        return PathType::Blocked;
    };
    let size = grid.size();
    let view = GridView {
        blocks: &grid.blocks,
        table: grid.passability.as_slice(),
        has_water: grid.has_water,
        size,
        stride_x: size[2] * size[1],
    };
    mob_path_type(view, lx, ly, lz)
}

/// Whether an actor can stand or wade with feet at `cell`.
pub fn is_standing(grid: &PathGrid, cell: PathCell) -> bool {
    let kind = node_path_type(grid, cell);
    kind != PathType::Open && kind.is_passable()
}

pub const MAX_EXPANSIONS: usize = 4096;

const MAX_NEIGHBORS_PER_POP: usize = 8;
const NET_PUSHES_PER_POP: usize = MAX_NEIGHBORS_PER_POP - 1;
pub(super) const MAX_HEAP_ENTRIES: usize = 1 + MAX_EXPANSIONS * NET_PUSHES_PER_POP;
pub(super) const MAX_INSERTIONS: usize = 1 + MAX_EXPANSIONS * MAX_NEIGHBORS_PER_POP;

#[derive(Clone, Copy, PartialEq, Eq)]
struct HeapSlot(u32);

impl HeapSlot {
    const CLOSED: Self = Self(u32::MAX);

    #[inline]
    fn from_slot(slot: usize) -> Self {
        Self(slot as u32)
    }

    #[inline]
    fn is_closed(self) -> bool {
        self == Self::CLOSED
    }

    #[inline]
    fn as_usize(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy)]
struct CellEntry {
    generation: u32,
    cost: u32,
    parent: u32,
    heap_slot: HeapSlot,
}

const _: () = assert!(std::mem::size_of::<CellEntry>() == 16);

impl CellEntry {
    const EMPTY: Self = Self {
        generation: 0,
        cost: 0,
        parent: 0,
        heap_slot: HeapSlot(0),
    };

    #[inline]
    fn is_unseen(self, current: u32) -> bool {
        self.generation != current
    }

    #[inline]
    fn is_open(self, current: u32) -> bool {
        self.generation == current && !self.heap_slot.is_closed()
    }
}

pub(crate) struct SearchSpace {
    entries: Vec<CellEntry>,
    heap: Vec<u64>,
    current: u32,
    insertions: u32,
}

impl SearchSpace {
    pub(crate) fn try_new(cells: usize) -> Result<Self, PathError> {
        Ok(Self {
            entries: initialized_buffer(cells, CellEntry::EMPTY)?,
            heap: reserved_buffer(cells.min(MAX_HEAP_ENTRIES))?,
            current: 0,
            insertions: 0,
        })
    }

    pub(crate) fn capacity(&self) -> usize {
        self.entries.len()
    }

    fn reset(&mut self) {
        self.current = self.current.wrapping_add(1);
        if self.current == 0 {
            self.entries.fill(CellEntry::EMPTY);
            self.current = 1;
        }
        self.heap.clear();
        self.insertions = 0;
    }
}

#[inline]
fn index_local(size: [u32; 3], index: u32) -> (u32, u32, u32) {
    let column = index / size[1];
    let ly = index % size[1];
    let lx = column / size[2];
    let lz = column % size[2];
    (lx, ly, lz)
}

#[inline]
fn index_cell(grid: &PathGrid, index: u32) -> PathCell {
    let origin = grid.origin();
    let (lx, ly, lz) = index_local(grid.size(), index);
    PathCell {
        x: origin.x + lx as i32,
        y: origin.y + ly as i32,
        z: origin.z + lz as i32,
    }
}

#[inline]
pub(super) fn offer(
    space: &mut SearchSpace,
    index: u32,
    candidate: u32,
    parent: u32,
    heuristic: impl FnOnce() -> u32,
) {
    let entry = space.entries[index as usize];
    if entry.is_unseen(space.current) {
        let f = candidate.saturating_add(heuristic()).min(MAX_HEAP_F);
        heap_insert(space, index, candidate, f, parent);
    } else if entry.is_open(space.current) && candidate < entry.cost {
        let f = candidate.saturating_add(heuristic()).min(MAX_HEAP_F);
        heap_decrease(space, index, candidate, f, parent);
    }
}

fn reconstruct(
    space: &SearchSpace,
    grid: &PathGrid,
    cells: usize,
    start: u32,
    target: u32,
) -> Result<Box<[PathCell]>, PathError> {
    let mut count = 0;
    let mut cursor = target;
    loop {
        if cursor as usize >= cells
            || count == cells
            || space.entries[cursor as usize].is_unseen(space.current)
        {
            return Err(PathError::Allocation);
        }
        count += 1;
        if cursor == start {
            break;
        }
        cursor = space.entries[cursor as usize].parent;
    }
    let mut chain = reserved_buffer(count)?;
    cursor = target;
    for _ in 0..count {
        chain.push(index_cell(grid, cursor));
        if cursor != start {
            cursor = space.entries[cursor as usize].parent;
        }
    }
    chain.reverse();
    Ok(chain.into_boxed_slice())
}

fn owned_result(
    grid: &PathGrid,
    waypoints: Box<[PathCell]>,
    reached: bool,
) -> Result<PathResult, PathError> {
    let mut revisions: Vec<PathRevision> = reserved_buffer(grid.revisions().len())?;
    revisions.extend_from_slice(grid.revisions());
    Ok(PathResult::new(
        waypoints,
        revisions.into_boxed_slice(),
        reached,
    ))
}

enum StopReason {
    EmptyHeap,
    Budget,
}

/// Runs the deterministic bounded search over an immutable grid snapshot.
///
/// When `goal` is unreachable, non-standing, out of grid bounds, or outside the
/// expansion budget, returns a partial path (`reached == false`) to the closest
/// explored standing cell that makes strict Euclidean progress toward `goal`.
pub fn find_path(
    grid: &PathGrid,
    start: PathCell,
    goal: PathCell,
    scratch: &mut PathScratch,
) -> Result<PathResult, PathError> {
    scratch.space.reset();
    if !is_standing(grid, start) {
        return Err(PathError::Unreachable);
    }
    let size = grid.size();
    let cells = grid.blocks.len();
    if cells > scratch.space.capacity() {
        return Err(PathError::ScratchTooSmall);
    }
    let Some((start_lx, start_ly, start_lz)) = local_coords(grid, start.x, start.y, start.z) else {
        return Err(PathError::Unreachable);
    };
    if start == goal {
        let mut waypoints = reserved_buffer(1)?;
        waypoints.push(start);
        return owned_result(grid, waypoints.into_boxed_slice(), true);
    }
    let origin = grid.origin();
    let goal_rel = [
        i64::from(goal.x) - i64::from(origin.x),
        i64::from(goal.y) - i64::from(origin.y),
        i64::from(goal.z) - i64::from(origin.z),
    ];
    let goal_index = local_coords(grid, goal.x, goal.y, goal.z)
        .map(|(lx, ly, lz)| local_index(size, lx, ly, lz));
    let start_index = local_index(size, start_lx, start_ly, start_lz);
    let view = SearchView {
        grid: GridView {
            blocks: &grid.blocks,
            table: grid.passability.as_slice(),
            has_water: grid.has_water,
            size,
            stride_x: size[2] * size[1],
        },
        goal_rel,
    };
    let space = &mut scratch.space;
    let start_dist_sq = view.dist_sq(start_lx, start_ly, start_lz);
    let mut best_index = start_index;
    let mut best_dist_sq = start_dist_sq;
    let mut best_cost = 0u32;
    let start_h = view.heuristic_milli(start_lx, start_ly, start_lz);
    heap_insert(space, start_index, 0, start_h, u32::MAX);
    let mut expansions = 0_usize;
    let stop_reason = loop {
        let Some(current) = heap_pop(space) else {
            break StopReason::EmptyHeap;
        };
        if expansions == MAX_EXPANSIONS {
            break StopReason::Budget;
        }
        expansions += 1;
        if Some(current) == goal_index {
            let waypoints = reconstruct(space, grid, cells, start_index, current)?;
            return owned_result(grid, waypoints, true);
        }
        let node_cost = space.entries[current as usize].cost;
        let (lx, ly, lz) = index_local(size, current);
        let d2 = view.dist_sq(lx, ly, lz);
        if d2 < best_dist_sq || (d2 == best_dist_sq && node_cost < best_cost) {
            best_index = current;
            best_dist_sq = d2;
            best_cost = node_cost;
        }
        view.expand(space, current, node_cost, lx, ly, lz);
    };
    if best_dist_sq < start_dist_sq {
        let waypoints = reconstruct(space, grid, cells, start_index, best_index)?;
        return owned_result(grid, waypoints, false);
    }
    match stop_reason {
        StopReason::EmptyHeap => Err(PathError::Unreachable),
        StopReason::Budget => Err(PathError::BudgetExceeded),
    }
}

#[cfg(test)]
#[path = "pathfind_tests.rs"]
mod tests;
