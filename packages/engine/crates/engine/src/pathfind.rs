use crate::native::contracts::pathfind::{
    PathCell, PathError, PathGrid, PathResult, PathRevision, PathScratch,
};
mod buffers;
use buffers::*;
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
fn local_index(size: [u32; 3], lx: u32, ly: u32, lz: u32) -> u32 {
    (lx * size[2] + lz) * size[1] + ly
}

#[inline]
fn is_pass_word(words: &[u64; 1024], id: u16) -> bool {
    let idx = usize::from(id);
    (words[idx >> 6] >> (idx & 63)) & 1 != 0
}

/// Block id stored at world coordinates, or `None` outside the grid.
pub fn block_at(grid: &PathGrid, x: i32, y: i32, z: i32) -> Option<u16> {
    let (lx, ly, lz) = local_coords(grid, x, y, z)?;
    let index = local_index(grid.size(), lx, ly, lz) as usize;
    grid.blocks.get(index).copied()
}

/// Whether the cell at world coordinates is in the grid and marked passable.
pub fn is_passable(grid: &PathGrid, x: i32, y: i32, z: i32) -> bool {
    match block_at(grid, x, y, z) {
        Some(id) => grid.passability.is_passable(id),
        None => false,
    }
}

/// Whether an actor can stand with feet at `cell`: feet and head passable,
/// and the support cell below in the grid and nonpassable.
pub fn is_standing(grid: &PathGrid, cell: PathCell) -> bool {
    let Some((lx, ly, lz)) = local_coords(grid, cell.x, cell.y, cell.z) else {
        return false;
    };
    let size = grid.size();
    if ly == 0 || ly + 1 >= size[1] {
        return false;
    }
    let idx = local_index(size, lx, ly, lz) as usize;
    let words = grid.passability.as_words();
    is_pass_word(words, grid.blocks[idx])
        && is_pass_word(words, grid.blocks[idx + 1])
        && !is_pass_word(words, grid.blocks[idx - 1])
}

pub const MAX_EXPANSIONS: usize = 4096;

const CARDINAL_ORDER: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
const TRANSITIONS_PER_DIRECTION: usize = 4;
const NET_PUSHES_PER_POP: usize = CARDINAL_ORDER.len() * TRANSITIONS_PER_DIRECTION - 1;
const MAX_HEAP_ENTRIES: usize = 1 + MAX_EXPANSIONS * NET_PUSHES_PER_POP + 1;

const COST_FLAT: u32 = 1;
const COST_JUMP: u32 = 2;
const COST_FALL: u32 = 1;
const COST_LEAP: u32 = 2;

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
fn offer(space: &mut SearchSpace, index: u32, candidate: u32, h: u32, parent: u32) {
    let entry = space.entries[index as usize];
    if entry.is_unseen(space.current) {
        heap_insert(space, index, candidate, candidate + h, parent);
    } else if entry.is_open(space.current) && candidate < entry.cost {
        heap_decrease(space, index, candidate, candidate + h, parent);
    }
}

struct PoppedNode {
    index: u32,
    cost: u32,
    lx: u32,
    ly: u32,
    lz: u32,
    can_jump_head: bool,
}

struct CardinalStep {
    adj_index: u32,
    adj_lx: u32,
    adj_lz: u32,
    leap: Option<(u32, u32, u32)>,
}

struct SearchView<'a> {
    blocks: &'a [u16],
    passable: &'a [u64; 1024],
    size_x: u32,
    size_y: u32,
    size_z: u32,
    stride_x: u32,
    goal_lx: u32,
    goal_lz: u32,
}

impl<'a> SearchView<'a> {
    #[inline]
    fn cardinal_step(&self, node: &PoppedNode, dx: i32, dz: i32) -> Option<CardinalStep> {
        let adj_lx = node.lx.checked_add_signed(dx)?;
        let adj_lz = node.lz.checked_add_signed(dz)?;
        if adj_lx >= self.size_x || adj_lz >= self.size_z {
            return None;
        }
        let delta = dx * self.stride_x as i32 + dz * self.size_y as i32;
        let adj_index = node.index.wrapping_add_signed(delta);
        let leap = adj_lx
            .checked_add_signed(dx)
            .zip(adj_lz.checked_add_signed(dz))
            .filter(|&(lx, lz)| lx < self.size_x && lz < self.size_z)
            .map(|(lx, lz)| (adj_index.wrapping_add_signed(delta), lx, lz));
        Some(CardinalStep {
            adj_index,
            adj_lx,
            adj_lz,
            leap,
        })
    }

    #[inline]
    fn expand(&self, space: &mut SearchSpace, index: u32, cost: u32, lx: u32, ly: u32, lz: u32) {
        let node = PoppedNode {
            index,
            cost,
            lx,
            ly,
            lz,
            can_jump_head: ly + 2 < self.size_y
                && is_pass_word(self.passable, self.blocks[index as usize + 2]),
        };
        for (dx, dz) in CARDINAL_ORDER {
            if let Some(step) = self.cardinal_step(&node, dx, dz) {
                self.expand_step(space, &node, step);
            }
        }
    }

