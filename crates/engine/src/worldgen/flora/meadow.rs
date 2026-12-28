use super::super::biomes::CoreBiome;
use super::super::vegetation::density_roll;
use super::super::{
    OVERWORLD_WATER_TOP, SHORT_GRASS_GENERATION_SALT, WORLD_MAX_Y, WorldgenParams, ore_hash,
};
use super::ColumnFlora;
use crate::native::contracts::world::OverworldVegetation;

const GOURD_PATCH_SALT: u64 = 0x474F_5552_4450_5443;
const GOURD_CELL_SALT: u64 = 0x474F_5552_4443_454C;
const GOURD_PATCH_CELL_SHIFT: u32 = 4;
const GOURD_PATCH_CENTER_INSET: i32 = 4;
const GOURD_PATCH_CENTER_SPAN_MASK: u64 = 7;
const GOURD_PATCH_RADIUS: i32 = 3;
const MUSHROOM_SALT: u64 = 0x4D55_5348_524F_4F4D;
const FLOWER_SALT: u64 = 0x464C_4F57_4552_4D44;

impl WorldgenParams {
    pub(super) fn try_gourd_patch(
        &self,
        wx: i32,
        surface_y: i32,
        wz: i32,
        biome: CoreBiome,
        surface_block: u16,
        v: OverworldVegetation,
    ) -> Option<u16> {
        if surface_y <= OVERWORLD_WATER_TOP || surface_block != self.materials.grass {
            return None;
        }
        let (block, patch_chance, scatter_chance) = match biome {
            CoreBiome::Plains
            | CoreBiome::Forest
            | CoreBiome::Taiga
            | CoreBiome::Mountains
            | CoreBiome::Savanna => (v.pumpkin, 28u64, 52u64),
            CoreBiome::Jungle => (v.melon, 64u64, 60u64),
            CoreBiome::Swamp => (v.melon, 24u64, 44u64),
            _ => return None,
        };
        let cell_x = wx >> GOURD_PATCH_CELL_SHIFT;
        let cell_z = wz >> GOURD_PATCH_CELL_SHIFT;
        let patch_hash = ore_hash(self.seed, cell_x, 0, cell_z, GOURD_PATCH_SALT);
        if (patch_hash & 0xFF) >= patch_chance {
            return None;
        }
        let center_x = (cell_x << GOURD_PATCH_CELL_SHIFT)
            + GOURD_PATCH_CENTER_INSET
            + ((patch_hash >> 8) & GOURD_PATCH_CENTER_SPAN_MASK) as i32;
        let center_z = (cell_z << GOURD_PATCH_CELL_SHIFT)
            + GOURD_PATCH_CENTER_INSET
            + ((patch_hash >> 11) & GOURD_PATCH_CENTER_SPAN_MASK) as i32;
        let dx = wx.wrapping_sub(center_x).abs();
        let dz = wz.wrapping_sub(center_z).abs();
        if dx > GOURD_PATCH_RADIUS
            || dz > GOURD_PATCH_RADIUS
            || (dx == GOURD_PATCH_RADIUS && dz == GOURD_PATCH_RADIUS)
        {
            return None;
        }
        let col_hash = ore_hash(self.seed, wx, 0, wz, GOURD_CELL_SALT);
        ((col_hash & 0xFF) < scatter_chance).then_some(block)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_mushroom(
        &self,
        wx: i32,
        surface_y: i32,
        wz: i32,
        biome: CoreBiome,
        surface_block: u16,
        under_tree: bool,
        v: OverworldVegetation,
    ) -> Option<u16> {
        let m = self.materials;
        if surface_y <= OVERWORLD_WATER_TOP || (surface_block != m.grass && surface_block != m.dirt)
        {
            return None;
        }
        let chance = if biome == CoreBiome::Swamp {
            0.045
        } else if under_tree {
            match biome {
                CoreBiome::Desert | CoreBiome::Beach | CoreBiome::Ocean => 0.0,
                _ => 0.035,
            }
        } else {
            match biome {
                CoreBiome::Taiga
                | CoreBiome::Forest
                | CoreBiome::BirchForest
                | CoreBiome::Jungle => 0.009,
                _ => 0.0,
            }
        };
        if chance <= 0.0 {
            return None;
        }
        let hash = ore_hash(self.seed, wx, 0, wz, MUSHROOM_SALT);
        if density_roll(hash) >= chance {
            return None;
        }
        let block = if ((hash >> 8) & 0xFF) < 154 {
            v.brown_mushroom
        } else {
            v.red_mushroom
        };
        Some(block)
    }

    pub(super) fn try_flower(
        &self,
        wx: i32,
        surface_y: i32,
        wz: i32,
        biome: CoreBiome,
        surface_block: u16,
        v: OverworldVegetation,
    ) -> Option<u16> {
        if surface_y <= OVERWORLD_WATER_TOP || surface_block != self.materials.grass {
            return None;
        }
        let (base_density, palette): (f32, &[u16]) = match biome {
            CoreBiome::Plains => (
                0.048,
                &[
                    v.dandelion,
                    v.poppy,
                    v.azure_bluet,
                    v.oxeye_daisy,
                    v.cornflower,
                ],
            ),
            CoreBiome::Forest => (
                0.042,
                &[
                    v.dandelion,
                    v.poppy,
                    v.allium,
                    v.oxeye_daisy,
                    v.lily_of_the_valley,
                ],
            ),
            CoreBiome::BirchForest => (
                0.042,
                &[
                    v.lily_of_the_valley,
                    v.cornflower,
                    v.oxeye_daisy,
                    v.dandelion,
                ],
            ),
            CoreBiome::Swamp => (0.045, &[v.blue_orchid]),
            CoreBiome::Savanna => (0.025, &[v.dandelion, v.poppy]),
            CoreBiome::Jungle => (0.032, &[v.poppy, v.dandelion, v.blue_orchid]),
            CoreBiome::Mountains => (0.022, &[v.dandelion, v.cornflower]),
            CoreBiome::Taiga => (0.014, &[v.dandelion, v.oxeye_daisy]),
            CoreBiome::Desert | CoreBiome::SnowyPlains | CoreBiome::Ocean | CoreBiome::Beach => {
                return None;
            }
        };
        let meadow = self.noise_at(f64::from(wx) / 18.0 + 7.3, f64::from(wz) / 18.0 - 4.1) as f32;
        if meadow < -0.04 {
            return None;
        }
        let density = base_density * (0.4 + 3.2 * (meadow + 0.04));
        let hash = ore_hash(self.seed, wx, 0, wz, FLOWER_SALT);
        if density_roll(hash) >= density {
            return None;
        }
        let pick = if palette.len() == 1 {
            0
        } else if ((hash >> 16) & 7) == 0 {
            ((hash >> 8) as usize) % palette.len()
        } else {
            let gradient = self.noise_at(f64::from(wx) / 24.0 - 3.7, f64::from(wz) / 24.0 + 5.9);
            let scaled = (gradient * 3.0 + 0.5) * palette.len() as f64;
            scaled.rem_euclid(palette.len() as f64) as usize
        };
        Some(palette[pick])
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_groundcover(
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
        if surface_y <= OVERWORLD_WATER_TOP || surface_block != m.grass {
            return ColumnFlora::None;
        }
        let density = biome.rule().short_grass_density;
        if density <= 0.0 {
            return ColumnFlora::None;
        }
        let hash = ore_hash(self.seed, wx, 0, wz, SHORT_GRASS_GENERATION_SALT);
        let patch = self.noise_at(f64::from(wx) / 6.0, f64::from(wz) / 6.0) as f32;
        if density_roll(hash) >= (density * (1.0 + 3.0 * patch)).max(0.0) {
            return ColumnFlora::None;
        }
        let roll = ((hash >> 8) & 0xFF) as u16;
        let can_tall = surface_y + 2 < WORLD_MAX_Y && is_clear(surface_y + 2);
        let tall_grass = || {
            if can_tall {
                ColumnFlora::Tall {
                    lower: v.tall_grass_lower,
                    upper: v.tall_grass_upper,
                }
            } else {
                ColumnFlora::Single(m.short_grass)
            }
        };
        let large_fern = || {
            if can_tall {
                ColumnFlora::Tall {
                    lower: v.large_fern_lower,
                    upper: v.large_fern_upper,
                }
            } else {
                ColumnFlora::Single(v.fern)
            }
        };
        match biome {
            CoreBiome::Plains | CoreBiome::Savanna => {
                if roll < 64 {
                    tall_grass()
                } else {
                    ColumnFlora::Single(m.short_grass)
                }
            }
            CoreBiome::Forest | CoreBiome::BirchForest | CoreBiome::Swamp => {
                if roll < 46 {
                    tall_grass()
                } else {
                    ColumnFlora::Single(m.short_grass)
                }
            }
            CoreBiome::Taiga => {
                if roll < 64 {
                    large_fern()
                } else if roll < 192 {
                    ColumnFlora::Single(v.fern)
                } else {
                    ColumnFlora::Single(m.short_grass)
                }
            }
            CoreBiome::Jungle => {
                if roll < 64 {
                    large_fern()
                } else if roll < 154 {
                    ColumnFlora::Single(v.fern)
                } else if roll < 194 {
                    tall_grass()
                } else {
                    ColumnFlora::Single(m.short_grass)
                }
            }
            CoreBiome::Mountains => {
                if roll < 90 {
                    ColumnFlora::Single(v.fern)
                } else {
                    ColumnFlora::Single(m.short_grass)
                }
            }
            CoreBiome::Desert | CoreBiome::SnowyPlains | CoreBiome::Ocean | CoreBiome::Beach => {
                ColumnFlora::None
            }
        }
    }
}
