use std::sync::Arc;

use domain::blocks::{
    AIR, BARRIER, BED_FOOT_SOUTH, BED_HEAD_EAST, BEDROCK, BLOCK_ID_MAX, BRICK, CARROT_FIRST,
    CARROT_MATURE, CLAY, COBBLED_DEEPSLATE, COBBLESTONE, COPPER_ORE, DEEPSLATE, DEEPSLATE_COAL_ORE,
    DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE, DEEPSLATE_IRON_ORE,
    DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, DIRT, DOOR_LOWER_FIRST, DOOR_UPPER,
    FARMLAND_DRY, FARMLAND_WET, GLASS, GOLD_ORE, GRASS, GRAVEL, LAPIS_ORE, LAVA_SOURCE, LEAVES,
    LIGHT_BLOCK, MOSSY_COBBLESTONE, OAK_LOG, OAK_PLANKS, POTATO_FIRST, POTATO_MATURE, REDSTONE_ORE,
    SAPLING, SHORT_GRASS, SNOW_BLOCK, SNOW_LAYER_1, SNOW_LAYER_4, STONE, TORCH_STANDING,
    TORCH_WALL_NEG_X, TORCH_WALL_NEG_Z, TORCH_WALL_POS_X, TORCH_WALL_POS_Z, WATER_LEVEL_7,
    WATER_SOURCE, WHEAT_FIRST, WHEAT_MATURE, WORKBENCH,
};
use engine::native::contracts::{MeshModel, MeshRegistry, MeshRegistryEntry};

use crate::ClientError;

const BLOCK_COUNT: usize = BLOCK_ID_MAX as usize;
const WORDS_PER_ROW: usize = BLOCK_COUNT.div_ceil(64);
const VISIBILITY_WORDS: usize = BLOCK_COUNT * WORDS_PER_ROW;

fn block_material(id: u16) -> [u16; 6] {
    match id {
        AIR | BARRIER | STONE => [0; 6],
        DIRT => [1; 6],
        GRASS => [3, 3, 1, 2, 3, 3],
        BEDROCK..=LIGHT_BLOCK => [id - 1; 6],
        COBBLESTONE..=GRAVEL => [id + 1; 6],
        OAK_LOG => [18, 18, 19, 19, 18, 18],
        OAK_PLANKS => [20; 6],
        LEAVES => [12; 6],
        GLASS => [13; 6],
        BRICK..=CLAY => [id; 6],
        SNOW_BLOCK => [26, 26, 26, 25, 26, 26],
        MOSSY_COBBLESTONE => [27; 6],
        WATER_SOURCE..=WATER_LEVEL_7 => [28; 6],
        FARMLAND_DRY => [29; 6],
        FARMLAND_WET => [30; 6],
        WHEAT_FIRST..=WHEAT_MATURE => [31 + (id - WHEAT_FIRST); 6],
        WORKBENCH => [57, 57, 58, 56, 57, 57],
        POTATO_FIRST..=POTATO_MATURE => [39 + (id - POTATO_FIRST); 6],
        CARROT_FIRST..=CARROT_MATURE => [47 + (id - CARROT_FIRST); 6],
        DOOR_LOWER_FIRST..=DOOR_UPPER => [55; 6],
        TORCH_STANDING..=TORCH_WALL_NEG_Z => [59; 6],
        BED_FOOT_SOUTH..=BED_HEAD_EAST => [20, 20, 20, 60 + (id - BED_FOOT_SOUTH), 20, 20],
        SHORT_GRASS => [68; 6],
        SNOW_LAYER_1..=SNOW_LAYER_4 => [163, 163, 163, 162, 163, 163],
        SAPLING => [164; 6],
        LAVA_SOURCE => [181; 6],
        DEEPSLATE => [183, 183, 182, 182, 183, 183],
        COBBLED_DEEPSLATE => [184; 6],
        COPPER_ORE => [185; 6],
        GOLD_ORE => [186; 6],
        REDSTONE_ORE => [187; 6],
        LAPIS_ORE => [188; 6],
        DIAMOND_ORE => [189; 6],
        DEEPSLATE_COAL_ORE => [190; 6],
        DEEPSLATE_IRON_ORE => [191; 6],
        DEEPSLATE_COPPER_ORE => [192; 6],
        DEEPSLATE_GOLD_ORE => [193; 6],
        DEEPSLATE_REDSTONE_ORE => [194; 6],
        DEEPSLATE_LAPIS_ORE => [195; 6],
        DEEPSLATE_DIAMOND_ORE => [196; 6],
        _ => unreachable!("block id must be below BLOCK_ID_MAX"),
    }
}

const fn block_model(id: u16) -> MeshModel {
    match id {
        TORCH_STANDING => MeshModel::StandingTorch,
        TORCH_WALL_POS_X => MeshModel::WallTorchPosX,
        TORCH_WALL_NEG_X => MeshModel::WallTorchNegX,
        TORCH_WALL_POS_Z => MeshModel::WallTorchPosZ,
        TORCH_WALL_NEG_Z => MeshModel::WallTorchNegZ,
        BED_FOOT_SOUTH..=BED_HEAD_EAST => MeshModel::Bed,
        _ => MeshModel::Default,
    }
}

const fn fluid_height_raw(id: u16) -> u8 {
    match id {
        WATER_SOURCE..=WATER_LEVEL_7 => 14 - (id - WATER_SOURCE) as u8,
        LAVA_SOURCE => 14,
        _ => 0,
    }
}

const fn block_top_raw(id: u16) -> u8 {
    match id {
        FARMLAND_DRY | FARMLAND_WET => 14,
        SNOW_LAYER_1..=SNOW_LAYER_4 => (id - SNOW_LAYER_1 + 1) as u8,
        _ => 0,
    }
}

const fn face_visible(id: u16, adjacent: u16) -> bool {
    match id {
        AIR
        | WHEAT_FIRST..=WHEAT_MATURE
        | POTATO_FIRST..=POTATO_MATURE
        | CARROT_FIRST..=CARROT_MATURE
        | SHORT_GRASS
        | SAPLING => false,
        LEAVES
        | GLASS
        | WATER_SOURCE..=WATER_LEVEL_7
        | TORCH_STANDING..=TORCH_WALL_NEG_Z
        | SNOW_LAYER_1..=SNOW_LAYER_4 => adjacent == AIR,
        LAVA_SOURCE => adjacent != LAVA_SOURCE && !world::is_block_opaque(adjacent),
        _ => !world::is_block_opaque(adjacent),
    }
}

pub(super) fn build_mesh_registry() -> Result<Arc<MeshRegistry>, ClientError> {
    let entries: Vec<MeshRegistryEntry> = (0..BLOCK_ID_MAX)
        .map(|id| MeshRegistryEntry {
            id,
            opaque: world::is_block_opaque(id),
            emission: world::block_emission(id),
            material: block_material(id),
            fluid_height: fluid_height_raw(id),
            light_attenuation: world::block_light_attenuation(id),
            block_top_raw: block_top_raw(id),
            model: block_model(id),
        })
        .collect();
    let mut visibility = [0_u64; VISIBILITY_WORDS];
    for id in 0..BLOCK_ID_MAX {
        let row = usize::from(id) * WORDS_PER_ROW;
        for adjacent in 0..BLOCK_ID_MAX {
            if face_visible(id, adjacent) {
                let col = usize::from(adjacent);
                visibility[row + (col >> 6)] |= 1_u64 << (col & 63);
            }
        }
    }
    MeshRegistry::try_new(&entries, &visibility, AIR, BARRIER)
        .map(Arc::new)
        .map_err(|_| ClientError::Internal)
}
