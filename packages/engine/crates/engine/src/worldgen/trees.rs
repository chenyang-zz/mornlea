use super::*;

/// Candidate oak tree: world root coordinates, trunk height, and hash-derived
/// shape parameters.
///
/// `fluffy` applies only to normal trees (rare trees always use the large
/// rounded crown). `branch_count` is `0` for normal trees and `1..=2` for rare
/// trees; `branch_dir` directions map through `branch_offset` (second entry
/// ignored when `branch_count < 2`).
pub(super) struct OakTree {
    pub(super) root_x: i32,
    pub(super) root_y: i32,
    pub(super) root_z: i32,
    pub(super) height: i32,
    pub(super) fluffy: bool,
    pub(super) rare: bool,
    pub(super) branch_count: u8,
    pub(super) branch_dir: [u8; 2],
}

/// Horizontal unit vector for branch direction code (`0 = +X, 1 = -X, 2 = +Z, 3 = -Z`).
/// Masked with `& 3` so out-of-range inputs still map cleanly without panicking.
pub(super) fn branch_offset(dir: u8) -> (i32, i32) {
    match dir & 3 {
        0 => (1, 0),
        1 => (-1, 0),
        2 => (0, 1),
        _ => (0, -1),
    }
}

/// Evaluates an oak tree's block at world `(x, y, z)`, with trunk and branches
/// taking precedence over leaves.
///
/// Normal crowns have four frozen tiers (two corner-clipped 5x5s, a 3x3, and a
/// top plus; fluffy adds one extra plus layer above). Rare crowns stack larger
/// corner-clipped tiers up to radius 3, with horizontal 3-block log branches at
/// `top_y - 4 - i` along `branch_dir[i]`. Callers filter placement against air.
pub(super) fn oak_tree_block_at(tree: &OakTree, m: &Materials, x: i32, y: i32, z: i32) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return m.air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return m.oak_log;
    }
    for i in 0..tree.branch_count {
        // Branch `i` sits at `top_y - 4 - i`, extending 1..=3 cells strictly along axis.
        let (dx, dz) = branch_offset(tree.branch_dir[i as usize]);
        if y != top_y - 4 - i32::from(i) {
            continue;
        }
        let along = x
            .wrapping_sub(tree.root_x)
            .wrapping_mul(dx)
            .wrapping_add(z.wrapping_sub(tree.root_z).wrapping_mul(dz));
        let side = z
            .wrapping_sub(tree.root_z)
            .wrapping_mul(dx)
            .wrapping_sub(x.wrapping_sub(tree.root_x).wrapping_mul(dz));
        if (1..=3).contains(&along) && side == 0 {
            return m.oak_log;
        }
    }
    let dx = x.wrapping_sub(tree.root_x).abs();
    let dz = z.wrapping_sub(tree.root_z).abs();
    // Pointwise probe queries may hand in a Y outside the world range before
    // any layer guard runs; wrapping subtraction keeps debug overflow checks
    // quiet and mirrors Go int32 wrap semantics, so extreme Y simply misses
    // every crown layer and resolves to air.
    if tree.rare {
        return match y.wrapping_sub(top_y) {
            -3 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => m.leaves,
            -2 | -1 if dx <= 3 && dz <= 3 && !(dx == 3 && dz == 3) => m.leaves,
            0 if dx <= 2 && dz <= 2 => m.leaves,
            1 if dx <= 1 && dz <= 1 => m.leaves,
            2 if dx + dz <= 1 => m.leaves,
            _ => m.air,
        };
    }
    match y.wrapping_sub(top_y) {
        -2 | -1 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => m.leaves,
        0 if dx <= 1 && dz <= 1 => m.leaves,
        1 if dx + dz <= 1 => m.leaves,
        2 if tree.fluffy && dx + dz <= 1 => m.leaves,
        _ => m.air,
    }
}

