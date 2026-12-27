//! Overworld underground caves, worm/canyon carvers, local aquifers, and cave-wall springs.

mod aquifer;
mod carver;
mod noise;

use super::{
    HeightMap, OVERWORLD_WATER_TOP, SECTION_SHIFT, SECTION_SIZE, WORLD_MAX_Y, WORLD_MIN_Y,
    WorldgenParams, dense_index,
};
use aquifer::{
    AquiferChunkCache, CarvedFill, LAVA_SPRING_MIN_Y, SPRING_MIN_COVER, WATER_SPRING_MAX_Y,
    aquifer_fill, spring_candidate, spring_cavity_matches,
};
use carver::carving_mask_for;
use noise::{is_noise_cave_at, visit_chunk_noise_caves};

#[inline]
fn is_seabed_protected(y: i32, column_height: i32) -> bool {
    column_height <= OVERWORLD_WATER_TOP && y > column_height - 4
}

impl WorldgenParams {
    #[inline]
    fn carved_fill_block(&self, fill: CarvedFill, lava: u16) -> Option<u16> {
        match fill {
            CarvedFill::Air => Some(self.materials.air),
            CarvedFill::Water => Some(self.materials.water),
            CarvedFill::Lava => Some(lava),
            CarvedFill::Barrier => None,
        }
    }

    /// Returns true if the Overworld surface voxel `(x, surface_y, z)` is carved away.
    pub(crate) fn overworld_surface_carved(&self, x: i32, surface_y: i32, z: i32) -> bool {
        if !self.is_overworld()
            || surface_y <= WORLD_MIN_Y
            || surface_y >= WORLD_MAX_Y
            || is_seabed_protected(surface_y, surface_y)
        {
            return false;
        }
        let chunk_x = x >> SECTION_SHIFT;
        let chunk_z = z >> SECTION_SHIFT;
        let mask = carving_mask_for(self.seed, chunk_x, chunk_z);
        let carved = mask.is_carved(x & 15, surface_y, z & 15)
            || is_noise_cave_at(self, x, surface_y, z, surface_y);
        if !carved {
            return false;
        }
        aquifer_fill(self, x, surface_y, z, surface_y) != CarvedFill::Barrier
    }

