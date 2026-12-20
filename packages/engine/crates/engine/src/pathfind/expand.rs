use super::classify::{GridView, mob_path_type};
use super::heap::MAX_HEAP_F;
use super::{SearchSpace, local_index, offer};
use crate::native::contracts::pathfind::PathType;

/// Clockwise cardinal order (N, E, S, W) so adjacent pairs form the 4 diagonals.
pub(super) const CARDINAL_ORDER: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
pub(super) const MAX_FALL_DISTANCE: u32 = 3;

#[inline]
pub(super) const fn step_cost_milli(is_diagonal: bool, dy: i32) -> u32 {
    match (is_diagonal, dy) {
        (false, 0) => 1000,
        (true, 0) | (false, 1) | (false, -1) => 1414,
        (true, 1) | (true, -1) => 1732,
        (false, -2) => 2236,
        (true, -2) => 2449,
        (false, -3) => 3162,
        (true, -3) => 3317,
        _ => unreachable!(),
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

#[derive(Clone, Copy)]
struct AcceptedStep {
    index: u32,
    lx: u32,
    ly: u32,
    lz: u32,
    step_type: PathType,
}

pub(super) struct SearchView<'a> {
    pub(super) grid: GridView<'a>,
    pub(super) goal_rel: [i64; 3],
}

impl<'a> SearchView<'a> {
    #[inline]
    pub(super) fn dist_sq(&self, lx: u32, ly: u32, lz: u32) -> u128 {
        let dx = i64::from(lx).abs_diff(self.goal_rel[0]) as u128;
        let dy = i64::from(ly).abs_diff(self.goal_rel[1]) as u128;
        let dz = i64::from(lz).abs_diff(self.goal_rel[2]) as u128;
        dx * dx + dy * dy + dz * dz
    }

    #[inline]
    pub(super) fn heuristic_milli(&self, lx: u32, ly: u32, lz: u32) -> u32 {
        let d2 = self.dist_sq(lx, ly, lz);
        ((d2 as f64).sqrt() * 1000.0).min(MAX_HEAP_F as f64) as u32
    }

    #[inline]
    fn find_accepted(&self, node: &PoppedNode, dx: i32, dz: i32) -> Option<AcceptedStep> {
        let nx = node.lx.checked_add_signed(dx)?;
        let nz = node.lz.checked_add_signed(dz)?;
        if nx >= self.grid.size[0] || nz >= self.grid.size[2] {
            return None;
        }
        let step_type = mob_path_type(self.grid, nx, node.ly, nz);
        let malus = step_type.malus_milli();
        if step_type != PathType::Open && malus >= 0 {
            return Some(AcceptedStep {
                index: local_index(self.grid.size, nx, node.ly, nz),
                lx: nx,
                ly: node.ly,
                lz: nz,
                step_type,
            });
        }
        if malus < 0 {
            if !node.can_jump_head {
                return None;
            }
            let up_y = node.ly + 1;
            let up = mob_path_type(self.grid, nx, up_y, nz);
            if up != PathType::Open && up.malus_milli() >= 0 {
                return Some(AcceptedStep {
                    index: local_index(self.grid.size, nx, up_y, nz),
                    lx: nx,
                    ly: up_y,
                    lz: nz,
                    step_type: up,
                });
            }
            return None;
        }
        for drop in 1..=MAX_FALL_DISTANCE {
            if node.ly <= drop {
                return None;
            }
            let land_y = node.ly - drop;
            let land = mob_path_type(self.grid, nx, land_y, nz);
            if land == PathType::Open {
                continue;
            }
            if land.malus_milli() >= 0 {
                return Some(AcceptedStep {
                    index: local_index(self.grid.size, nx, land_y, nz),
                    lx: nx,
                    ly: land_y,
                    lz: nz,
                    step_type: land,
                });
            }
            return None;
        }
        None
    }

    #[inline]
    fn offer_step(
        &self,
        space: &mut SearchSpace,
        node: &PoppedNode,
        step: AcceptedStep,
        is_diagonal: bool,
    ) {
        let dy = step.ly as i32 - node.ly as i32;
        let move_cost = step_cost_milli(is_diagonal, dy);
        let malus = step.step_type.malus_milli() as u32;
        let candidate = node.cost.saturating_add(move_cost).saturating_add(malus);
        let h = self.heuristic_milli(step.lx, step.ly, step.lz);
        offer(space, step.index, candidate, h, node.index);
    }

    #[inline]
    pub(super) fn expand(
        &self,
        space: &mut SearchSpace,
        index: u32,
        cost: u32,
        lx: u32,
        ly: u32,
        lz: u32,
    ) {
        let can_jump_head = ly + 2 < self.grid.size[1]
            && self
                .grid
                .table
                .path_type(self.grid.blocks[index as usize + 2])
                .malus_milli()
                >= 0;
        let node = PoppedNode {
            index,
            cost,
            lx,
            ly,
            lz,
            can_jump_head,
        };
        let mut cardinals = [None; 4];
        for (i, &(dx, dz)) in CARDINAL_ORDER.iter().enumerate() {
            if let Some(step) = self.find_accepted(&node, dx, dz) {
                cardinals[i] = Some(step);
                self.offer_step(space, &node, step, false);
            }
        }
        // Admit diagonals only when both flanking cardinals are passable without climbing.
        for i in 0..4 {
            let next = (i + 1) & 3;
            if let (Some(a), Some(b)) = (cardinals[i], cardinals[next])
                && a.ly <= node.ly
                && b.ly <= node.ly
                && a.step_type.malus_milli() >= 0
                && b.step_type.malus_milli() >= 0
            {
                let (dx_a, dz_a) = CARDINAL_ORDER[i];
                let (dx_b, dz_b) = CARDINAL_ORDER[next];
                if let Some(diag) = self.find_accepted(&node, dx_a + dx_b, dz_a + dz_b) {
                    self.offer_step(space, &node, diag, true);
                }
            }
        }
    }
}
