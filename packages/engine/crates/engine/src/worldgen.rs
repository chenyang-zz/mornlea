//! Deterministic terrain, ore and vegetation for chunks, point probes and LOD.
//! Callers supply the seed, material IDs and permutation table. Preserve the
//! order of floating-point operations and wrapping integer arithmetic.

mod climate;
mod noise;
pub(crate) mod spawn;
mod terrain;
mod trees;
mod vegetation;
use trees::*;
mod tree_blocks;
pub(crate) use tree_blocks::*;
mod probe;
pub(crate) use probe::*;

/// World minimum Y bound (inclusive), validated against the input header.
pub(crate) const WORLD_MIN_Y: i32 = -64;
/// World maximum Y bound (exclusive), validated against the input header.
pub(crate) const WORLD_MAX_Y: i32 = 320;
/// Chunk horizontal side length in blocks (X/Z).
pub(crate) const SECTION_SIZE: i32 = 16;
/// Bit shift converting chunk coordinates to block coordinates.
pub(crate) const SECTION_SHIFT: u32 = 4;
/// Dense block count per chunk: `16 * 16 * (320 - (-64)) = 98304`.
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

/// Protocol-stable block IDs written by runtime tree geometry (`oak_log = 17`, `leaves = 19`).
const TREE_BLOCKS_OAK_LOG: u16 = 17;
const TREE_BLOCKS_LEAVES: u16 = 19;

/// Defensive upper bound on runtime tree records (tallest fluffy normal oak is
/// 7 logs + 58 leaves = 65); exceeding it fails with output overflow instead of truncating.
const TREE_BLOCKS_MAX_RECORDS: usize = 128;

const SHORT_GRASS_GENERATION_SALT: u64 = 0x5348_4F52_5447_5253;

/// Caller-supplied block material table; the engine hardcodes no block IDs.
///
/// All 15 entries must be pairwise distinct except `water == air`, which acts
/// as the branchless gate disabling sea-level flooding (writing `air` over
/// `air` is a no-op). `short_grass` is never exempt from distinctness checks.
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
    /// Sea-level flood block; setting `water == air` turns flooding into a no-op.
    pub water: u16,
    /// Short-grass decoration block placed on remaining air above grass surfaces.
    pub short_grass: u16,
}

impl Materials {
    /// Material table for runtime tree geometry: normal oaks (`rare = false`,
    /// `branch_count = 0`) only read `air`, `oak_log`, and `leaves`. Unreachable
    /// fields use sentinel `1` (distinct from air/log/leaves) so accidental
    /// reads fail tests immediately.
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

    /// Expands materials in wire header order for pairwise distinctness checks.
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

/// Complete deterministic input for one worldgen call: seed, materials, and permutation table.
pub(crate) struct WorldgenParams {
    pub seed: i64,
    pub preset: TerrainPreset,
    pub materials: Materials,
    /// 512-byte Perlin permutation table; all `u8` values keep `perm[perm[i] + j]` in bounds.
    pub perm: [u8; 512],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TerrainPreset {
    Base,
    Overworld { snow_layer: u16 },
}

type HeightMap = [[i32; SECTION_SIZE as usize]; SECTION_SIZE as usize];

impl WorldgenParams {
    pub(crate) fn is_overworld(&self) -> bool {
        matches!(self.preset, TerrainPreset::Overworld { .. })
    }

    /// Decorations follow the same priority as the full chunk pass.
    pub(crate) fn base_block_at(&self, x: i32, y: i32, z: i32) -> u16 {
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y) {
            return self.materials.air;
        }
        let mut column = self.column_at(x, z);
        let base = column.block_at(y);
        if base != self.materials.air {
            return base;
        }
        let (tree, tree_top) = self.tree_block_at(x, y, z);
        if tree != self.materials.air {
            return tree;
        }
        let sea = self.sea_block_at(y);
        if sea != self.materials.air {
            return sea;
        }
        if y == column.height + 1
            && self.short_grass_candidate(x, z)
            && column.surface_block() == self.materials.grass
        {
            return self.materials.short_grass;
        }
        if y == column.height.max(tree_top) + 1
            && let TerrainPreset::Overworld { snow_layer: layer } = self.preset
            && climate::snow_at(self.seed, [x, y, z])
        {
            return layer;
        }
        self.materials.air
    }

    pub(crate) fn water_top_y(&self) -> i32 {
        if self.is_overworld() {
            OVERWORLD_WATER_TOP
        } else {
            SEA_LEVEL_Y
        }
    }

    fn sea_block_at(&self, y: i32) -> u16 {
        if (WORLD_MIN_Y..=self.water_top_y()).contains(&y) {
            self.materials.water
        } else {
            self.materials.air
        }
    }