    /// Evaluates one pre-spring Overworld terrain block (terrain + caves + aquifers).
    pub(super) fn overworld_pre_spring_block(&self, x: i32, y: i32, z: i32, lava: u16) -> u16 {
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y) {
            return self.materials.air;
        }
        let mut column = self.column_at(x, z);
        if y > column.height {
            return self.materials.air;
        }
        if y == WORLD_MIN_Y {
            return self.materials.bedrock;
        }
        if !is_seabed_protected(y, column.height) {
            let chunk_x = x >> SECTION_SHIFT;
            let chunk_z = z >> SECTION_SHIFT;
            let mask = carving_mask_for(self.seed, chunk_x, chunk_z);
            let carved =
                mask.is_carved(x & 15, y, z & 15) || is_noise_cave_at(self, x, y, z, column.height);
            if carved
                && let Some(block) =
                    self.carved_fill_block(aquifer_fill(self, x, y, z, column.height), lava)
            {
                return block;
            }
        }
        column.block_at(y)
    }

    /// Evaluates one post-spring Overworld terrain block (terrain + caves + aquifers + springs).
    pub(super) fn overworld_terrain_block_at(&self, x: i32, y: i32, z: i32, lava: u16) -> u16 {
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y) {
            return self.materials.air;
        }
        let mut column = self.column_at(x, z);
        let height = column.height;
        if y > height {
            return self.materials.air;
        }
        if y == WORLD_MIN_Y {
            return self.materials.bedrock;
        }
        let m = self.materials;
        if !is_seabed_protected(y, height) {
            let chunk_x = x >> SECTION_SHIFT;
            let chunk_z = z >> SECTION_SHIFT;
            let mask = carving_mask_for(self.seed, chunk_x, chunk_z);
            let carved =
                mask.is_carved(x & 15, y, z & 15) || is_noise_cave_at(self, x, y, z, height);
            if carved
                && let Some(block) =
                    self.carved_fill_block(aquifer_fill(self, x, y, z, height), lava)
            {
                return block;
            }
        }
        let block = column.block_at(y);
        if block == m.stone
            && y <= height - SPRING_MIN_COVER
            && let Some(fluid) = spring_candidate(self.seed, x, y, z, m.water, lava, m.air)
        {
            let above = self.overworld_pre_spring_block(x, y + 1, z, lava);
            let below = self.overworld_pre_spring_block(x, y - 1, z, lava);
            let horiz = [
                self.overworld_pre_spring_block(x - 1, y, z, lava),
                self.overworld_pre_spring_block(x + 1, y, z, lava),
                self.overworld_pre_spring_block(x, y, z - 1, lava),
                self.overworld_pre_spring_block(x, y, z + 1, lava),
            ];
            if spring_cavity_matches(above, below, horiz, m.air, m.water, lava) {
                return fluid;
            }
        }
        block
    }

    /// Carves 3D noise caves, worm/canyon carvers, aquifers, and cave-wall springs into an
    /// Overworld chunk buffer already populated by `write_terrain`.
    pub(super) fn apply_overworld_caves(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        heights: &HeightMap,
        lava: u16,
        dense: &mut [u16],
    ) {
        let base_x = chunk_x.wrapping_shl(SECTION_SHIFT);
        let base_z = chunk_z.wrapping_shl(SECTION_SHIFT);
        let m = self.materials;
        let mask = carving_mask_for(self.seed, chunk_x, chunk_z);
        let aquifers = AquiferChunkCache::new(self.seed, chunk_x, chunk_z);

        let mut max_surface_y = WORLD_MIN_Y;
        for row in heights {
            for &h in row {
                max_surface_y = max_surface_y.max(h);
            }
        }

        // Apply worm cave and canyon carvers first.
        if !mask.is_empty() {
            for lz in 0..SECTION_SIZE {
                let wz = base_z.wrapping_add(lz);
                for lx in 0..SECTION_SIZE {
                    let wx = base_x.wrapping_add(lx);
                    let height = heights[lz as usize][lx as usize];
                    let max_y = if height <= OVERWORLD_WATER_TOP {
                        height - 4
                    } else {
                        height
                    };
                    if max_y <= WORLD_MIN_Y {
                        continue;
                    }
                    for y in (WORLD_MIN_Y + 1)..=max_y {
                        if mask.is_carved(lx, y, lz)
                            && let Some(block) = self
                                .carved_fill_block(aquifers.fill_at(self, wx, y, wz, height), lava)
                        {
                            dense[dense_index(lx, y, lz)] = block;
                        }
                    }
                }
            }
        }

        // Union 3D noise caves (skip cells already carved by the carver mask).
        visit_chunk_noise_caves(self, base_x, base_z, heights, max_surface_y, |lx, y, lz| {
            let height = heights[lz as usize][lx as usize];
            if is_seabed_protected(y, height) || mask.is_carved(lx, y, lz) {
                return;
            }
            let wx = base_x.wrapping_add(lx);
            let wz = base_z.wrapping_add(lz);
            if let Some(block) =
                self.carved_fill_block(aquifers.fill_at(self, wx, y, wz, height), lava)
            {
                dense[dense_index(lx, y, lz)] = block;
            }
        });

        // Place cave-wall springs from the immutable pre-spring chunk snapshot.
        if m.water == m.air && lava == m.air {
            return;
        }
        let spring_top = (max_surface_y - SPRING_MIN_COVER).min(WATER_SPRING_MAX_Y);
        if spring_top < LAVA_SPRING_MIN_Y {
            return;
        }
        let mut pending: Vec<(usize, u16)> = Vec::new();
        for y in LAVA_SPRING_MIN_Y..=spring_top {
            for lz in 0..SECTION_SIZE {
                let wz = base_z.wrapping_add(lz);
                for lx in 0..SECTION_SIZE {
                    let height = heights[lz as usize][lx as usize];
                    if y > height - SPRING_MIN_COVER {
                        continue;
                    }
                    let idx = dense_index(lx, y, lz);
                    if dense[idx] != m.stone {
                        continue;
                    }
                    let wx = base_x.wrapping_add(lx);
                    let Some(fluid) = spring_candidate(self.seed, wx, y, wz, m.water, lava, m.air)
                    else {
                        continue;
                    };
                    let above = dense[dense_index(lx, y + 1, lz)];
                    let below = dense[dense_index(lx, y - 1, lz)];
                    let read_horiz = |nx: i32, nz: i32| -> u16 {
                        if (0..SECTION_SIZE).contains(&nx) && (0..SECTION_SIZE).contains(&nz) {
                            dense[dense_index(nx, y, nz)]
                        } else {
                            self.overworld_pre_spring_block(
                                base_x.wrapping_add(nx),
                                y,
                                base_z.wrapping_add(nz),
                                lava,
                            )
                        }
                    };
                    let horiz = [
                        read_horiz(lx - 1, lz),
                        read_horiz(lx + 1, lz),
                        read_horiz(lx, lz - 1),
                        read_horiz(lx, lz + 1),
                    ];
                    if spring_cavity_matches(above, below, horiz, m.air, m.water, lava) {
                        pending.push((idx, fluid));
                    }
                }
            }
        }
        for (idx, fluid) in pending {
            dense[idx] = fluid;
        }
    }
}

#[cfg(test)]
mod tests;
