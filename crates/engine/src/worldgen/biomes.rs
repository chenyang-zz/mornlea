use super::{SECTION_SHIFT, TerrainPreset, WORLD_MAX_Y, WORLD_MIN_Y, WorldgenParams, climate};
use crate::native::contracts::world::{CHUNK_BIOME_VOLUME, OverworldBiomes};

const SECTIONS_PER_CHUNK: usize = ((WORLD_MAX_Y - WORLD_MIN_Y) / 16) as usize;
const BIOMES_PER_SECTION: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum CoreBiome {
    Plains = 0,
    Forest = 1,
    BirchForest = 2,
    Taiga = 3,
    Desert = 4,
    SnowyPlains = 5,
    Swamp = 6,
    Ocean = 7,
    Beach = 8,
    Mountains = 9,
    Jungle = 10,
    Savanna = 11,
}

impl CoreBiome {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 12] = [
        Self::Plains,
        Self::Forest,
        Self::BirchForest,
        Self::Taiga,
        Self::Desert,
        Self::SnowyPlains,
        Self::Swamp,
        Self::Ocean,
        Self::Beach,
        Self::Mountains,
        Self::Jungle,
        Self::Savanna,
    ];

    pub(crate) const fn id(self, biomes: OverworldBiomes) -> u8 {
        match self {
            Self::Plains => biomes.plains,
            Self::Forest => biomes.forest,
            Self::BirchForest => biomes.birch_forest,
            Self::Taiga => biomes.taiga,
            Self::Desert => biomes.desert,
            Self::SnowyPlains => biomes.snowy_plains,
            Self::Swamp => biomes.swamp,
            Self::Ocean => biomes.ocean,
            Self::Beach => biomes.beach,
            Self::Mountains => biomes.mountains,
            Self::Jungle => biomes.jungle,
            Self::Savanna => biomes.savanna,
        }
    }

    pub(crate) const fn rule(self) -> BiomeRule {
        match self {
            Self::Plains => BiomeRule {
                surface: SurfaceStyle::Grass,
                tree: TreeArchetype::Oak,
                tree_density: 0.018,
                short_grass_density: 0.24,
                snow: SnowRule::Never,
            },
            Self::Forest => BiomeRule {
                surface: SurfaceStyle::Grass,
                tree: TreeArchetype::Oak,
                tree_density: 0.42,
                short_grass_density: 0.11,
                snow: SnowRule::Never,
            },
            Self::BirchForest => BiomeRule {
                surface: SurfaceStyle::Grass,
                tree: TreeArchetype::Birch,
                tree_density: 0.38,
                short_grass_density: 0.11,
                snow: SnowRule::Never,
            },
            Self::Taiga => BiomeRule {
                surface: SurfaceStyle::Taiga,
                tree: TreeArchetype::Conifer,
                tree_density: 0.36,
                short_grass_density: 0.09,
                snow: SnowRule::AboveY(92),
            },
            Self::Desert => BiomeRule {
                surface: SurfaceStyle::DesertSand,
                tree: TreeArchetype::None,
                tree_density: 0.0,
                short_grass_density: 0.0,
                snow: SnowRule::Never,
            },
            Self::SnowyPlains => BiomeRule {
                surface: SurfaceStyle::SnowyPlains,
                tree: TreeArchetype::Conifer,
                tree_density: 0.025,
                short_grass_density: 0.0,
                snow: SnowRule::Always,
            },
            Self::Swamp => BiomeRule {
                surface: SurfaceStyle::Swamp,
                tree: TreeArchetype::SwampOak,
                tree_density: 0.24,
                short_grass_density: 0.12,
                snow: SnowRule::Never,
            },
            Self::Ocean => BiomeRule {
                surface: SurfaceStyle::OceanBed,
                tree: TreeArchetype::None,
                tree_density: 0.0,
                short_grass_density: 0.0,
                snow: SnowRule::Never,
            },
            Self::Beach => BiomeRule {
                surface: SurfaceStyle::BeachSand,
                tree: TreeArchetype::None,
                tree_density: 0.0,
                short_grass_density: 0.0,
                snow: SnowRule::Never,
            },
            Self::Mountains => BiomeRule {
                surface: SurfaceStyle::Mountains,
                tree: TreeArchetype::Conifer,
                tree_density: 0.05,
                short_grass_density: 0.05,
                snow: SnowRule::AboveY(96),
            },
            Self::Jungle => BiomeRule {
                surface: SurfaceStyle::Grass,
                tree: TreeArchetype::Jungle,
                tree_density: 0.46,
                short_grass_density: 0.20,
                snow: SnowRule::Never,
            },
            Self::Savanna => BiomeRule {
                surface: SurfaceStyle::Grass,
                tree: TreeArchetype::Acacia,
                tree_density: 0.065,
                short_grass_density: 0.24,
                snow: SnowRule::Never,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceStyle {
    Grass,
    DesertSand,
    BeachSand,
    OceanBed,
    Mountains,
    SnowyPlains,
    Taiga,
    Swamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TreeArchetype {
    None,
    Oak,
    Birch,
    Conifer,
    SwampOak,
    Jungle,
    Acacia,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SnowRule {
    Never,
    Always,
    AboveY(i32),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BiomeRule {
    pub surface: SurfaceStyle,
    pub tree: TreeArchetype,
    pub tree_density: f32,
    pub short_grass_density: f32,
    pub snow: SnowRule,
}

#[inline]
pub(super) const fn quart_cell_index(local_qx: usize, local_qy: usize, local_qz: usize) -> usize {
    (local_qy << 4) | (local_qz << 2) | local_qx
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(super) fn swamp_blend(s: climate::Surface) -> f32 {
    let climate_temp = s.temperature + 0.25 * s.ridge;
    let inland = smoothstep(-0.11, -0.04, s.continents);
    let flat = smoothstep(0.24, 0.34, s.erosion);
    let humid = smoothstep(0.01, 0.10, s.humidity);
    let warm_enough = smoothstep(-0.14, -0.06, climate_temp);
    let cool_enough = 1.0 - smoothstep(0.30, 0.38, climate_temp);
    inland * flat * humid * warm_enough * cool_enough
}

pub(super) fn classify_biome(s: climate::Surface, quart_y: i32) -> CoreBiome {
    if s.continents < -0.19 {
        return CoreBiome::Ocean;
    }
    let climate_temp = s.temperature + 0.25 * s.ridge;
    if s.continents < -0.11 {
        if s.erosion < -0.2225 {
            return CoreBiome::Mountains;
        }
        if s.temperature < -0.45 || climate_temp < -0.28 {
            return CoreBiome::SnowyPlains;
        }
        return CoreBiome::Beach;
    }

    let steep_peak = s.erosion < -0.375
        || (s.erosion < -0.2225 && (s.ridge.abs() > 0.40 || s.continents >= 0.03));
    let vertical_mountain = quart_y >= 23 && (s.erosion < -0.12 || s.reference_y() >= 82.0);
    if steep_peak || vertical_mountain {
        return CoreBiome::Mountains;
    }

    if s.temperature < -0.45 || climate_temp < -0.28 {
        return CoreBiome::SnowyPlains;
    }
    if climate_temp < -0.10 {
        return CoreBiome::Taiga;
    }
    if climate_temp >= 0.14 && s.humidity >= 0.22 {
        return CoreBiome::Jungle;
    }
    if (climate_temp >= 0.34 && s.humidity < -0.02) || (climate_temp >= 0.20 && s.humidity < -0.20)
    {
        return CoreBiome::Desert;
    }
    if climate_temp >= 0.16 && s.humidity < 0.0 {
        return CoreBiome::Savanna;
    }
    if s.erosion >= 0.28 && s.humidity >= 0.04 {
        return CoreBiome::Swamp;
    }
    if s.humidity >= 0.0 {
        if climate_temp < 0.16 && (s.humidity < 0.26 || s.ridge < -0.05) {
            return CoreBiome::BirchForest;
        }
        return CoreBiome::Forest;
    }
    CoreBiome::Plains
}

impl WorldgenParams {
    #[inline]
    pub(super) fn overworld_core_biome_at_quart(&self, qx: i32, qy: i32, qz: i32) -> CoreBiome {
        classify_biome(climate::surface_at_quart(self.seed, qx, qz), qy)
    }

    #[inline]
    pub(super) fn overworld_core_biome_at_block_clamped(
        &self,
        x: i32,
        y: i32,
        z: i32,
    ) -> CoreBiome {
        let clamped_y = y.clamp(WORLD_MIN_Y, WORLD_MAX_Y - 1);
        self.overworld_core_biome_at_quart(x >> 2, clamped_y >> 2, z >> 2)
    }

    #[inline]
    pub(super) fn overworld_snow_at(&self, x: i32, y: i32, z: i32) -> bool {
        match self
            .overworld_core_biome_at_block_clamped(x, y, z)
            .rule()
            .snow
        {
            SnowRule::Never => false,
            SnowRule::Always => true,
            SnowRule::AboveY(min_y) => y >= min_y,
        }
    }

    pub(crate) fn biome_at_block_clamped(&self, x: i32, y: i32, z: i32) -> u8 {
        match self.preset {
            TerrainPreset::Base => 0,
            TerrainPreset::Depths { biome } | TerrainPreset::Flat { biome } => biome,
            TerrainPreset::Overworld { biomes, .. } => self
                .overworld_core_biome_at_block_clamped(x, y, z)
                .id(biomes),
        }
    }

    pub(crate) fn generate_chunk_biomes(&self, chunk_x: i32, chunk_z: i32, out: &mut [u8]) {
        debug_assert_eq!(out.len(), CHUNK_BIOME_VOLUME);
        match self.preset {
            TerrainPreset::Base => out.fill(0),
            TerrainPreset::Depths { biome } | TerrainPreset::Flat { biome } => out.fill(biome),
            TerrainPreset::Overworld { biomes, .. } => {
                let base_qx = chunk_x.wrapping_shl(SECTION_SHIFT) >> 2;
                let base_qz = chunk_z.wrapping_shl(SECTION_SHIFT) >> 2;
                let zero = climate::Surface {
                    temperature: 0.0,
                    humidity: 0.0,
                    continents: 0.0,
                    erosion: 0.0,
                    ridge: 0.0,
                    offset: 0.0,
                };
                let mut surfaces = [[zero; 4]; 4];
                climate::fill_chunk_quart_surfaces(self.seed, base_qx, base_qz, &mut surfaces);
                let min_qy = WORLD_MIN_Y >> 2;
                for section in 0..SECTIONS_PER_CHUNK {
                    let section_offset = section * BIOMES_PER_SECTION;
                    for local_qy in 0..4usize {
                        let qy = min_qy + (section * 4 + local_qy) as i32;
                        for (local_qz, row) in surfaces.iter().enumerate() {
                            for (local_qx, &surface) in row.iter().enumerate() {
                                let cell = quart_cell_index(local_qx, local_qy, local_qz);
                                out[section_offset + cell] = classify_biome(surface, qy).id(biomes);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "biomes_tests.rs"]
mod tests;
