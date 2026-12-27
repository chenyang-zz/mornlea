use super::biomes::TreeArchetype;
use super::*;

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

pub(super) struct GeneratedTree {
    pub(super) archetype: TreeArchetype,
    pub(super) oak: OakTree,
}

pub(super) fn branch_offset(dir: u8) -> (i32, i32) {
    match dir & 3 {
        0 => (1, 0),
        1 => (-1, 0),
        2 => (0, 1),
        _ => (0, -1),
    }
}

pub(super) fn oak_tree_block_at(tree: &OakTree, m: &Materials, x: i32, y: i32, z: i32) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return m.air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return m.oak_log;
    }
    for i in 0..tree.branch_count {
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

fn birch_tree_block_at(tree: &OakTree, m: &Materials, x: i32, y: i32, z: i32) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return m.air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return m.oak_log;
    }
    let dx = x.wrapping_sub(tree.root_x).abs();
    let dz = z.wrapping_sub(tree.root_z).abs();
    match y.wrapping_sub(top_y) {
        -2 if dx + dz <= 2 => m.leaves,
        -1 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => m.leaves,
        0 if dx <= 1 && dz <= 1 => m.leaves,
        1 if dx + dz <= 1 => m.leaves,
        2 if dx == 0 && dz == 0 => m.leaves,
        _ => m.air,
    }
}

fn conifer_tree_block_at(tree: &OakTree, m: &Materials, x: i32, y: i32, z: i32) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return m.air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return m.oak_log;
    }
    if y < tree.root_y + 2 {
        return m.air;
    }
    let dx = x.wrapping_sub(tree.root_x).abs();
    let dz = z.wrapping_sub(tree.root_z).abs();
    match y.wrapping_sub(top_y) {
        2 | 1 if dx == 0 && dz == 0 => m.leaves,
        0 if dx + dz <= 1 => m.leaves,
        -1 if dx <= 1 && dz <= 1 => m.leaves,
        -2 if dx + dz <= 1 => m.leaves,
        -3 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => m.leaves,
        -4 if dx <= 1 && dz <= 1 => m.leaves,
        -5 if dx <= 3 && dz <= 3 && dx + dz <= 4 => m.leaves,
        -6 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => m.leaves,
        -7 if dx <= 3 && dz <= 3 && dx + dz <= 4 => m.leaves,
        _ => m.air,
    }
}

fn swamp_oak_tree_block_at(tree: &OakTree, m: &Materials, x: i32, y: i32, z: i32) -> u16 {
    if tree.root_y < WORLD_MIN_Y || tree.root_y + tree.height + 1 >= WORLD_MAX_Y {
        return m.air;
    }
    let top_y = tree.root_y + tree.height - 1;
    if x == tree.root_x && z == tree.root_z && (tree.root_y..=top_y).contains(&y) {
        return m.oak_log;
    }
    if y < tree.root_y + 2 {
        return m.air;
    }
    let dx = x.wrapping_sub(tree.root_x).abs();
    let dz = z.wrapping_sub(tree.root_z).abs();
    if dx > vegetation::CROWN_RADIUS || dz > vegetation::CROWN_RADIUS {
        return m.air;
    }
    match y.wrapping_sub(top_y) {
        1 if dx <= 2 && dz <= 2 && !(dx == 2 && dz == 2) => m.leaves,
        0 | -1 if dx <= 3 && dz <= 3 && !(dx == 3 && dz == 3) => m.leaves,
        -2 if (dx == 3 || dz == 3)
            && !(dx == 3 && dz == 3)
            && ((x.wrapping_mul(31) ^ z.wrapping_mul(17) ^ tree.root_x) & 1 == 0) =>
        {
            m.leaves
        }
        _ => m.air,
    }
}

pub(super) fn tree_block_at(tree: &GeneratedTree, m: &Materials, x: i32, y: i32, z: i32) -> u16 {
    match tree.archetype {
        TreeArchetype::Oak => oak_tree_block_at(&tree.oak, m, x, y, z),
        TreeArchetype::Birch => birch_tree_block_at(&tree.oak, m, x, y, z),
        TreeArchetype::Conifer => conifer_tree_block_at(&tree.oak, m, x, y, z),
        TreeArchetype::SwampOak => swamp_oak_tree_block_at(&tree.oak, m, x, y, z),
        TreeArchetype::None => m.air,
    }
}