impl WorldgenParams {
    /// The root must stand on grass and the crown must fit in the world.
    /// Only the trunk needs clear space. Obstructed branches are clipped on placement.
    pub(super) fn oak_tree_for_cell(&self, cell_x: i32, cell_z: i32) -> Option<OakTree> {
        let hash = ore_hash(self.seed, cell_x, 0, cell_z, OAK_TREE_SALT);
        let (x, z) = self.oak_root(cell_x, cell_z, hash)?;
        let rare = ((hash >> 14) & 0xFF) < 21;
        let height = if rare {
            (8 + ((hash >> 23) & 7) % 5) as i32
        } else {
            (5 + ((hash >> 7) & 0x7F) % 3) as i32
        };
        let fluffy = !rare && (hash >> 22) & 1 == 1;
        let branch_count = if rare {
            (1 + ((hash >> 26) & 1)) as u8
        } else {
            0
        };
        let branch_dir = [((hash >> 27) & 3) as u8, ((hash >> 29) & 3) as u8];
        let mut column = self.column_at(x, z);
        let root_y = column.height + 1;
        if column.surface_block() != self.materials.grass || root_y + height + 1 >= WORLD_MAX_Y {
            return None;
        }
        for y in root_y..root_y + height {
            if column.block_at(y) != self.materials.air {
                return None;
            }
        }
        Some(OakTree {
            root_x: x,
            root_y,
            root_z: z,
            height,
            fluffy,
            rare,
            branch_count,
            branch_dir,
        })
    }

    pub(super) fn tree_block_at(&self, x: i32, y: i32, z: i32) -> (u16, i32) {
        let mut top = WORLD_MIN_Y - 1;
        let m = self.materials;
        let mut leaf = false;
        for cell_z in self.oak_cells(z, 1) {
            for cell_x in self.oak_cells(x, 1) {
                let Some(tree) = self.oak_tree_for_cell(cell_x, cell_z) else {
                    continue;
                };
                let block = oak_tree_block_at(&tree, &self.materials, x, y, z);
                if block == m.oak_log {
                    return (m.oak_log, y);
                }
                if block == m.leaves {
                    leaf = true;
                }
                if self.is_overworld() {
                    // A point probe needs the highest canopy at this X/Z even
                    // when the requested cell is in a gap below the leaves.
                    let last = tree.root_y + tree.height + 1;
                    for ty in (tree.root_y.max(top + 1)..=last).rev() {
                        if oak_tree_block_at(&tree, &m, x, ty, z) != m.air {
                            top = ty;
                            break;
                        }
                    }
                }
            }
        }
        (if leaf { m.leaves } else { m.air }, top)
    }

    pub(super) fn apply_oak_trees(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        dense: &mut [u16],
        tops: &mut HeightMap,
    ) {
        let m = self.materials;
        let base_x = chunk_x.wrapping_shl(SECTION_SHIFT);
        let base_z = chunk_z.wrapping_shl(SECTION_SHIFT);
        for cell_z in self.oak_cells(base_z, SECTION_SIZE) {
            for cell_x in self.oak_cells(base_x, SECTION_SIZE) {
                let Some(tree) = self.oak_tree_for_cell(cell_x, cell_z) else {
                    continue;
                };
                let span = |root: i32, base: i32| {
                    let local = root - base;
                    (local - vegetation::CROWN_RADIUS).max(0)
                        ..=(local + vegetation::CROWN_RADIUS).min(SECTION_SIZE - 1)
                };
                for y in tree.root_y..=tree.root_y + tree.height + 1 {
                    for lz in span(tree.root_z, base_z) {
                        for lx in span(tree.root_x, base_x) {
                            let block = oak_tree_block_at(&tree, &m, base_x + lx, y, base_z + lz);
                            if block == m.air {
                                continue;
                            }
                            let index = dense_index(lx, y, lz);
                            let current = dense[index];
                            if current == m.air || (current == m.leaves && block == m.oak_log) {
                                dense[index] = block;
                                let top = &mut tops[lz as usize][lx as usize];
                                *top = (*top).max(y);
                            }
                        }
                    }
                }
            }
        }
    }
}
