mod biomes;
mod caves;
mod climate;
mod depths;
mod flat;
mod flora;
mod noise;
mod ores;
pub(crate) mod spawn;
mod terrain;
mod trees;
mod vegetation;
use crate::native::contracts::world::{
    LeafDistancePalette, OverworldBiomes, OverworldUnderground, OverworldVegetation,
};
use trees::*;
mod tree_blocks;
pub(crate) use tree_blocks::*;
mod probe;
pub(crate) use probe::*;

pub(crate) const WORLD_MIN_Y: i32 = -64;
pub(crate) const WORLD_MAX_Y: i32 = 320;
pub(crate) const SECTION_SIZE: i32 = 16;
pub(crate) const SECTION_SHIFT: u32 = 4;
pub(crate) const CHUNK_VOLUME: usize =
    (SECTION_SIZE as usize) * (SECTION_SIZE as usize) * ((WORLD_MAX_Y - WORLD_MIN_Y) as usize);

const SEA_LEVEL: f64 = 64.0;
pub(crate) const SEA_LEVEL_Y: i32 = 64;
const OVERWORLD_SEA_LEVEL: i32 = 63;
const OVERWORLD_WATER_TOP: i32 = OVERWORLD_SEA_LEVEL - 1;
const TERRAIN_AMP: f64 = 48.0;
const TERRAIN_SCALE: f64 = 1.0 / 256.0;
const OCTAVES: usize = 5;
const LACUNARITY: f64 = 2.0;
const GAIN: f64 = 0.5;
const SOIL_DEPTH: i32 = 4;

const SNOW_LINE: i32 = 88;
const SAND_LINE: i32 = 62;
const CLAY_NOISE_SCALE: f64 = 1.0 / 96.0;
const CLAY_NOISE_OFFSET_X: i32 = 417;
const CLAY_NOISE_OFFSET_Z: i32 = -193;
const CLAY_NOISE_THRESHOLD: f64 = 0.18;
const GRAVEL_NOISE_SCALE: f64 = 1.0 / 72.0;
const GRAVEL_NOISE_OFFSET_X: i32 = -271;
const GRAVEL_NOISE_OFFSET_Z: i32 = 613;
const GRAVEL_NOISE_THRESHOLD: f64 = 0.22;
const GRAVEL_MAX_DEPTH: i32 = 10;

const COAL_MAX_Y: i32 = 96;
const IRON_MAX_Y: i32 = 48;
const COAL_ODDS: u64 = 2048;
const IRON_ODDS: u64 = 4096;
const COAL_SALT: u64 = 0x9E37_79B9_7F4A_7C15;
const IRON_SALT: u64 = 0xC2B2_AE3D_27D4_EB4F;

const OAK_TREE_CELL_SHIFT: u32 = 3;
const OAK_TREE_SALT: u64 = 0xA24B_AED4_963E_E407;

const TREE_BLOCKS_SALT: u64 = 0x5341_504C_5452_4545;

const TREE_BLOCKS_OAK_LOG: u16 = 17;
const TREE_BLOCKS_LEAVES: u16 = 19;

const TREE_BLOCKS_MAX_RECORDS: usize = 128;

const SHORT_GRASS_GENERATION_SALT: u64 = 0x5348_4F52_5447_5253;

#[derive(Clone, Copy)]
pub(crate) struct Materials {
    pub air: u16,
    pub stone: u16,
    pub dirt: u16,
    pub grass: u16,
    pub bedrock: u16,
    pub snow: u16,
    pub sand: u16,
    pub clay: u16,
    pub gravel: u16,
    pub iron_ore: u16,
    pub coal_ore: u16,
    pub oak_log: u16,
    pub leaves: u16,
    pub water: u16,
    pub short_grass: u16,
}

impl Materials {
    const RUNTIME_TREE: Materials = Materials {
        air: 0,
        stone: 1,
        dirt: 1,
        grass: 1,
        bedrock: 1,
        snow: 1,
        sand: 1,
        clay: 1,
        gravel: 1,
        iron_ore: 1,
        coal_ore: 1,
        oak_log: TREE_BLOCKS_OAK_LOG,
        leaves: TREE_BLOCKS_LEAVES,
        water: 1,
        short_grass: 1,
    };

    pub(crate) fn as_array(&self) -> [u16; 15] {
        [
            self.air,
            self.stone,
            self.dirt,
            self.grass,
            self.bedrock,
            self.snow,
            self.sand,
            self.clay,
            self.gravel,
            self.iron_ore,
            self.coal_ore,
            self.oak_log,
            self.leaves,
            self.water,
            self.short_grass,
        ]
    }
}

