mod meadow;

use super::biomes::CoreBiome;
use super::vegetation::density_roll;
use super::{
    HeightMap, OVERWORLD_WATER_TOP, SECTION_SIZE, WORLD_MAX_Y, WORLD_MIN_Y, WorldgenParams,
    dense_index, ore_hash,
};
use crate::native::contracts::world::OverworldVegetation;

const SUGAR_CANE_SALT: u64 = 0x5355_4741_5243_4E45;
const CACTUS_SALT: u64 = 0x4341_4354_5553_474E;

const CARDINAL_OFFSETS: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

#[inline]
const fn is_non_adjacent_cactus_lattice(wx: i32, wz: i32) -> bool {
    (wx & 1) == 0 && (wz & 1) == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColumnFlora {
    None,
    Single(u16),
    Tall { lower: u16, upper: u16 },
    Column { block: u16, height: u8 },
}

impl ColumnFlora {
    #[inline]
    pub(super) fn block_at_dy(self, dy: i32, air: u16) -> u16 {
        match self {
            Self::None => air,
            Self::Single(block) => {
                if dy == 1 {
                    block
                } else {
                    air
                }
            }
            Self::Tall { lower, upper } => match dy {
                1 => lower,
                2 => upper,
                _ => air,
            },
            Self::Column { block, height } => {
                if (1..=i32::from(height)).contains(&dy) {
                    block
                } else {
                    air
                }
            }
        }
    }
}

impl WorldgenParams {
    fn sugar_cane_eligible(
        &self,
        wx: i32,
        surface_y: i32,
        wz: i32,
        biome: CoreBiome,
        surface_block: u16,
    ) -> Option<u64> {
        let m = self.materials;
        if m.water == m.air || surface_y != OVERWORLD_WATER_TOP {
            return None;
        }
        if surface_block != m.grass && surface_block != m.dirt && surface_block != m.sand {
            return None;
        }
        let chance = match biome {
            CoreBiome::Swamp | CoreBiome::Jungle | CoreBiome::Desert => 0.30,
            CoreBiome::Plains
            | CoreBiome::Forest
            | CoreBiome::BirchForest
            | CoreBiome::Beach
            | CoreBiome::Savanna => 0.22,
            CoreBiome::Taiga | CoreBiome::SnowyPlains | CoreBiome::Ocean | CoreBiome::Mountains => {
                return None;
            }
        };
        let hash = ore_hash(self.seed, wx, 0, wz, SUGAR_CANE_SALT);
        if density_roll(hash) >= chance {
            return None;
        }
        let adjacent_water = CARDINAL_OFFSETS.iter().any(|&(dx, dz)| {
            self.height_at(wx.wrapping_add(dx), wz.wrapping_add(dz)) < OVERWORLD_WATER_TOP
        });
        adjacent_water.then_some(hash)
    }

    #[allow(clippy::too_many_arguments)]
    fn try_sugar_cane(
        &self,
        wx: i32,
        surface_y: i32,
        wz: i32,
        biome: CoreBiome,
        surface_block: u16,
        v: OverworldVegetation,
        is_clear: &impl Fn(i32) -> bool,
    ) -> ColumnFlora {
        let Some(hash) = self.sugar_cane_eligible(wx, surface_y, wz, biome, surface_block) else {
            return ColumnFlora::None;
        };
        let desired = 1 + ((hash >> 8) % 3) as u8;
        let mut height = 0u8;
        for dy in 1..=i32::from(desired) {
            let y = surface_y + dy;
            if y >= WORLD_MAX_Y || !is_clear(y) {
                break;
            }
            height = dy as u8;
        }
        if height == 0 {
            ColumnFlora::None
        } else {
            ColumnFlora::Column {
                block: v.sugar_cane,
                height,
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn try_cactus(
        &self,
        wx: i32,
        surface_y: i32,
        wz: i32,
        biome: CoreBiome,
        surface_block: u16,
        v: OverworldVegetation,
        is_clear: &impl Fn(i32) -> bool,
    ) -> ColumnFlora {
        let m = self.materials;
        if surface_y <= OVERWORLD_WATER_TOP || surface_block != m.sand {
            return ColumnFlora::None;
        }
        if !is_non_adjacent_cactus_lattice(wx, wz) {
            return ColumnFlora::None;
        }
        let chance = match biome {
            CoreBiome::Desert => 0.055,
            CoreBiome::Beach => 0.012,
            _ => return ColumnFlora::None,
        };
        let hash = ore_hash(self.seed, wx, 0, wz, CACTUS_SALT);
        if density_roll(hash) >= chance {
            return ColumnFlora::None;
        }
        let mut neighbors = [(0i32, 0i32, 0i32); 4];
        for (slot, &(dx, dz)) in neighbors.iter_mut().zip(&CARDINAL_OFFSETS) {
            let nx = wx.wrapping_add(dx);
            let nz = wz.wrapping_add(dz);
            let mut ncol = self.column_at(nx, nz);
            if ncol.height > surface_y {
                return ColumnFlora::None;
            }
            if ncol.height == surface_y
                && !matches!(ncol.biome, CoreBiome::Desert | CoreBiome::Beach)
            {
                return ColumnFlora::None;
            }
            if ncol.height == OVERWORLD_WATER_TOP
                && surface_y <= OVERWORLD_WATER_TOP + 3
                && self
                    .sugar_cane_eligible(nx, ncol.height, nz, ncol.biome, ncol.surface_block())
                    .is_some()
            {
                return ColumnFlora::None;
            }
            *slot = (nx, nz, ncol.height);
        }
        let desired = 1 + ((hash >> 8) % 3) as u8;
        let mut height = 0u8;
        for dy in 1..=i32::from(desired) {
            let y = surface_y + dy;
            if y >= WORLD_MAX_Y || !is_clear(y) {
                break;
            }
            let neighbor_tree = neighbors
                .iter()
                .any(|&(nx, nz, nh)| self.tree_block_at_column(nx, y, nz, nh).0 != m.air);
            if neighbor_tree {
                break;
            }
            height = dy as u8;
        }
        if height == 0 {
            ColumnFlora::None
        } else {
            ColumnFlora::Column {
                block: v.cactus,
                height,
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn overworld_flora_at_column(
        &self,
        wx: i32,
        surface_y: i32,
        wz: i32,
        biome: CoreBiome,
        surface_block: u16,
        under_tree: bool,
        v: OverworldVegetation,
        is_clear: impl Fn(i32) -> bool,
    ) -> ColumnFlora {
        if !(WORLD_MIN_Y..WORLD_MAX_Y - 1).contains(&surface_y)
            || surface_y < OVERWORLD_WATER_TOP
            || !is_clear(surface_y + 1)
        {
            return ColumnFlora::None;
        }
        if surface_y == OVERWORLD_WATER_TOP {
            return self.try_sugar_cane(wx, surface_y, wz, biome, surface_block, v, &is_clear);
        }
        if matches!(biome, CoreBiome::Desert | CoreBiome::Beach) {
            return self.try_cactus(wx, surface_y, wz, biome, surface_block, v, &is_clear);
        }
        if let Some(gourd) = self.try_gourd_patch(wx, surface_y, wz, biome, surface_block, v) {
            return ColumnFlora::Single(gourd);
        }
        if let Some(mushroom) =
            self.try_mushroom(wx, surface_y, wz, biome, surface_block, under_tree, v)
        {
            return ColumnFlora::Single(mushroom);
        }
        if let Some(flower) = self.try_flower(wx, surface_y, wz, biome, surface_block, v) {
            return ColumnFlora::Single(flower);
        }
        self.try_groundcover(wx, surface_y, wz, biome, surface_block, v, &is_clear)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn overworld_flora_block_at(
        &self,
        wx: i32,
        y: i32,
        wz: i32,
        surface_y: i32,
        biome: CoreBiome,
        surface_block: u16,
        tree_top: i32,
        v: OverworldVegetation,
    ) -> u16 {
        let air = self.materials.air;
        let dy = y - surface_y;
        if !(1..=3).contains(&dy) {
            return air;
        }
        let flora = self.overworld_flora_at_column(
            wx,
            surface_y,
            wz,
            biome,
            surface_block,
            tree_top > surface_y,
            v,
            |check_y| {
                if check_y == y {
                    true
                } else {
                    check_y < WORLD_MAX_Y
                        && (tree_top <= surface_y
                            || self.tree_block_at_column(wx, check_y, wz, surface_y).0 == air)
                }
            },
        );
        flora.block_at_dy(dy, air)
    }

    pub(super) fn has_overworld_flora_on_surface(
        &self,
        wx: i32,
        surface_y: i32,
        wz: i32,
        surface_block: u16,
        v: OverworldVegetation,
    ) -> bool {
        let biome = self.overworld_core_biome_at_block_clamped(wx, surface_y, wz);
        !matches!(
            self.overworld_flora_at_column(
                wx,
                surface_y,
                wz,
                biome,
                surface_block,
                false,
                v,
                |_| true
            ),
            ColumnFlora::None
        )
    }

    pub(super) fn apply_overworld_flora(
        &self,
        base_x: i32,
        base_z: i32,
        heights: &HeightMap,
        tops: &HeightMap,
        v: OverworldVegetation,
        dense: &mut [u16],
    ) {
        let air = self.materials.air;
        for lz in 0..SECTION_SIZE {
            let wz = base_z.wrapping_add(lz);
            for lx in 0..SECTION_SIZE {
                let surface = heights[lz as usize][lx as usize];
                if !(WORLD_MIN_Y..WORLD_MAX_Y - 1).contains(&surface)
                    || surface < OVERWORLD_WATER_TOP
                {
                    continue;
                }
                let surface_block = dense[dense_index(lx, surface, lz)];
                if surface_block == air || dense[dense_index(lx, surface + 1, lz)] != air {
                    continue;
                }
                let wx = base_x.wrapping_add(lx);
                let biome = self.overworld_core_biome_at_block_clamped(wx, surface, wz);
                let under_tree = tops[lz as usize][lx as usize] > surface;
                let flora = self.overworld_flora_at_column(
                    wx,
                    surface,
                    wz,
                    biome,
                    surface_block,
                    under_tree,
                    v,
                    |check_y| check_y < WORLD_MAX_Y && dense[dense_index(lx, check_y, lz)] == air,
                );
                match flora {
                    ColumnFlora::None => {}
                    ColumnFlora::Single(block) => {
                        dense[dense_index(lx, surface + 1, lz)] = block;
                    }
                    ColumnFlora::Tall { lower, upper } => {
                        dense[dense_index(lx, surface + 1, lz)] = lower;
                        dense[dense_index(lx, surface + 2, lz)] = upper;
                    }
                    ColumnFlora::Column { block, height } => {
                        for dy in 1..=i32::from(height) {
                            dense[dense_index(lx, surface + dy, lz)] = block;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
