mod leaves;
mod lod;
mod tree;

pub use leaves::*;
pub use lod::*;
pub use tree::*;

use super::KernelError;
use crate::worldgen::TerrainPreset;

/// Number of 4x4x4 biome quart cells per full-height chunk (`24 * 64`).
pub const CHUNK_BIOME_VOLUME: usize = 24 * 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverworldBiomes {
    pub plains: u8,
    pub forest: u8,
    pub birch_forest: u8,
    pub taiga: u8,
    pub desert: u8,
    pub snowy_plains: u8,
    pub swamp: u8,
    pub ocean: u8,
    pub beach: u8,
    pub mountains: u8,
    pub jungle: u8,
    pub savanna: u8,
}

impl OverworldBiomes {
    pub fn as_slice(&self) -> [u8; 12] {
        [
            self.plains,
            self.forest,
            self.birch_forest,
            self.taiga,
            self.desert,
            self.snowy_plains,
            self.swamp,
            self.ocean,
            self.beach,
            self.mountains,
            self.jungle,
            self.savanna,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Materials {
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
    pub fn as_slice(&self) -> [u16; 15] {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverworldUnderground {
    pub deepslate: u16,
    pub sandstone: u16,
    pub copper_ore: u16,
    pub gold_ore: u16,
    pub redstone_ore: u16,
    pub lapis_ore: u16,
    pub diamond_ore: u16,
    pub deepslate_coal_ore: u16,
    pub deepslate_iron_ore: u16,
    pub deepslate_copper_ore: u16,
    pub deepslate_gold_ore: u16,
    pub deepslate_redstone_ore: u16,
    pub deepslate_lapis_ore: u16,
    pub deepslate_diamond_ore: u16,
}

impl OverworldUnderground {
    pub fn as_slice(&self) -> [u16; 14] {
        [
            self.deepslate,
            self.sandstone,
            self.copper_ore,
            self.gold_ore,
            self.redstone_ore,
            self.lapis_ore,
            self.diamond_ore,
            self.deepslate_coal_ore,
            self.deepslate_iron_ore,
            self.deepslate_copper_ore,
            self.deepslate_gold_ore,
            self.deepslate_redstone_ore,
            self.deepslate_lapis_ore,
            self.deepslate_diamond_ore,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverworldVegetation {
    pub birch_log: u16,
    pub spruce_log: u16,
    pub jungle_log: u16,
    pub acacia_log: u16,
    pub birch_leaves: u16,
    pub spruce_leaves: u16,
    pub jungle_leaves: u16,
    pub acacia_leaves: u16,
    pub dandelion: u16,
    pub poppy: u16,
    pub blue_orchid: u16,
    pub allium: u16,
    pub azure_bluet: u16,
    pub oxeye_daisy: u16,
    pub cornflower: u16,
    pub lily_of_the_valley: u16,
    pub fern: u16,
    pub tall_grass_lower: u16,
    pub tall_grass_upper: u16,
    pub large_fern_lower: u16,
    pub large_fern_upper: u16,
    pub sugar_cane: u16,
    pub cactus: u16,
    pub brown_mushroom: u16,
    pub red_mushroom: u16,
    pub pumpkin: u16,
    pub melon: u16,
}

impl OverworldVegetation {
    pub fn as_slice(&self) -> [u16; 27] {
        [
            self.birch_log,
            self.spruce_log,
            self.jungle_log,
            self.acacia_log,
            self.birch_leaves,
            self.spruce_leaves,
            self.jungle_leaves,
            self.acacia_leaves,
            self.dandelion,
            self.poppy,
            self.blue_orchid,
            self.allium,
            self.azure_bluet,
            self.oxeye_daisy,
            self.cornflower,
            self.lily_of_the_valley,
            self.fern,
            self.tall_grass_lower,
            self.tall_grass_upper,
            self.large_fern_lower,
            self.large_fern_upper,
            self.sugar_cane,
            self.cactus,
            self.brown_mushroom,
            self.red_mushroom,
            self.pumpkin,
            self.melon,
        ]
    }

    pub(crate) const fn is_log(&self, block: u16) -> bool {
        block == self.birch_log
            || block == self.spruce_log
            || block == self.jungle_log
            || block == self.acacia_log
    }

    pub(crate) const fn is_leaves(&self, block: u16) -> bool {
        block == self.birch_leaves
            || block == self.spruce_leaves
            || block == self.jungle_leaves
            || block == self.acacia_leaves
    }

    pub(crate) const fn is_snow_blocked_flora(&self, block: u16) -> bool {
        block == self.dandelion
            || block == self.poppy
            || block == self.blue_orchid
            || block == self.allium
            || block == self.azure_bluet
            || block == self.oxeye_daisy
            || block == self.cornflower
            || block == self.lily_of_the_valley
            || block == self.fern
            || block == self.tall_grass_lower
            || block == self.tall_grass_upper
            || block == self.large_fern_lower
            || block == self.large_fern_upper
            || block == self.sugar_cane
            || block == self.cactus
            || block == self.brown_mushroom
            || block == self.red_mushroom
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldgenParams {
    pub(crate) seed: i64,
    pub(crate) materials: Materials,
    pub(crate) perm: [u8; 512],
    preset: TerrainPreset,
}

impl WorldgenParams {
    pub fn try_new(seed: i64, materials: Materials, perm: [u8; 512]) -> Result<Self, KernelError> {
        let arr = materials.as_slice();
        for i in 0..15 {
            for j in (i + 1)..15 {
                if arr[i] == arr[j] {
                    let is_water_air = (i == 0 && j == 13) || (i == 13 && j == 0);
                    if !is_water_air {
                        return Err(KernelError::InvalidInput);
                    }
                }
            }
        }
        Ok(Self {
            seed,
            materials,
            perm,
            preset: TerrainPreset::Base,
        })
    }

    /// Selects the climate-driven terrain with thin snow, underground lava, deepslate, ore
    /// clusters, biomes, multi-species trees, and ecological surface flora.
    pub fn with_overworld(
        mut self,
        snow_layer: u16,
        lava: u16,
        underground: OverworldUnderground,
        biomes: OverworldBiomes,
        vegetation: OverworldVegetation,
    ) -> Result<Self, KernelError> {
        let materials = self.materials.as_slice();
        if materials.contains(&snow_layer)
            || snow_layer == lava
            || (lava != self.materials.air && materials.contains(&lava))
        {
            return Err(KernelError::InvalidInput);
        }
        let extra = underground.as_slice();
        for (i, &id) in extra.iter().enumerate() {
            if id == snow_layer
                || id == lava
                || materials.contains(&id)
                || extra[i + 1..].contains(&id)
            {
                return Err(KernelError::InvalidInput);
            }
        }
        let veg = vegetation.as_slice();
        for (i, &id) in veg.iter().enumerate() {
            if id == snow_layer
                || id == lava
                || materials.contains(&id)
                || extra.contains(&id)
                || veg[i + 1..].contains(&id)
            {
                return Err(KernelError::InvalidInput);
            }
        }
        let biome_ids = biomes.as_slice();
        for (i, &id) in biome_ids.iter().enumerate() {
            if biome_ids[i + 1..].contains(&id) {
                return Err(KernelError::InvalidInput);
            }
        }
        self.preset = TerrainPreset::Overworld {
            snow_layer,
            lava,
            underground,
            biomes,
            vegetation,
            leaf_distances: None,
        };
        Ok(self)
    }

    /// Configures per-species `1..=7` Manhattan leaf distance state IDs for Overworld trees.
    pub fn with_leaf_distances(
        mut self,
        palette: LeafDistancePalette,
    ) -> Result<Self, KernelError> {
        let TerrainPreset::Overworld {
            snow_layer,
            lava,
            underground,
            vegetation,
            leaf_distances,
            ..
        } = &mut self.preset
        else {
            return Err(KernelError::InvalidInput);
        };
        palette.validate(&self.materials, *snow_layer, *lava, underground, vegetation)?;
        *leaf_distances = Some(palette);
        Ok(self)
    }

    /// Selects the enclosed cave terrain profile used by the depths dimension.
    pub fn with_depths(mut self, biome: u8) -> Self {
        self.preset = TerrainPreset::Depths { biome };
        self
    }

    /// Selects the classic flat terrain profile (bedrock, two dirt, grass).
    pub fn with_flat(mut self, biome: u8) -> Self {
        self.preset = TerrainPreset::Flat { biome };
        self
    }

    pub fn seed(&self) -> i64 {
        self.seed
    }

    pub fn materials(&self) -> Materials {
        self.materials
    }

    pub fn perm(&self) -> &[u8; 512] {
        &self.perm
    }

    pub(crate) fn as_legacy(&self) -> crate::worldgen::WorldgenParams {
        crate::worldgen::WorldgenParams {
            seed: self.seed,
            preset: self.preset,
            materials: crate::worldgen::Materials {
                air: self.materials.air,
                stone: self.materials.stone,
                dirt: self.materials.dirt,
                grass: self.materials.grass,
                bedrock: self.materials.bedrock,
                snow: self.materials.snow,
                sand: self.materials.sand,
                clay: self.materials.clay,
                gravel: self.materials.gravel,
                iron_ore: self.materials.iron_ore,
                coal_ore: self.materials.coal_ore,
                oak_log: self.materials.oak_log,
                leaves: self.materials.leaves,
                water: self.materials.water,
                short_grass: self.materials.short_grass,
            },
            perm: self.perm,
        }
    }
}

pub trait WorldgenOp {
    fn generate_chunk(
        &self,
        params: &WorldgenParams,
        chunk: [i32; 2],
        dst: &mut [u16],
    ) -> Result<usize, KernelError>;

    fn generate_chunk_with_biomes(
        &self,
        params: &WorldgenParams,
        chunk: [i32; 2],
        blocks: &mut [u16],
        biomes: &mut [u8],
    ) -> Result<(usize, usize), KernelError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeQuery {
    Height { x: i32, z: i32 },
    Terrain { position: [i32; 3] },
    Base { position: [i32; 3] },
    Biome { position: [i32; 3] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeValue {
    Height(i32),
    Block(u16),
    Biome(u8),
}

impl Default for ProbeValue {
    fn default() -> Self {
        ProbeValue::Block(0)
    }
}

pub trait ProbeOp {
    fn probe(
        &self,
        params: &WorldgenParams,
        queries: &[ProbeQuery],
        dst: &mut [ProbeValue],
    ) -> Result<usize, KernelError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_as_legacy() {
        let materials = Materials {
            air: 0,
            stone: 1,
            dirt: 2,
            grass: 3,
            bedrock: 4,
            snow: 5,
            sand: 6,
            clay: 7,
            gravel: 8,
            iron_ore: 9,
            coal_ore: 10,
            oak_log: 11,
            leaves: 12,
            water: 13,
            short_grass: 14,
        };
        let perm = [42; 512];
        let params = WorldgenParams::try_new(12345, materials, perm).unwrap();

        let legacy = params.as_legacy();
        assert_eq!(legacy.seed, 12345);
        assert_eq!(legacy.materials.air, 0);
        assert_eq!(legacy.materials.stone, 1);
        assert_eq!(legacy.materials.dirt, 2);
        assert_eq!(legacy.materials.grass, 3);
        assert_eq!(legacy.materials.bedrock, 4);
        assert_eq!(legacy.materials.snow, 5);
        assert_eq!(legacy.materials.sand, 6);
        assert_eq!(legacy.materials.clay, 7);
        assert_eq!(legacy.materials.gravel, 8);
        assert_eq!(legacy.materials.iron_ore, 9);
        assert_eq!(legacy.materials.coal_ore, 10);
        assert_eq!(legacy.materials.oak_log, 11);
        assert_eq!(legacy.materials.leaves, 12);
        assert_eq!(legacy.materials.water, 13);
        assert_eq!(legacy.materials.short_grass, 14);
        assert_eq!(legacy.perm, perm);
    }
}