    #[inline]
    fn expand_step(&self, space: &mut SearchSpace, node: &PoppedNode, step: CardinalStep) {
        let adj = step.adj_index as usize;
        let p_feet = is_pass_word(self.passable, self.blocks[adj]);
        let p_head = is_pass_word(self.passable, self.blocks[adj + 1]);
        let p_below = is_pass_word(self.passable, self.blocks[adj - 1]);
        let adj_h = step.adj_lx.abs_diff(self.goal_lx) + step.adj_lz.abs_diff(self.goal_lz);

        if p_feet && p_head && !p_below {
            offer(
                space,
                step.adj_index,
                node.cost + COST_FLAT,
                adj_h,
                node.index,
            );
        }
        if node.can_jump_head
            && !p_feet
            && p_head
            && is_pass_word(self.passable, self.blocks[adj + 2])
        {
            offer(
                space,
                step.adj_index + 1,
                node.cost + COST_JUMP,
                adj_h,
                node.index,
            );
        }
        if node.ly >= 2 && p_below && p_feet && !is_pass_word(self.passable, self.blocks[adj - 2]) {
            offer(
                space,
                step.adj_index - 1,
                node.cost + COST_FALL,
                adj_h,
                node.index,
            );
        }
        if p_feet
            && p_head
            && let Some((leap_index, leap_lx, leap_lz)) = step.leap
        {
            let g = leap_index as usize;
            if is_pass_word(self.passable, self.blocks[g])
                && is_pass_word(self.passable, self.blocks[g + 1])
                && !is_pass_word(self.passable, self.blocks[g - 1])
            {
                let leap_h = leap_lx.abs_diff(self.goal_lx) + leap_lz.abs_diff(self.goal_lz);
                offer(space, leap_index, node.cost + COST_LEAP, leap_h, node.index);
            }
        }
    }
}

fn reconstruct(
    space: &SearchSpace,
    grid: &PathGrid,
    cells: usize,
    start: u32,
    goal: u32,
) -> Result<Box<[PathCell]>, PathError> {
    let mut count = 0;
    let mut cursor = goal;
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
    cursor = goal;
    for _ in 0..count {
        chain.push(index_cell(grid, cursor));
        if cursor != start {
            cursor = space.entries[cursor as usize].parent;
        }
    }
    chain.reverse();
    Ok(chain.into_boxed_slice())
}

fn owned_result(grid: &PathGrid, waypoints: Box<[PathCell]>) -> Result<PathResult, PathError> {
    let mut revisions: Vec<PathRevision> = reserved_buffer(grid.revisions().len())?;
    revisions.extend_from_slice(grid.revisions());
    Ok(PathResult::new(waypoints, revisions.into_boxed_slice()))
}

/// Runs the deterministic bounded search over an immutable grid snapshot.
pub fn find_path(
    grid: &PathGrid,
    start: PathCell,
    goal: PathCell,
    scratch: &mut PathScratch,
) -> Result<PathResult, PathError> {
    scratch.space.reset();
    if !is_standing(grid, start) || !is_standing(grid, goal) {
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
    let Some((goal_lx, goal_ly, goal_lz)) = local_coords(grid, goal.x, goal.y, goal.z) else {
        return Err(PathError::Unreachable);
    };
    if start == goal {
        let mut waypoints = reserved_buffer(1)?;
        waypoints.push(start);
        return owned_result(grid, waypoints.into_boxed_slice());
    }
    let start_index = local_index(size, start_lx, start_ly, start_lz);
    let goal_index = local_index(size, goal_lx, goal_ly, goal_lz);
    let view = SearchView {
        blocks: &grid.blocks,
        passable: grid.passability.as_words(),
        size_x: size[0],
        size_y: size[1],
        size_z: size[2],
        stride_x: size[2] * size[1],
        goal_lx,
        goal_lz,
    };
    let space = &mut scratch.space;
    let start_h = start_lx.abs_diff(goal_lx) + start_lz.abs_diff(goal_lz);
    heap_insert(space, start_index, 0, start_h, u32::MAX);
    let mut expansions = 0_usize;
    loop {
        let Some(current) = heap_pop(space) else {
            return Err(PathError::Unreachable);
        };
        if expansions == MAX_EXPANSIONS {
            return Err(PathError::BudgetExceeded);
        }
        expansions += 1;
        if current == goal_index {
            let waypoints = reconstruct(space, grid, cells, start_index, goal_index)?;
            return owned_result(grid, waypoints);
        }
        let node_cost = space.entries[current as usize].cost;
        let (lx, ly, lz) = index_local(size, current);
        view.expand(space, current, node_cost, lx, ly, lz);
    }
}

#[cfg(test)]
#[path = "pathfind_tests.rs"]
mod tests;
