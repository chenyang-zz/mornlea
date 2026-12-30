mod distances;
mod shapes;
pub(super) use shapes::*;

use super::biomes::{CoreBiome, TreeArchetype};
use super::*;
use crate::native::contracts::world::LeafDistancePalette;
use distances::{LeafDistanceGrid, archetype_species};

impl WorldgenParams {
    pub(super) fn is_tree_log(&self, block: u16) -> bool {
        if block == self.materials.oak_log {
            return true;
        }
        match self.preset {
            TerrainPreset::Overworld { vegetation, .. } => vegetation.is_log(block),
            _ => false,
        }
    }

    fn leaf_distances(&self) -> Option<LeafDistancePalette> {
        match self.preset {
            TerrainPreset::Overworld { leaf_distances, .. } => leaf_distances,
            _ => None,
        }
    }

    pub(super) fn is_tree_leaves(&self, block: u16) -> bool {
        if block == self.materials.leaves {
            return true;
        }
        match self.preset {
            TerrainPreset::Overworld {
                vegetation,
                leaf_distances,
                ..
            } => {
                vegetation.is_leaves(block)
                    || leaf_distances.is_some_and(|palette| palette.contains_leaf(block))
            }
            _ => false,
        }
    }

    pub(super) fn wood_for_archetype(&self, archetype: TreeArchetype) -> TreeWood {
        let m = self.materials;
        match self.preset {
            TerrainPreset::Overworld { vegetation: v, .. } => match archetype {
                TreeArchetype::Birch => TreeWood {
                    log: v.birch_log,
                    leaves: v.birch_leaves,
                },
                TreeArchetype::Conifer => TreeWood {
                    log: v.spruce_log,
                    leaves: v.spruce_leaves,
                },
                TreeArchetype::Jungle => TreeWood {
                    log: v.jungle_log,
                    leaves: v.jungle_leaves,
                },
                TreeArchetype::Acacia => TreeWood {
                    log: v.acacia_log,
                    leaves: v.acacia_leaves,
                },
                TreeArchetype::Oak | TreeArchetype::SwampOak | TreeArchetype::None => TreeWood {
                    log: m.oak_log,
                    leaves: m.leaves,
                },
            },
            _ => TreeWood {
                log: m.oak_log,
                leaves: m.leaves,
            },
        }
    }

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
            if column.biome == CoreBiome::Forest && ((hash >> 32) & 0xFF) < 51 {
                TreeArchetype::Birch
            } else {
                rule.tree
            }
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
            TreeArchetype::Jungle => {
                let height = (7 + ((hash >> 7) & 0x7F) % 5) as i32;
                let fluffy = (hash >> 22) & 1 == 1;
                (height, fluffy, false, 0, [0, 0])
            }
            TreeArchetype::Acacia => {
                let vertical = (3 + ((hash >> 7) & 1)) as i32;
                let lean_dir = ((hash >> 27) & 3) as u8;
                let has_fork = u8::from(((hash >> 26) & 1) == 1);
                let fork_dir = (lean_dir + 1 + (((hash >> 29) % 3) as u8)) & 3;
                (vertical + 2, false, false, has_fork, [lean_dir, fork_dir])
            }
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
            wood: self.wood_for_archetype(archetype),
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
        let air = self.materials.air;
        let mut found = air;
        let leaf_distances = self.leaf_distances();
        for cell_z in self.oak_cells(z, 1) {
            for cell_x in self.oak_cells(x, 1) {
                let Some(tree) = self.tree_for_cell(cell_x, cell_z) else {
                    continue;
                };
                let block = tree_block_at(&tree, air, x, y, z);
                if block != air {
                    if self.is_tree_log(block) {
                        return (block, y);
                    }
                    if found == air {
                        found = match leaf_distances {
                            Some(palette) => {
                                let grid = LeafDistanceGrid::from_tree(&tree, air);
                                let cell = grid.cell(
                                    x.wrapping_sub(tree.oak.root_x),
                                    y.wrapping_sub(tree.oak.root_y),
                                    z.wrapping_sub(tree.oak.root_z),
                                );
                                let leaf_ids =
                                    palette.for_species(archetype_species(tree.archetype));
                                LeafDistanceGrid::block_for_cell(cell, tree.wood.log, leaf_ids, air)
                            }
                            None => block,
                        };
                    }
                }
                if self.is_overworld() {
                    let last = tree.oak.root_y + tree.oak.height + 1;
                    for ty in (tree.oak.root_y.max(top + 1)..=last).rev() {
                        if tree_block_at(&tree, air, x, ty, z) != air
                            && (ty > column_height || self.terrain_block_at(x, ty, z) == air)
                        {
                            top = ty;
                            break;
                        }
                    }
                }
            }
        }
        (found, top)
    }

    pub(super) fn apply_oak_trees(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        dense: &mut [u16],
        tops: &mut HeightMap,
    ) {
        let air = self.materials.air;
        let radius = self.crown_radius();
        let base_x = chunk_x.wrapping_shl(SECTION_SHIFT);
        let base_z = chunk_z.wrapping_shl(SECTION_SHIFT);
        let leaf_distances = self.leaf_distances();
        for cell_z in self.oak_cells(base_z, SECTION_SIZE) {
            for cell_x in self.oak_cells(base_x, SECTION_SIZE) {
                let Some(tree) = self.tree_for_cell(cell_x, cell_z) else {
                    continue;
                };
                let span = |root: i32, base: i32| {
                    let local = root.wrapping_sub(base);
                    (local - radius).max(0)..=(local + radius).min(SECTION_SIZE - 1)
                };
                let lz_range = span(tree.oak.root_z, base_z);
                let lx_range = span(tree.oak.root_x, base_x);
                if lz_range.is_empty() || lx_range.is_empty() {
                    continue;
                }
                let distance_grid = leaf_distances.map(|palette| {
                    (
                        LeafDistanceGrid::from_tree(&tree, air),
                        *palette.for_species(archetype_species(tree.archetype)),
                    )
                });
                for y in tree.oak.root_y..=tree.oak.root_y + tree.oak.height + 1 {
                    let dy = y.wrapping_sub(tree.oak.root_y);
                    for lz in lz_range.clone() {
                        let wz = base_z.wrapping_add(lz);
                        let dz = wz.wrapping_sub(tree.oak.root_z);
                        for lx in lx_range.clone() {
                            let wx = base_x.wrapping_add(lx);
                            let block = match &distance_grid {
                                Some((grid, leaf_ids)) => LeafDistanceGrid::block_for_cell(
                                    grid.cell(wx.wrapping_sub(tree.oak.root_x), dy, dz),
                                    tree.wood.log,
                                    leaf_ids,
                                    air,
                                ),
                                None => tree_block_at(&tree, air, wx, y, wz),
                            };
                            if block == air {
                                continue;
                            }
                            let index = dense_index(lx, y, lz);
                            let current = dense[index];
                            if current == air
                                || (self.is_tree_leaves(current) && self.is_tree_log(block))
                            {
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
