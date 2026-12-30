use super::super::biomes::TreeArchetype;
use super::super::vegetation::OVERWORLD_CROWN_RADIUS;
use super::shapes::{GeneratedTree, tree_block_at};
use crate::native::contracts::world::TreeSpecies;

const RADIUS: i32 = OVERWORLD_CROWN_RADIUS;
const SPAN_XZ: usize = (RADIUS as usize) * 2 + 1;
const SPAN_Y: usize = 16;
const PLANE: usize = SPAN_XZ * SPAN_XZ;
const GRID_VOLUME: usize = PLANE * SPAN_Y;

const CELL_LOG: u8 = 0;
const MAX_LEAF_DISTANCE: u8 = 7;
const CELL_AIR: u8 = u8::MAX;

#[inline]
const fn cell_index(ix: usize, iy: usize, iz: usize) -> usize {
    iy * PLANE + iz * SPAN_XZ + ix
}

pub(super) const fn archetype_species(archetype: TreeArchetype) -> TreeSpecies {
    match archetype {
        TreeArchetype::Birch => TreeSpecies::Birch,
        TreeArchetype::Conifer => TreeSpecies::Spruce,
        TreeArchetype::Jungle => TreeSpecies::Jungle,
        TreeArchetype::Acacia => TreeSpecies::Acacia,
        TreeArchetype::Oak | TreeArchetype::SwampOak | TreeArchetype::None => TreeSpecies::Oak,
    }
}

pub(super) struct LeafDistanceGrid {
    cells: [u8; GRID_VOLUME],
    dy_len: usize,
}

impl LeafDistanceGrid {
    pub(super) fn from_tree(tree: &GeneratedTree, air: u16) -> Self {
        let raw_dy = (tree.oak.height + 2).max(0) as usize;
        debug_assert!(raw_dy <= SPAN_Y);
        let dy_len = raw_dy.min(SPAN_Y);
        let mut cells = [CELL_AIR; GRID_VOLUME];
        let mut queue = [0u16; GRID_VOLUME];
        let mut head = 0usize;
        let mut tail = 0usize;

        for iy in 0..dy_len {
            let wy = tree.oak.root_y.wrapping_add(iy as i32);
            for iz in 0..SPAN_XZ {
                let dz = iz as i32 - RADIUS;
                let wz = tree.oak.root_z.wrapping_add(dz);
                for ix in 0..SPAN_XZ {
                    let dx = ix as i32 - RADIUS;
                    let wx = tree.oak.root_x.wrapping_add(dx);
                    let block = tree_block_at(tree, air, wx, wy, wz);
                    if block == air {
                        continue;
                    }
                    let idx = cell_index(ix, iy, iz);
                    if block == tree.wood.log {
                        cells[idx] = CELL_LOG;
                        queue[tail] = idx as u16;
                        tail += 1;
                    } else {
                        cells[idx] = MAX_LEAF_DISTANCE;
                    }
                }
            }
        }

        while head < tail {
            let idx = queue[head] as usize;
            head += 1;
            let next = cells[idx] + 1;
            if next >= MAX_LEAF_DISTANCE {
                continue;
            }
            let iy = idx / PLANE;
            let rem = idx % PLANE;
            let iz = rem / SPAN_XZ;
            let ix = rem % SPAN_XZ;

            let neighbors = [
                (ix > 0).then(|| idx - 1),
                (ix + 1 < SPAN_XZ).then(|| idx + 1),
                (iz > 0).then(|| idx - SPAN_XZ),
                (iz + 1 < SPAN_XZ).then(|| idx + SPAN_XZ),
                (iy > 0).then(|| idx - PLANE),
                (iy + 1 < dy_len).then(|| idx + PLANE),
            ];
            for neighbor in neighbors.into_iter().flatten() {
                if cells[neighbor] == MAX_LEAF_DISTANCE {
                    cells[neighbor] = next;
                    if next + 1 < MAX_LEAF_DISTANCE {
                        queue[tail] = neighbor as u16;
                        tail += 1;
                    }
                }
            }
        }

        Self { cells, dy_len }
    }

    #[inline]
    pub(super) fn cell(&self, dx: i32, dy: i32, dz: i32) -> u8 {
        if !(-RADIUS..=RADIUS).contains(&dx)
            || !(-RADIUS..=RADIUS).contains(&dz)
            || dy < 0
            || (dy as usize) >= self.dy_len
        {
            return CELL_AIR;
        }
        self.cells[cell_index((dx + RADIUS) as usize, dy as usize, (dz + RADIUS) as usize)]
    }

    #[inline]
    pub(super) fn block_for_cell(cell: u8, log: u16, leaf_ids: &[u16; 7], air: u16) -> u16 {
        match cell {
            CELL_AIR => air,
            CELL_LOG => log,
            distance => leaf_ids[(distance - 1).min(MAX_LEAF_DISTANCE - 1) as usize],
        }
    }
}

#[cfg(test)]
#[path = "distances_tests.rs"]
mod tests;
