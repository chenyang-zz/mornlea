use std::sync::{Arc, OnceLock};

use domain::blocks::{
    AIR, Axis, BARRIER, BLOCK_ID_MAX, BedPart, BlockId, BlockState, HorizontalFacing, PlantHalf,
    TorchMount, block_id, state_of,
};
use engine::native::contracts::{MeshModel, MeshRegistry, MeshRegistryEntry};

use crate::ClientError;

const BLOCK_COUNT: usize = BLOCK_ID_MAX as usize;
const WORDS_PER_ROW: usize = BLOCK_COUNT.div_ceil(64);
const VISIBILITY_WORDS: usize = BLOCK_COUNT * WORDS_PER_ROW;
const WATER_MATERIAL: u16 = 28;

static MESH_REGISTRY: OnceLock<Arc<MeshRegistry>> = OnceLock::new();

const fn horizontal_face_index(facing: HorizontalFacing) -> usize {
    match facing {
        HorizontalFacing::West => 0,
        HorizontalFacing::East => 1,
        HorizontalFacing::North => 4,
        HorizontalFacing::South => 5,
    }
}

const fn log_faces(axis: Axis, side: u16, top: u16) -> [u16; 6] {
    match axis {
        Axis::Y => [side, side, top, top, side, side],
        Axis::X => [top, top, side, side, side, side],
        Axis::Z => [side, side, side, side, top, top],
    }
}

const fn block_material(id: u16) -> [u16; 6] {
    let Some(state) = state_of(id) else {
        unreachable!()
    };
    if let Some(material) = super::materials_survival::survival_block_material(state) {
        return material;
    }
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
            Some(axis) => log_faces(axis, 18, 19),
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
        BlockId::Water => [WATER_MATERIAL; 6],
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
        BlockId::Lava => [181; 6],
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
        BlockId::BirchLog => match state.axis() {
            Some(axis) => log_faces(axis, 204, 205),
            None => unreachable!(),
        },
        BlockId::SpruceLog => match state.axis() {
            Some(axis) => log_faces(axis, 206, 207),
            None => unreachable!(),
        },
        BlockId::JungleLog => match state.axis() {
            Some(axis) => log_faces(axis, 208, 209),
            None => unreachable!(),
        },
        BlockId::AcaciaLog => match state.axis() {
            Some(axis) => log_faces(axis, 210, 211),
            None => unreachable!(),
        },
        BlockId::BirchPlanks => [212; 6],
        BlockId::SprucePlanks => [213; 6],
        BlockId::JunglePlanks => [214; 6],
        BlockId::AcaciaPlanks => [215; 6],
        BlockId::BirchLeaves => [222; 6],
        BlockId::SpruceLeaves => [223; 6],
        BlockId::JungleLeaves => [224; 6],
        BlockId::AcaciaLeaves => [225; 6],
        BlockId::BirchSapling => [226; 6],
        BlockId::SpruceSapling => [227; 6],
        BlockId::JungleSapling => [228; 6],
        BlockId::AcaciaSapling => [229; 6],
        BlockId::Dandelion => [230; 6],
        BlockId::Poppy => [231; 6],
        BlockId::BlueOrchid => [232; 6],
        BlockId::Allium => [233; 6],
        BlockId::AzureBluet => [234; 6],
        BlockId::OxeyeDaisy => [235; 6],
        BlockId::Cornflower => [236; 6],
        BlockId::LilyOfTheValley => [237; 6],
        BlockId::Fern => [238; 6],
        BlockId::TallGrass => match state.plant_half() {
            Some(PlantHalf::Lower) => [239; 6],
            Some(PlantHalf::Upper) => [240; 6],
            None => unreachable!(),
        },
        BlockId::LargeFern => match state.plant_half() {
            Some(PlantHalf::Lower) => [241; 6],
            Some(PlantHalf::Upper) => [242; 6],
            None => unreachable!(),
        },
        BlockId::SugarCane => [243; 6],
        BlockId::Cactus => [217, 217, 216, 216, 217, 217],
        BlockId::BrownMushroom => [244; 6],
        BlockId::RedMushroom => [245; 6],
        BlockId::Pumpkin => [219, 219, 218, 218, 219, 219],
        BlockId::Melon => [221, 221, 220, 220, 221, 221],
        BlockId::OakStairs | BlockId::OakSlab | BlockId::OakFence | BlockId::OakFenceGate => {
            [20; 6]
        }
        BlockId::CobblestoneStairs | BlockId::CobblestoneSlab | BlockId::CobblestoneWall => [14; 6],
        BlockId::OakTrapdoor => [247; 6],
        BlockId::Ladder => [248; 6],
        BlockId::GlassPane => [13; 6],
        BlockId::IronBars => [249; 6],
        BlockId::WhiteCarpet => [22; 6],
        BlockId::Obsidian => [250; 6],
        BlockId::Basalt => match state.axis() {
            Some(axis) => log_faces(axis, 251, 252),
            None => unreachable!(),
        },
        BlockId::SoulSoil => [253; 6],
        BlockId::BlueIce => [254; 6],
        BlockId::Fire => [255; 6],
        BlockId::SoulFire => [452; 6],
        BlockId::Netherrack => [453; 6],
        BlockId::RedSand => [445; 6],
        BlockId::WhiteConcretePowder => [446; 6],
        BlockId::WhiteConcrete => [447; 6],
        BlockId::DragonEgg => [448; 6],
        BlockId::PointedDripstone => [449; 6],
        BlockId::Tnt => [455, 455, 457, 456, 455, 455],
        _ => unreachable!(),
    }
}