impl WorldgenParams {
    pub(super) fn tree_for_cell(&self, cell_x: i32, cell_z: i32) -> Option<GeneratedTree> {
        let hash = ore_hash(self.seed, cell_x, 0, cell_z, OAK_TREE_SALT);
        let (x, z) = self.tree_root_coords(cell_x, cell_z, hash)?;
        let mut column = self.column_at(x, z);
        let archetype = if self.is_overworld() {
            let rule = column.biome.rule();
            if rule.tree == TreeArchetype::None
                || vegetation::density_roll(hash) >= rule.tree_density
            {
                return None;
            }
            rule.tree
        } else {
            TreeArchetype::Oak
        };

        let (height, fluffy, rare, branch_count, branch_dir) = match archetype {
            TreeArchetype::Oak => {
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
                (height, fluffy, rare, branch_count, branch_dir)
            }
            TreeArchetype::Birch => (
                (6 + ((hash >> 7) & 0x7F) % 3) as i32,
                false,
                false,
                0,
                [0, 0],
            ),
            TreeArchetype::Conifer => (
                (7 + ((hash >> 7) & 0x7F) % 4) as i32,
                false,
                false,
                0,
                [0, 0],
            ),
            TreeArchetype::SwampOak => (
                (5 + ((hash >> 7) & 0x7F) % 3) as i32,
                false,
                false,
                0,
                [0, 0],
            ),
            TreeArchetype::None => return None,
        };

        let root_y = column.height + 1;
        if column.surface_block() != self.materials.grass
            || root_y + height + 1 >= WORLD_MAX_Y
            || (self.is_overworld() && self.overworld_surface_carved(x, column.height, z))
        {
            return None;
        }
        for y in root_y..root_y + height {
            if column.block_at(y) != self.materials.air {
                return None;
            }
        }
        Some(GeneratedTree {
            archetype,
            oak: OakTree {
                root_x: x,
                root_y,
                root_z: z,
                height,
                fluffy,
                rare,
                branch_count,
                branch_dir,
            },
        })
    }

    #[cfg(test)]
    pub(super) fn oak_tree_for_cell(&self, cell_x: i32, cell_z: i32) -> Option<OakTree> {
        self.tree_for_cell(cell_x, cell_z).map(|tree| tree.oak)
    }

    #[cfg(test)]
    pub(super) fn tree_block_at(&self, x: i32, y: i32, z: i32) -> (u16, i32) {
        self.tree_block_at_column(x, y, z, i32::MIN)
    }

    pub(super) fn tree_block_at_column(
        &self,
        x: i32,
        y: i32,
        z: i32,
        column_height: i32,
    ) -> (u16, i32) {
        let mut top = WORLD_MIN_Y - 1;
        let m = self.materials;
        let mut leaf = false;
        for cell_z in self.oak_cells(z, 1) {
            for cell_x in self.oak_cells(x, 1) {
                let Some(tree) = self.tree_for_cell(cell_x, cell_z) else {
                    continue;
                };
                let block = tree_block_at(&tree, &self.materials, x, y, z);
                if block == m.oak_log {
                    return (m.oak_log, y);
                }
                if block == m.leaves {
                    leaf = true;
                }
                if self.is_overworld() {
                    let last = tree.oak.root_y + tree.oak.height + 1;
                    for ty in (tree.oak.root_y.max(top + 1)..=last).rev() {
                        if tree_block_at(&tree, &m, x, ty, z) != m.air
                            && (ty > column_height || self.terrain_block_at(x, ty, z) == m.air)
                        {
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
                let Some(tree) = self.tree_for_cell(cell_x, cell_z) else {
                    continue;
                };
                let span = |root: i32, base: i32| {
                    let local = root - base;
                    (local - vegetation::CROWN_RADIUS).max(0)
                        ..=(local + vegetation::CROWN_RADIUS).min(SECTION_SIZE - 1)
                };
                for y in tree.oak.root_y..=tree.oak.root_y + tree.oak.height + 1 {
                    for lz in span(tree.oak.root_z, base_z) {
                        for lx in span(tree.oak.root_x, base_x) {
                            let block = tree_block_at(&tree, &m, base_x + lx, y, base_z + lz);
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