pub(crate) struct WorldgenParams {
    pub seed: i64,
    pub preset: TerrainPreset,
    pub materials: Materials,
    pub perm: [u8; 512],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TerrainPreset {
    Base,
    Overworld {
        snow_layer: u16,
        lava: u16,
        underground: OverworldUnderground,
        biomes: OverworldBiomes,
        vegetation: OverworldVegetation,
        leaf_distances: Option<LeafDistancePalette>,
    },
    Depths {
        biome: u8,
    },
    Flat {
        biome: u8,
    },
}

type HeightMap = [[i32; SECTION_SIZE as usize]; SECTION_SIZE as usize];

impl WorldgenParams {
    pub(crate) fn is_overworld(&self) -> bool {
        matches!(self.preset, TerrainPreset::Overworld { .. })
    }

    pub(crate) fn base_block_at(&self, x: i32, y: i32, z: i32) -> u16 {
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y) {
            return self.materials.air;
        }
        if matches!(self.preset, TerrainPreset::Depths { .. }) {
            return self.depths_block_at(x, y, z);
        }
        if matches!(self.preset, TerrainPreset::Flat { .. }) {
            return self.flat_block_at(y);
        }
        let mut column = self.column_at(x, z);
        let base = match self.preset {
            TerrainPreset::Overworld {
                lava, underground, ..
            } => self.overworld_terrain_block_at(x, y, z, lava, underground),
            _ => column.block_at(y),
        };
        if base != self.materials.air {
            return base;
        }
        let (tree, tree_top) = self.tree_block_at_column(x, y, z, column.height);
        if tree != self.materials.air {
            return tree;
        }
        let sea = self.sea_block_at(y, column.height);
        if sea != self.materials.air {
            return sea;
        }
        if let TerrainPreset::Overworld {
            snow_layer: layer,
            vegetation,
            ..
        } = self.preset
        {
            let surface_carved = self.overworld_surface_carved(x, column.height, z);
            if !surface_carved {
                let flora = self.overworld_flora_block_at(
                    x,
                    y,
                    z,
                    column.height,
                    column.biome,
                    column.surface_block(),
                    tree_top,
                    vegetation,
                );
                if flora != self.materials.air {
                    return flora;
                }
            }
            let surface_top = if surface_carved {
                WORLD_MIN_Y - 1
            } else {
                column.height
            };
            let top = surface_top.max(tree_top);
            if y == top + 1
                && (WORLD_MIN_Y..WORLD_MAX_Y - 1).contains(&top)
                && self.overworld_snow_at(x, y, z)
            {
                return layer;
            }
            return self.materials.air;
        }
        if y == column.height + 1
            && self.short_grass_candidate(x, column.height, z)
            && column.surface_block() == self.materials.grass
        {
            return self.materials.short_grass;
        }
        self.materials.air
    }

    pub(crate) fn water_top_y(&self) -> i32 {
        match self.preset {
            TerrainPreset::Overworld { .. } => OVERWORLD_WATER_TOP,
            TerrainPreset::Flat { .. } => WORLD_MIN_Y - 1,
            _ => SEA_LEVEL_Y,
        }
    }

    fn sea_block_at(&self, y: i32, column_height: i32) -> u16 {
        if y > column_height && (WORLD_MIN_Y..=self.water_top_y()).contains(&y) {
            self.materials.water
        } else {
            self.materials.air
        }
    }

    pub(crate) fn snow_at_surface(&self, x: i32, top: i32, z: i32, material: u16) -> bool {
        let m = self.materials;
        if top >= WORLD_MAX_Y - 1
            || material == m.air
            || material == m.water
            || matches!(self.preset, TerrainPreset::Flat { .. })
        {
            return false;
        }
        if let TerrainPreset::Overworld {
            lava, vegetation, ..
        } = self.preset
        {
            if material == lava
                || material == m.short_grass
                || vegetation.is_snow_blocked_flora(material)
            {
                return false;
            }
            if self.has_overworld_flora_on_surface(x, top, z, material, vegetation) {
                return false;
            }
        } else if material == m.grass && self.short_grass_candidate(x, top, z) {
            return false;
        }
        self.overworld_snow_at(x, top + 1, z)
    }

    pub(crate) fn generate_chunk_with_biomes(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        dense: &mut [u16],
        biomes: &mut [u8],
    ) {
        self.generate_chunk(chunk_x, chunk_z, dense);
        self.generate_chunk_biomes(chunk_x, chunk_z, biomes);
    }

