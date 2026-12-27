use std::sync::Arc;

use domain::blocks::{
    AIR, Axis, BARRIER, BLOCK_ID_MAX, BedPart, BlockId, HorizontalFacing, LAVA_SOURCE, TorchMount,
    state_of,
};
use engine::native::contracts::{MeshModel, MeshRegistry, MeshRegistryEntry};

use crate::ClientError;

const BLOCK_COUNT: usize = BLOCK_ID_MAX as usize;
const WORDS_PER_ROW: usize = BLOCK_COUNT.div_ceil(64);
const VISIBILITY_WORDS: usize = BLOCK_COUNT * WORDS_PER_ROW;

const fn horizontal_face_index(facing: HorizontalFacing) -> usize {
    match facing {
        HorizontalFacing::West => 0,
        HorizontalFacing::East => 1,
        HorizontalFacing::North => 4,
        HorizontalFacing::South => 5,
    }
}

const fn block_material(id: u16) -> [u16; 6] {
    let Some(state) = state_of(id) else {
        unreachable!()
    };
    match state.block() {
        BlockId::Air | BlockId::Barrier | BlockId::Stone => [0; 6],
        BlockId::Dirt => [1; 6],
        BlockId::Grass => [3, 3, 1, 2, 3, 3],
        BlockId::Bedrock => [4; 6],
        BlockId::StoneBrick => [5; 6],
        BlockId::CoalOre => [6; 6],
        BlockId::IronOre => [7; 6],
        BlockId::Furnace => {
            let Some(facing) = state.facing() else {
                unreachable!()
            };
            let mut faces = [15; 6];
            faces[horizontal_face_index(facing)] = 8;
            faces
        }
        BlockId::IronBlock => [9; 6],
        BlockId::Chest => {
            let Some(facing) = state.facing() else {
                unreachable!()
            };
            let mut faces = [20; 6];
            faces[horizontal_face_index(facing)] = 10;
            faces
        }
        BlockId::LightBlock => [11; 6],
        BlockId::Cobblestone => [14; 6],
        BlockId::SmoothStone => [15; 6],
        BlockId::Sand => [16; 6],
        BlockId::Gravel => [17; 6],
        BlockId::OakLog => match state.axis() {
            Some(Axis::Y) => [18, 18, 19, 19, 18, 18],
            Some(Axis::X) => [19, 19, 18, 18, 18, 18],
            Some(Axis::Z) => [18, 18, 18, 18, 19, 19],
            None => unreachable!(),
        },
        BlockId::OakPlanks => [20; 6],
        BlockId::Leaves => [12; 6],
        BlockId::Glass => [13; 6],
        BlockId::Brick => [21; 6],
        BlockId::WhiteWool => [22; 6],
        BlockId::RoofTile => [23; 6],
        BlockId::Clay => [24; 6],
        BlockId::SnowBlock => [26, 26, 26, 25, 26, 26],
        BlockId::MossyCobblestone => [27; 6],
        BlockId::Water => [28; 6],
        BlockId::Farmland => match state.moisture() {
            Some(0) => [29; 6],
            Some(1) => [30; 6],
            _ => unreachable!(),
        },
        BlockId::Wheat => match state.age() {
            Some(age) => [31 + age as u16; 6],
            None => unreachable!(),
        },
        BlockId::Workbench => [57, 57, 58, 56, 57, 57],
        BlockId::Potato => match state.age() {
            Some(age) => [39 + age as u16; 6],
            None => unreachable!(),
        },
        BlockId::Carrot => match state.age() {
            Some(age) => [47 + age as u16; 6],
            None => unreachable!(),
        },
        BlockId::Door => [55; 6],
        BlockId::Torch => [59; 6],
        BlockId::Bed => {
            let base = match state.bed_part() {
                Some(BedPart::Foot) => 60,
                Some(BedPart::Head) => 64,
                None => unreachable!(),
            };
            let Some(facing) = state.facing() else {
                unreachable!()
            };
            [20, 20, 20, base + facing as u16, 20, 20]
        }
        BlockId::ShortGrass => [68; 6],
        BlockId::SnowLayer => [163, 163, 163, 162, 163, 163],
        BlockId::Sapling => [164; 6],
        BlockId::LavaSource => [181; 6],
        BlockId::Deepslate => [183, 183, 182, 182, 183, 183],
        BlockId::CobbledDeepslate => [184; 6],
        BlockId::CopperOre => [185; 6],
        BlockId::GoldOre => [186; 6],
        BlockId::RedstoneOre => [187; 6],
        BlockId::LapisOre => [188; 6],
        BlockId::DiamondOre => [189; 6],
        BlockId::DeepslateCoalOre => [190; 6],
        BlockId::DeepslateIronOre => [191; 6],
        BlockId::DeepslateCopperOre => [192; 6],
        BlockId::DeepslateGoldOre => [193; 6],
        BlockId::DeepslateRedstoneOre => [194; 6],
        BlockId::DeepslateLapisOre => [195; 6],
        BlockId::DeepslateDiamondOre => [196; 6],
    }
}

const fn block_model(id: u16) -> MeshModel {
    let Some(state) = state_of(id) else {
        unreachable!()
    };
    match state.block() {
        BlockId::Torch => match state.torch_mount() {
            Some(TorchMount::Standing) => MeshModel::StandingTorch,
            Some(TorchMount::WallPosX) => MeshModel::WallTorchPosX,
            Some(TorchMount::WallNegX) => MeshModel::WallTorchNegX,
            Some(TorchMount::WallPosZ) => MeshModel::WallTorchPosZ,
            Some(TorchMount::WallNegZ) => MeshModel::WallTorchNegZ,
            None => unreachable!(),
        },
        BlockId::Bed => MeshModel::Bed,
        _ => MeshModel::Default,
    }
}

const fn fluid_height_raw(id: u16) -> u8 {
    let Some(state) = state_of(id) else {
        unreachable!()
    };
    match state.block() {
        BlockId::Water => match state.water_level() {
            Some(level) => 14 - level,
            None => unreachable!(),
        },
        BlockId::LavaSource => 14,
        _ => 0,
    }
}

const fn block_top_raw(id: u16) -> u8 {
    let Some(state) = state_of(id) else {
        unreachable!()
    };
    match state.block() {
        BlockId::Farmland => 14,
        BlockId::SnowLayer => match state.snow_layers() {
            Some(layers) => layers,
            None => unreachable!(),
        },
        _ => 0,
    }
}

const fn face_visible(id: u16, adjacent: u16) -> bool {
    let Some(state) = state_of(id) else {
        unreachable!()
    };
    match state.block() {
        BlockId::Air
        | BlockId::Wheat
        | BlockId::Potato
        | BlockId::Carrot
        | BlockId::ShortGrass
        | BlockId::Sapling => false,
        BlockId::Leaves | BlockId::Glass | BlockId::Water | BlockId::Torch | BlockId::SnowLayer => {
            adjacent == AIR
        }
        BlockId::LavaSource => adjacent != LAVA_SOURCE && !world::is_block_opaque(adjacent),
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
