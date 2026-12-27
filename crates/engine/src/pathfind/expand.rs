use super::classify::{GridView, mob_path_type_at};
use super::heap::MAX_HEAP_F;
use super::{SearchSpace, offer};
use crate::native::contracts::pathfind::PathType;

const CLOCKWISE_CARDINALS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
const MAX_FALL_DISTANCE: u32 = 3;

#[inline]
const fn door_face_bit(kind: PathType) -> u8 {
    match kind {
        PathType::DoorOpenPosX => 1 << 0,
        PathType::DoorOpenNegX => 1 << 1,
        PathType::DoorOpenPosZ => 1 << 2,
        PathType::DoorOpenNegZ => 1 << 3,
        _ => 0,
    }
}

#[inline]
const fn cardinal_face_bit(dx: i32, dz: i32) -> u8 {
    match (dx, dz) {
        (1, 0) => 1 << 0,
        (-1, 0) => 1 << 1,
        (0, 1) => 1 << 2,
        (0, -1) => 1 << 3,
        _ => 0,
    }
}

#[inline]
const fn step_cost_milli(is_diagonal: bool, dy: i32) -> u32 {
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
    source_panel_mask: u8,
    climb_exit_mask: u8,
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
    fn panel_bit_at(&self, idx: u32, ly: u32) -> u8 {
        match self.grid.block_type(self.grid.blocks[idx as usize]) {
            PathType::DoorUpper if ly > 0 => {
                door_face_bit(self.grid.block_type(self.grid.blocks[idx as usize - 1]))
            }
            kind => door_face_bit(kind),
        }
    }

    #[inline]
    fn cell_panel_mask(&self, idx: u32, ly: u32) -> u8 {
        self.panel_bit_at(idx, ly) | self.panel_bit_at(idx + 1, ly + 1)
    }

    #[inline]
    fn column_has_door_panel(&self, col_base: u32, y_lo: u32, y_hi: u32) -> bool {
        for y in y_lo..=y_hi {
            if self.panel_bit_at(col_base + y, y) != 0 {
                return true;
            }
        }
        false
    }

    #[inline]
    pub(super) fn dist_sq(&self, lx: u32, ly: u32, lz: u32) -> u128 {
        let dx = i64::from(lx).abs_diff(self.goal_rel[0]) as u128;
        let dy = i64::from(ly).abs_diff(self.goal_rel[1]) as u128;
        let dz = i64::from(lz).abs_diff(self.goal_rel[2]) as u128;
        dx * dx + dy * dy + dz * dz
    }

    #[inline]
    pub(super) fn heuristic_milli(&self, lx: u32, ly: u32, lz: u32) -> u32 {
        let dx = i64::from(lx).abs_diff(self.goal_rel[0]) as f64;
        let dy = i64::from(ly).abs_diff(self.goal_rel[1]) as f64;
        let dz = i64::from(lz).abs_diff(self.goal_rel[2]) as f64;
        ((dx * dx + dy * dy + dz * dz).sqrt() * 1000.0).min(MAX_HEAP_F as f64) as u32
    }

    #[inline]
    fn find_accepted(&self, node: &PoppedNode, dx: i32, dz: i32) -> Option<AcceptedStep> {
        let exit = cardinal_face_bit(dx, dz);
        let entry = cardinal_face_bit(-dx, -dz);
        let nx = node.lx.checked_add_signed(dx)?;
        let nz = node.lz.checked_add_signed(dz)?;
        if nx >= self.grid.size[0] || nz >= self.grid.size[2] {
            return None;
        }
        let col_base = nx * self.grid.stride_x + nz * self.grid.size[1];
        let same_idx = col_base + node.ly;
        let step_type = mob_path_type_at(self.grid, same_idx as usize, nx, node.ly, nz);
        let malus = step_type.malus_milli();
        let same_panels = if entry != 0 {
            self.cell_panel_mask(same_idx, node.ly)
        } else {
            0
        };
        if step_type != PathType::Open && malus >= 0 {
            if (node.source_panel_mask & exit) != 0 || (same_panels & entry) != 0 {
                return None;
            }
            return Some(AcceptedStep {
                index: same_idx,
                lx: nx,
                ly: node.ly,
                lz: nz,
                step_type,
            });
        }
        if malus < 0 {
            if !node.can_jump_head || (node.climb_exit_mask & exit) != 0 {
                return None;
            }
            let up_y = node.ly + 1;
            let up_idx = same_idx + 1;
            let up = mob_path_type_at(self.grid, up_idx as usize, nx, up_y, nz);
            if up != PathType::Open && up.malus_milli() >= 0 {
                if entry != 0 && (self.cell_panel_mask(up_idx, up_y) & entry) != 0 {
                    return None;
                }
                return Some(AcceptedStep {
                    index: up_idx,
                    lx: nx,
                    ly: up_y,
                    lz: nz,
                    step_type: up,
                });
            }
            return None;
        }
        if (node.source_panel_mask & exit) != 0 || (same_panels & entry) != 0 {
            return None;
        }
        for drop in 1..=MAX_FALL_DISTANCE {
            if node.ly <= drop {
                return None;
            }
            let land_y = node.ly - drop;
            let land_idx = same_idx - drop;
            let land = mob_path_type_at(self.grid, land_idx as usize, nx, land_y, nz);
            if land == PathType::Open {
                continue;
            }
            if land.malus_milli() >= 0 {
                return Some(AcceptedStep {
                    index: land_idx,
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
        offer(space, step.index, candidate, node.index, || {
            self.heuristic_milli(step.lx, step.ly, step.lz)
        });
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
                .block_type(self.grid.blocks[index as usize + 2])
                .malus_milli()
                >= 0;
        let source_panel_mask = self.cell_panel_mask(index, ly);
        let climb_exit_mask = if can_jump_head {
            self.panel_bit_at(index + 1, ly + 1) | self.panel_bit_at(index + 2, ly + 2)
        } else {
            0
        };
        let node = PoppedNode {
            index,
            cost,
            lx,
            ly,
            lz,
            can_jump_head,
            source_panel_mask,
            climb_exit_mask,
        };
        let mut cardinals = [None; 4];
        for (i, &(dx, dz)) in CLOCKWISE_CARDINALS.iter().enumerate() {
            if let Some(step) = self.find_accepted(&node, dx, dz) {
                cardinals[i] = Some(step);
                self.offer_step(space, &node, step, false);
            }
        }
        if node.source_panel_mask != 0 {
            return;
        }
        for i in 0..4 {
            let next = (i + 1) & 3;
            if let (Some(a), Some(b)) = (cardinals[i], cardinals[next])
                && a.ly <= node.ly
                && b.ly <= node.ly
            {
                let (dx_a, dz_a) = CLOCKWISE_CARDINALS[i];
                let (dx_b, dz_b) = CLOCKWISE_CARDINALS[next];
                if let Some(diag) = self.find_accepted(&node, dx_a + dx_b, dz_a + dz_b) {
                    if diag.ly > node.ly {
                        let a_head2 = (a.index + (node.ly + 2 - a.ly)) as usize;
                        let b_head2 = (b.index + (node.ly + 2 - b.ly)) as usize;
                        if self.panel_bit_at(index + 2, ly + 2) != 0
                            || self
                                .grid
                                .block_type(self.grid.blocks[a_head2])
                                .malus_milli()
                                < 0
                            || self
                                .grid
                                .block_type(self.grid.blocks[b_head2])
                                .malus_milli()
                                < 0
                        {
                            continue;
                        }
                    }
                    let y_lo = diag.ly.min(node.ly);
                    let y_hi = diag.ly.max(node.ly) + 1;
                    let col_a = a.index - a.ly;
                    let col_b = b.index - b.ly;
                    let col_diag = diag.index - diag.ly;
                    if self.column_has_door_panel(col_a, y_lo, y_hi)
                        || self.column_has_door_panel(col_b, y_lo, y_hi)
                        || self.column_has_door_panel(col_diag, y_lo, y_hi)
                    {
                        continue;
                    }
                    self.offer_step(space, &node, diag, true);
                }
            }
        }
    }
}