    pub(crate) fn generate_chunk(&self, chunk_x: i32, chunk_z: i32, dense: &mut [u16]) {
        debug_assert_eq!(dense.len(), CHUNK_VOLUME);
        if matches!(self.preset, TerrainPreset::Depths { .. }) {
            self.generate_depths_chunk(chunk_x, chunk_z, dense);
            return;
        }
        if matches!(self.preset, TerrainPreset::Flat { .. }) {
            self.generate_flat_chunk(dense);
            return;
        }
        dense.fill(self.materials.air);
        let mut heights = HeightMap::default();
        let base_x = chunk_x.wrapping_shl(SECTION_SHIFT);
        let base_z = chunk_z.wrapping_shl(SECTION_SHIFT);

        self.write_terrain(base_x, base_z, &mut heights, dense);
        let mut tops = heights;
        if let TerrainPreset::Overworld {
            lava, underground, ..
        } = self.preset
        {
            let (mask, aquifers) = self.apply_overworld_caves(
                chunk_x,
                chunk_z,
                &heights,
                lava,
                underground.deepslate,
                dense,
            );
            self.apply_overworld_ores(
                chunk_x,
                chunk_z,
                &heights,
                &mask,
                &aquifers,
                lava,
                underground,
                dense,
            );
            for (lz, row) in heights.iter().enumerate() {
                for (lx, &h) in row.iter().enumerate() {
                    if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&h)
                        || dense[dense_index(lx as i32, h, lz as i32)] == self.materials.air
                    {
                        tops[lz][lx] = WORLD_MIN_Y - 1;
                    }
                }
            }
        }
        self.apply_oak_trees(chunk_x, chunk_z, dense, &mut tops);
        self.flood_sea_level(&heights, dense);
        if let TerrainPreset::Overworld {
            snow_layer: layer,
            lava,
            vegetation,
            ..
        } = self.preset
        {
            self.apply_overworld_flora(base_x, base_z, &heights, &tops, vegetation, dense);
            self.apply_snow(base_x, base_z, &tops, layer, lava, vegetation, dense);
        } else {
            self.apply_short_grass(base_x, base_z, &heights, dense);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_snow(
        &self,
        base_x: i32,
        base_z: i32,
        tops: &HeightMap,
        layer: u16,
        lava: u16,
        vegetation: OverworldVegetation,
        dense: &mut [u16],
    ) {
        let m = self.materials;
        for (z, row) in tops.iter().enumerate() {
            for (x, &top) in row.iter().enumerate() {
                if !(WORLD_MIN_Y..WORLD_MAX_Y - 1).contains(&top) {
                    continue;
                }
                let support = dense[dense_index(x as i32, top, z as i32)];
                if support == m.air
                    || support == m.water
                    || support == lava
                    || support == m.short_grass
                    || vegetation.is_snow_blocked_flora(support)
                {
                    continue;
                }
                let y = top + 1;
                let index = dense_index(x as i32, y, z as i32);
                if dense[index] == m.air
                    && self.overworld_snow_at(
                        base_x.wrapping_add(x as i32),
                        y,
                        base_z.wrapping_add(z as i32),
                    )
                {
                    dense[index] = layer;
                }
            }
        }
    }

    fn apply_short_grass(&self, base_x: i32, base_z: i32, heights: &HeightMap, dense: &mut [u16]) {
        let m = self.materials;
        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                let wx = base_x.wrapping_add(lx);
                let wz = base_z.wrapping_add(lz);
                let surface = heights[lz as usize][lx as usize];
                if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&surface) {
                    continue;
                }
                if dense[dense_index(lx, surface, lz)] != m.grass {
                    continue;
                }
                let target = surface + 1;
                if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&target)
                    || dense[dense_index(lx, target, lz)] != m.air
                {
                    continue;
                }
                if self.short_grass_candidate(wx, surface, wz) {
                    dense[dense_index(lx, target, lz)] = m.short_grass;
                }
            }
        }
    }

    fn flood_sea_level(&self, heights: &HeightMap, dense: &mut [u16]) {
        let m = self.materials;
        if m.water == m.air {
            return;
        }
        let water_top = self.water_top_y();
        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                let start_y = heights[lz as usize][lx as usize]
                    .saturating_add(1)
                    .max(WORLD_MIN_Y);
                for y in start_y..=water_top {
                    let index = dense_index(lx, y, lz);
                    if dense[index] == m.air {
                        dense[index] = m.water;
                    }
                }
            }
        }
    }
}

#[inline]
fn ore_hash_i64(seed: i64, x: i64, y: i64, z: i64, salt: u64) -> u64 {
    let mut hash = (seed as u64) ^ salt;
    for value in [x, y, z] {
        hash ^= (value as u64)
            .wrapping_add(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(hash << 6)
            .wrapping_add(hash >> 2);
        hash = hash.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        hash ^= hash >> 33;
    }
    hash = hash.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    hash ^= hash >> 33;
    hash
}

#[inline]
fn ore_hash(seed: i64, x: i32, y: i32, z: i32, salt: u64) -> u64 {
    ore_hash_i64(seed, i64::from(x), i64::from(y), i64::from(z), salt)
}

pub(crate) fn dense_index(lx: i32, y: i32, lz: i32) -> usize {
    let layer = (y - WORLD_MIN_Y) as usize;
    layer * (SECTION_SIZE as usize) * (SECTION_SIZE as usize)
        + (lz as usize) * (SECTION_SIZE as usize)
        + lx as usize
}

#[cfg(test)]
#[path = "worldgen_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "worldgen/tree_blocks_tests.rs"]
mod tree_blocks_tests;