    pub(crate) fn snow_at_surface(&self, x: i32, top: i32, z: i32, material: u16) -> bool {
        top < WORLD_MAX_Y - 1
            && !(material == self.materials.grass && self.short_grass_candidate(x, z))
            && climate::snow_at(self.seed, [x, top + 1, z])
    }

    /// Lay down terrain first. Trees and water take precedence over short grass.
    pub(crate) fn generate_chunk(&self, chunk_x: i32, chunk_z: i32, dense: &mut [u16]) {
        debug_assert_eq!(dense.len(), CHUNK_VOLUME);
        dense.fill(self.materials.air);
        let mut heights = HeightMap::default();
        let base_x = chunk_x.wrapping_shl(SECTION_SHIFT);
        let base_z = chunk_z.wrapping_shl(SECTION_SHIFT);

        self.write_terrain(base_x, base_z, &mut heights, dense);
        let mut tops = heights;
        self.apply_oak_trees(chunk_x, chunk_z, dense, &mut tops);
        self.flood_sea_level(dense);
        self.apply_short_grass(base_x, base_z, &heights, dense);
        if let TerrainPreset::Overworld { snow_layer: layer } = self.preset {
            self.apply_snow(base_x, base_z, &tops, layer, dense);
        }
    }

    // Generated terrain and oak crowns support snow. There are no block
    // light emitters at this stage. Water and short grass already occupy
    // their target cells and must never be overwritten.
    fn apply_snow(
        &self,
        base_x: i32,
        base_z: i32,
        tops: &HeightMap,
        layer: u16,
        dense: &mut [u16],
    ) {
        for (z, row) in tops.iter().enumerate() {
            for (x, &top) in row.iter().enumerate() {
                if !(WORLD_MIN_Y..WORLD_MAX_Y - 1).contains(&top) {
                    continue;
                }
                let y = top + 1;
                let index = dense_index(x as i32, y, z as i32);
                if dense[index] == self.materials.air
                    && climate::snow_at(self.seed, [base_x + x as i32, y, base_z + z as i32])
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
                // Require grass at the surface; trees only write at `surface + 1`
                // and above, and sea flooding only replaces air.
                if dense[dense_index(lx, surface, lz)] != m.grass {
                    continue;
                }
                let target = surface + 1;
                if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&target)
                    || dense[dense_index(lx, target, lz)] != m.air
                {
                    continue;
                }
                if self.short_grass_candidate(wx, wz) {
                    dense[dense_index(lx, target, lz)] = m.short_grass;
                }
            }
        }
    }

    /// Floods remaining air cells at or below `water_top_y` with `materials.water`.
    ///
    /// Runs after `apply_oak_trees` so flooding never disturbs terrain, ore, or
    /// tree placement. When fluids are disabled (`materials.water == materials.air`),
    /// writing `air` back to `air` is a branchless no-op.
    fn flood_sea_level(&self, dense: &mut [u16]) {
        let m = self.materials;
        const LAYER_CELLS: usize = (SECTION_SIZE as usize) * (SECTION_SIZE as usize);
        for y in WORLD_MIN_Y..=self.water_top_y() {
            let layer = (y - WORLD_MIN_Y) as usize * LAYER_CELLS;
            for cell in &mut dense[layer..layer + LAYER_CELLS] {
                if *cell == m.air {
                    *cell = m.water;
                }
            }
        }
    }
}

/// Deterministic 64-bit mixing hash over `(seed, x, y, z, salt)` using
/// wrapping 64-bit integer arithmetic.
#[inline]
fn ore_hash(seed: i64, x: i32, y: i32, z: i32, salt: u64) -> u64 {
    let mut hash = (seed as u64) ^ salt;
    for value in [i64::from(x), i64::from(y), i64::from(z)] {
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

/// Dense chunk buffer index in `[y - min_y][lz][lx]` layout.
pub(crate) fn dense_index(lx: i32, y: i32, lz: i32) -> usize {
    let layer = (y - WORLD_MIN_Y) as usize;
    layer * (SECTION_SIZE as usize) * (SECTION_SIZE as usize)
        + (lz as usize) * (SECTION_SIZE as usize)
        + lx as usize
}

// ---- Runtime tree geometry (sapling growth) ----
//
// Wire contract for `mornlea_tree_blocks`: 28-byte input `MTB1` magic (4)
// + layout u32 LE (4, must be 1) + seed i64 LE (8) + root x/y/z i32 LE (12);
// output `count u32` LE + 8-byte records (`dx: i8 | dy: i8 | dz: i8
// | reserved: u8 | block: u16 LE | reserved: u16`) relative to the root cell
// (zero offset = trunk base). Independent of the `MGW1` worldgen header.

#[cfg(test)]
#[path = "worldgen_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "worldgen/tree_blocks_tests.rs"]
mod tree_blocks_tests;