const fn block_model(id: u16) -> MeshModel {
    if world::is_non_full_arch_block(id) {
        return MeshModel::SubBoxes;
    }
    let Some(state) = state_of(id) else {
        unreachable!()
    };
    if state.block().is_bed() {
        return MeshModel::Bed;
    }
    match state.block() {
        BlockId::Torch | BlockId::RedstoneTorch | BlockId::SoulTorch => match state.torch_mount() {
            Some(TorchMount::Standing) => MeshModel::StandingTorch,
            Some(TorchMount::WallPosX) => MeshModel::WallTorchPosX,
            Some(TorchMount::WallNegX) => MeshModel::WallTorchNegX,
            Some(TorchMount::WallPosZ) => MeshModel::WallTorchPosZ,
            Some(TorchMount::WallNegZ) => MeshModel::WallTorchNegZ,
            None => unreachable!(),
        },
        _ => MeshModel::Default,
    }
}

const fn fluid_height_raw(id: u16) -> u8 {
    let Some(state) = state_of(id) else {
        unreachable!()
    };
    if state.is_waterlogged() {
        return 14;
    }
    match state.block() {
        BlockId::Water => match state.water_level() {
            Some(level) => 14 - level,
            None => unreachable!(),
        },
        BlockId::Lava => match state.lava_level() {
            Some(level) => 14 - level,
            None => unreachable!(),
        },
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
    let block = state.block();
    if block.is_sapling() || block.is_flower() || block.is_mushroom() {
        return false;
    }
    if block.is_leaves() {
        let adjacent_is_leaves = match block_id(adjacent) {
            Some(adj_block) => adj_block.is_leaves(),
            None => false,
        };
        return adjacent == AIR || (world::is_water(adjacent) && !adjacent_is_leaves);
    }
    match block {
        BlockId::Air
        | BlockId::Wheat
        | BlockId::Potato
        | BlockId::Carrot
        | BlockId::ShortGrass
        | BlockId::Fern
        | BlockId::TallGrass
        | BlockId::LargeFern
        | BlockId::SugarCane
        | BlockId::Fire
        | BlockId::SoulFire => false,
        BlockId::Water => !world::is_block_opaque(adjacent) && !world::is_water(adjacent),
        BlockId::Glass
        | BlockId::Torch
        | BlockId::RedstoneTorch
        | BlockId::SoulTorch
        | BlockId::SnowLayer => adjacent == AIR,
        BlockId::Lava => !world::is_lava(adjacent) && !world::is_block_opaque(adjacent),
        BlockId::Cactus => {
            !matches!(block_id(adjacent), Some(BlockId::Cactus))
                && !world::is_block_opaque(adjacent)
        }
        _ => !world::is_block_opaque(adjacent),
    }
}

fn build_mesh_registry_uncached() -> Result<Arc<MeshRegistry>, ClientError> {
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
    let mut visibility = vec![0_u64; VISIBILITY_WORDS];
    for id in 0..BLOCK_ID_MAX {
        let row = usize::from(id) * WORDS_PER_ROW;
        for adjacent in 0..BLOCK_ID_MAX {
            if face_visible(id, adjacent) {
                let col = usize::from(adjacent);
                visibility[row + (col >> 6)] |= 1_u64 << (col & 63);
            }
        }
    }
    let mut sub_boxes = Vec::new();
    let mut sub_box_ranges = Vec::with_capacity(BLOCK_COUNT);
    for id in 0..BLOCK_ID_MAX {
        let boxes = world::block_mesh_sub_boxes(id);
        let start = sub_boxes.len() as u32;
        sub_boxes.extend_from_slice(boxes);
        sub_box_ranges.push((start, boxes.len() as u8));
    }
    let waterlogged_ids: Vec<u16> = (0..BLOCK_ID_MAX)
        .filter(|&id| state_of(id).is_some_and(BlockState::is_waterlogged))
        .collect();
    MeshRegistry::try_new_with_boxes(
        &entries,
        &visibility,
        &sub_boxes,
        &sub_box_ranges,
        AIR,
        BARRIER,
    )
    .and_then(|registry| registry.with_water_overlay(WATER_MATERIAL, &waterlogged_ids))
    .map(Arc::new)
    .map_err(|_| ClientError::Internal)
}

pub(super) fn build_mesh_registry() -> Result<Arc<MeshRegistry>, ClientError> {
    if let Some(cached) = MESH_REGISTRY.get() {
        return Ok(Arc::clone(cached));
    }
    let built = build_mesh_registry_uncached()?;
    let _ = MESH_REGISTRY.set(Arc::clone(&built));
    Ok(built)
}

#[cfg(test)]
pub(super) fn rebuild_mesh_registry_with_entries(
    registry: &MeshRegistry,
    entries: &[MeshRegistryEntry],
) -> Result<MeshRegistry, ClientError> {
    let mut ranges = Vec::with_capacity(registry.entries().len());
    let mut sub_boxes = Vec::new();
    let mut waterlogged_ids = Vec::new();
    for entry in registry.entries() {
        let boxes = registry.sub_boxes(entry.id);
        let start = sub_boxes.len() as u32;
        sub_boxes.extend_from_slice(boxes);
        ranges.push((start, boxes.len() as u8));
        if registry.is_waterlogged(entry.id) {
            waterlogged_ids.push(entry.id);
        }
    }
    let rebuilt = MeshRegistry::try_new_with_boxes(
        entries,
        registry.visibility(),
        &sub_boxes,
        &ranges,
        registry.air(),
        registry.barrier(),
    )
    .map_err(|_| ClientError::Internal)?;
    match registry.water_overlay_material() {
        Some(water_material) => rebuilt
            .with_water_overlay(water_material, &waterlogged_ids)
            .map_err(|_| ClientError::Internal),
        None => Ok(rebuilt),
    }
}
