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
}

impl OverworldBiomes {
    pub fn as_slice(&self) -> [u8; 10] {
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
    pub fn as_slice(&self) -> [u16; 13] {
        [
            self.deepslate,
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

    /// Selects the climate-driven terrain with thin snow, underground lava, deepslate, ore clusters, and biomes.
    pub fn with_overworld(
        mut self,
        snow_layer: u16,
        lava: u16,
        underground: OverworldUnderground,
        biomes: OverworldBiomes,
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
        };
        Ok(self)
    }

    /// Selects the enclosed cave terrain profile used by the depths dimension.
    pub fn with_depths(mut self, biome: u8) -> Self {
        self.preset = TerrainPreset::Depths { biome };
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeRequest {
    pub seed: i64,
    pub root: [i32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeBlock {
    pub offset: [i8; 3],
    pub block: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeBlocks {
    pub(crate) records: [TreeBlock; 128],
    pub(crate) len: usize,
}

impl TreeBlocks {
    pub fn from_parts(records: [TreeBlock; 128], len: usize) -> Result<Self, KernelError> {
        if len > 128 {
            return Err(KernelError::InvalidInput);
        }
        Ok(Self { records, len })
    }

    pub fn records(&self) -> &[TreeBlock] {
        &self.records[..self.len]
    }
}

pub trait TreeOp {
    fn tree_blocks(&self, request: &TreeRequest) -> Result<TreeBlocks, KernelError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LodStep {
    Two,
    Four,
    Eight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LodFace {
    Top = 0,
    NegX = 1,
    PosX = 2,
    NegZ = 3,
    PosZ = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LodQuad {
    pub(crate) x: i32,
    pub(crate) z: i32,
    pub(crate) y: i32,
    pub(crate) w: u16,
    pub(crate) d: u16,
    pub(crate) face: LodFace,
    pub(crate) material: u16,
    pub(crate) shade: u8,
}

impl Default for LodQuad {
    fn default() -> Self {
        Self {
            x: 0,
            z: 0,
            y: 0,
            w: 1,
            d: 1,
            face: LodFace::Top,
            material: 0,
            shade: 0,
        }
    }
}

impl LodQuad {
    pub fn x(&self) -> i32 {
        self.x
    }
    pub fn z(&self) -> i32 {
        self.z
    }
    pub fn y(&self) -> i32 {
        self.y
    }
    pub fn w(&self) -> u16 {
        self.w
    }
    pub fn d(&self) -> u16 {
        self.d
    }
    pub fn face(&self) -> LodFace {
        self.face
    }
    pub fn material(&self) -> u16 {
        self.material
    }
    pub fn shade(&self) -> u8 {
        self.shade
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodRequest<'a> {
    pub params: &'a WorldgenParams,
    pub tile: [i32; 2],
    pub step: LodStep,
}

pub struct LodScratch {
    pub(crate) samples: Box<[[i32; 2]; 1156]>,
    pub(crate) stage: Box<[LodQuad; 3136]>,
}

impl LodScratch {
    pub fn try_new() -> Result<Self, KernelError> {
        let samples = vec![[0i32; 2]; 1156].into_boxed_slice();
        let samples = match samples.try_into() {
            Ok(b) => b,
            Err(_) => return Err(KernelError::Allocation),
        };
        let stage = vec![LodQuad::default(); 3136].into_boxed_slice();
        let stage = match stage.try_into() {
            Ok(b) => b,
            Err(_) => return Err(KernelError::Allocation),
        };
        Ok(Self { samples, stage })
    }
}

pub trait LodOp {
    fn build(
        &self,
        request: &LodRequest<'_>,
        scratch: &mut LodScratch,
        dst: &mut [LodQuad],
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
