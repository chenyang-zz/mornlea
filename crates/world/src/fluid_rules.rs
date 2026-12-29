use crate::block_support::{SupportFace, SupportType, is_face_sturdy};
use domain::blocks::{
    AIR as AIR_BLOCK, BLOCK_ID_MAX, BlockId, WATER_FALLING, WATER_LEVEL_7, WATER_SOURCE, state_of,
};
use engine::native::contracts::fluid::{
    FluidBlockInfo, FluidDirection, OCCLUDES_ALL, OCCLUDES_NONE, RawWater, WaterState,
};

pub const WATER_SOURCE_BLOCK: u16 = WATER_SOURCE;
pub const WATER_FALLING_BLOCK: u16 = WATER_FALLING;
pub const WATER_LEVEL_7_BLOCK: u16 = WATER_LEVEL_7;

const AIR: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: true,
    can_waterlog: false,
    solid_support: false,
    raw_water: RawWater::None,
    occludes_faces: OCCLUDES_NONE,
};

const SOLID: FluidBlockInfo = FluidBlockInfo::SEALED;

const SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: false,
    can_waterlog: false,
    solid_support: false,
    raw_water: RawWater::Source,
    occludes_faces: OCCLUDES_NONE,
};

const fn flowing(amount: u8) -> FluidBlockInfo {
    FluidBlockInfo {
        can_hold_water: true,
        can_waterlog: false,
        solid_support: false,
        raw_water: RawWater::Flowing(amount),
        occludes_faces: OCCLUDES_NONE,
    }
}

const fn sturdy_full_occlusion_mask(id: u16) -> u8 {
    let mut mask = OCCLUDES_NONE;
    if is_face_sturdy(id, SupportFace::Down, SupportType::Full) {
        mask |= FluidDirection::Down.bit();
    }
    if is_face_sturdy(id, SupportFace::Up, SupportType::Full) {
        mask |= FluidDirection::Up.bit();
    }
    if is_face_sturdy(id, SupportFace::North, SupportType::Full) {
        mask |= FluidDirection::North.bit();
    }
    if is_face_sturdy(id, SupportFace::South, SupportType::Full) {
        mask |= FluidDirection::South.bit();
    }
    if is_face_sturdy(id, SupportFace::West, SupportType::Full) {
        mask |= FluidDirection::West.bit();
    }
    if is_face_sturdy(id, SupportFace::East, SupportType::Full) {
        mask |= FluidDirection::East.bit();
    }
    mask
}

const fn is_washable_or_air(block: BlockId) -> bool {
    matches!(
        block,
        BlockId::Air
            | BlockId::Wheat
            | BlockId::Potato
            | BlockId::Carrot
            | BlockId::Torch
            | BlockId::ShortGrass
            | BlockId::SnowLayer
            | BlockId::Fern
            | BlockId::WhiteCarpet
    ) || block.is_sapling()
        || block.is_flower()
        || block.is_mushroom()
        || block.is_double_plant()
}

const FLUID_BLOCK_TABLE: [FluidBlockInfo; BLOCK_ID_MAX as usize] = {
    let mut table = [SOLID; BLOCK_ID_MAX as usize];
    let mut id = 0u16;
    while id < BLOCK_ID_MAX {
        table[id as usize] = match state_of(id) {
            Some(state) => {
                let block = state.block();
                if is_washable_or_air(block) {
                    AIR
                } else if matches!(block, BlockId::Water) {
                    match state.water_level() {
                        Some(0) => SOURCE,
                        Some(level) => flowing(8 - level),
                        None => SOLID,
                    }
                } else if state.is_waterlogged() {
                    FluidBlockInfo {
                        can_hold_water: false,
                        can_waterlog: false,
                        solid_support: true,
                        raw_water: RawWater::Source,
                        occludes_faces: sturdy_full_occlusion_mask(id),
                    }
                } else if state.can_waterlog() {
                    FluidBlockInfo {
                        can_hold_water: false,
                        can_waterlog: true,
                        solid_support: true,
                        raw_water: RawWater::None,
                        occludes_faces: sturdy_full_occlusion_mask(id),
                    }
                } else if matches!(
                    block,
                    BlockId::Farmland | BlockId::Door | BlockId::Bed | BlockId::OakFenceGate
                ) {
                    FluidBlockInfo {
                        can_hold_water: false,
                        can_waterlog: false,
                        solid_support: true,
                        raw_water: RawWater::None,
                        occludes_faces: sturdy_full_occlusion_mask(id),
                    }
                } else {
                    SOLID
                }
            }
            None => SOLID,
        };
        id += 1;
    }
    table
};

pub fn block_fluid_info(block: u16) -> FluidBlockInfo {
    FLUID_BLOCK_TABLE
        .get(usize::from(block))
        .copied()
        .unwrap_or(FluidBlockInfo::SEALED)
}

pub fn water_state_to_block(state: WaterState) -> u16 {
    match state {
        WaterState::Empty => AIR_BLOCK,
        WaterState::Source => WATER_SOURCE_BLOCK,
        WaterState::Falling => WATER_FALLING_BLOCK,
        WaterState::Flowing { amount } => WATER_LEVEL_7_BLOCK + 1 - u16::from(amount.clamp(1, 7)),
    }
}

pub fn is_fluid_washable_non_water(block: u16) -> bool {
    block != AIR_BLOCK && block_fluid_info(block).is_spread_target()
}

pub fn fluid_own_height(block: u16) -> f32 {
    match block_fluid_info(block).raw_water {
        RawWater::None => 0.0,
        RawWater::Source => 8.0 / 9.0,
        RawWater::Flowing(amount) => f32::from(amount) / 9.0,
    }
}

pub fn fluid_height_at(block: u16, above: impl FnOnce() -> Option<u16>) -> f32 {
    if !block_fluid_info(block).is_water() {
        return 0.0;
    }
    if above().is_some_and(|top| block_fluid_info(top).is_water()) {
        1.0
    } else {
        fluid_own_height(block)
    }
}

pub fn fluid_camera_height_at(block: u16, above: impl FnOnce() -> Option<u16>) -> f32 {
    let info = block_fluid_info(block);
    if !info.is_water() {
        return 0.0;
    }
    let above_block = above();
    if info.is_source()
        && above_block.is_some_and(|b| is_face_sturdy(b, SupportFace::Down, SupportType::Full))
    {
        return 1.0;
    }
    if above_block.is_some_and(|top| block_fluid_info(top).is_water()) {
        1.0
    } else {
        fluid_own_height(block)
    }
}

pub fn blocks_fluid_flow(block: u16) -> bool {
    let info = block_fluid_info(block);
    !info.can_hold_water && !info.is_water()
}

pub fn is_fluid_solid_wall_face(block: u16) -> bool {
    block_fluid_info(block).occludes_faces == OCCLUDES_ALL
}

pub fn fluid_cell_info(
    block: u16,
    above_is_water: bool,
) -> engine::native::contracts::physics::FluidCellInfo {
    let info = block_fluid_info(block);
    engine::native::contracts::physics::FluidCellInfo {
        is_water: info.is_water(),
        is_source: info.is_source(),
        is_falling: block == WATER_FALLING_BLOCK && above_is_water,
        own_height: fluid_own_height(block),
        blocks_flow: !info.can_hold_water && !info.is_water(),
        sturdy_down: is_face_sturdy(block, SupportFace::Down, SupportType::Full),
        solid_wall: is_fluid_solid_wall_face(block),
    }
}

#[cfg(test)]
#[path = "fluid_rules_tests.rs"]
mod tests;
