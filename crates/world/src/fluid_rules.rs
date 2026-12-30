use crate::block_support::{SupportFace, SupportType, is_face_sturdy};
use crate::ray_shapes::{is_lava, is_lava_source, is_water};
use domain::Dimension;
use domain::blocks::{
    AIR as AIR_BLOCK, BASALT, BLOCK_ID_MAX, BlockId, COBBLESTONE, LAVA_FALLING, LAVA_LEVEL_7,
    LAVA_SOURCE, OBSIDIAN, WATER_FALLING, WATER_LEVEL_7, WATER_SOURCE, block_id, state_of,
};
use engine::native::contracts::fluid::{
    FluidBlockInfo, FluidDirection, FluidKind, FluidState, OCCLUDES_ALL, OCCLUDES_NONE, RawFluid,
};

pub const WATER_SOURCE_BLOCK: u16 = WATER_SOURCE;
pub const WATER_FALLING_BLOCK: u16 = WATER_FALLING;
pub const WATER_LEVEL_7_BLOCK: u16 = WATER_LEVEL_7;
pub const LAVA_SOURCE_BLOCK: u16 = LAVA_SOURCE;
pub const LAVA_FALLING_BLOCK: u16 = LAVA_FALLING;
pub const LAVA_LEVEL_7_BLOCK: u16 = LAVA_LEVEL_7;

const AIR: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: true,
    can_waterlog: false,
    waterlogged_container: false,
    solid_support: false,
    raw_fluid: RawFluid::None,
    occludes_faces: OCCLUDES_NONE,
    lava_catalyst: false,
};

const SOLID: FluidBlockInfo = FluidBlockInfo::SEALED;

const CATALYST_SOLID: FluidBlockInfo = FluidBlockInfo {
    lava_catalyst: true,
    ..FluidBlockInfo::SEALED
};

const WATER_SOURCE_INFO: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: false,
    can_waterlog: false,
    waterlogged_container: false,
    solid_support: false,
    raw_fluid: RawFluid::Source(FluidKind::Water),
    occludes_faces: OCCLUDES_NONE,
    lava_catalyst: false,
};

const LAVA_SOURCE_INFO: FluidBlockInfo = FluidBlockInfo {
    can_hold_fluid: false,
    can_waterlog: false,
    waterlogged_container: false,
    solid_support: false,
    raw_fluid: RawFluid::Source(FluidKind::Lava),
    occludes_faces: OCCLUDES_NONE,
    lava_catalyst: false,
};

const fn flowing(kind: FluidKind, amount: u8) -> FluidBlockInfo {
    FluidBlockInfo {
        can_hold_fluid: true,
        can_waterlog: false,
        waterlogged_container: false,
        solid_support: false,
        raw_fluid: RawFluid::Flowing { kind, amount },
        occludes_faces: OCCLUDES_NONE,
        lava_catalyst: false,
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
            | BlockId::RedstoneTorch
            | BlockId::SoulTorch
            | BlockId::ShortGrass
            | BlockId::SnowLayer
            | BlockId::Fern
            | BlockId::WhiteCarpet
            | BlockId::Fire
            | BlockId::SoulFire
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
                        Some(0) => WATER_SOURCE_INFO,
                        Some(level) => flowing(FluidKind::Water, 8 - level),
                        None => SOLID,
                    }
                } else if matches!(block, BlockId::Lava) {
                    match state.lava_level() {
                        Some(0) => LAVA_SOURCE_INFO,
                        Some(level) => flowing(FluidKind::Lava, 8 - level),
                        None => SOLID,
                    }
                } else if matches!(block, BlockId::SoulSoil | BlockId::BlueIce) {
                    CATALYST_SOLID
                } else if state.is_waterlogged() {
                    FluidBlockInfo {
                        can_hold_fluid: false,
                        can_waterlog: false,
                        waterlogged_container: true,
                        solid_support: true,
                        raw_fluid: RawFluid::Source(FluidKind::Water),
                        occludes_faces: sturdy_full_occlusion_mask(id),
                        lava_catalyst: false,
                    }
                } else if state.can_waterlog() {
                    FluidBlockInfo {
                        can_hold_fluid: false,
                        can_waterlog: true,
                        waterlogged_container: false,
                        solid_support: true,
                        raw_fluid: RawFluid::None,
                        occludes_faces: sturdy_full_occlusion_mask(id),
                        lava_catalyst: false,
                    }
                } else if block.is_bed()
                    || matches!(
                        block,
                        BlockId::Farmland
                            | BlockId::Door
                            | BlockId::OakFenceGate
                            | BlockId::Anvil
                            | BlockId::ChippedAnvil
                            | BlockId::DamagedAnvil
                            | BlockId::EnchantingTable
                            | BlockId::Composter
                    )
                {
                    FluidBlockInfo {
                        can_hold_fluid: false,
                        can_waterlog: false,
                        waterlogged_container: false,
                        solid_support: true,
                        raw_fluid: RawFluid::None,
                        occludes_faces: sturdy_full_occlusion_mask(id),
                        lava_catalyst: false,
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

const fn clamp_flow_amount(amount: u8) -> u16 {
    if amount < 1 {
        1
    } else if amount > 7 {
        7
    } else {
        amount as u16
    }
}

pub const fn fluid_state_to_block(state: FluidState) -> u16 {
    match state {
        FluidState::Empty => AIR_BLOCK,
        FluidState::Source(FluidKind::Water) => WATER_SOURCE_BLOCK,
        FluidState::Falling(FluidKind::Water) => WATER_FALLING_BLOCK,
        FluidState::Flowing {
            kind: FluidKind::Water,
            amount,
        } => WATER_LEVEL_7_BLOCK + 1 - clamp_flow_amount(amount),
        FluidState::Source(FluidKind::Lava) => LAVA_SOURCE_BLOCK,
        FluidState::Falling(FluidKind::Lava) => LAVA_FALLING_BLOCK,
        FluidState::Flowing {
            kind: FluidKind::Lava,
            amount,
        } => LAVA_LEVEL_7_BLOCK + 1 - clamp_flow_amount(amount),
    }
}

/// Returns the fluid tick delay for `kind` in `dimension` relative to `base_water_delay`.
pub const fn fluid_delay_ticks(
    kind: FluidKind,
    dimension: Dimension,
    base_water_delay: u64,
) -> u64 {
    match kind {
        FluidKind::Water => base_water_delay,
        FluidKind::Lava if dimension.facts().fast_lava() => base_water_delay.saturating_mul(2),
        FluidKind::Lava => base_water_delay.saturating_mul(6),
    }
}

/// Resolves `LiquidBlock.shouldSpreadLiquid` reactions for lava against `[Up, North, South, West, East]`.
pub const fn lava_reaction_block(
    lava_block: u16,
    below_block: u16,
    flow_neighbors: [u16; 5],
) -> Option<u16> {
    if !is_lava(lava_block) {
        return None;
    }
    let over_soul_soil = matches!(block_id(below_block), Some(BlockId::SoulSoil));
    let mut i = 0usize;
    while i < flow_neighbors.len() {
        let neighbor = flow_neighbors[i];
        if is_water(neighbor) {
            return Some(if is_lava_source(lava_block) {
                OBSIDIAN
            } else {
                COBBLESTONE
            });
        }
        if over_soul_soil && matches!(block_id(neighbor), Some(BlockId::BlueIce)) {
            return Some(BASALT);
        }
        i += 1;
    }
    None
}

/// Reports whether a block can be ignited by lava random ticks.
pub const fn is_lava_flammable(block: u16) -> bool {
    let Some(state) = state_of(block) else {
        return false;
    };
    if state.is_waterlogged() {
        return false;
    }
    let id = state.block();
    id.is_log()
        || id.is_planks()
        || id.is_leaves()
        || id.is_flower()
        || id.is_wool()
        || id.is_bed()
        || matches!(
            id,
            BlockId::WhiteCarpet
                | BlockId::OakStairs
                | BlockId::OakSlab
                | BlockId::OakFence
                | BlockId::OakFenceGate
                | BlockId::OakTrapdoor
                | BlockId::Workbench
                | BlockId::Chest
                | BlockId::Bookshelf
                | BlockId::Door
                | BlockId::ShortGrass
                | BlockId::Fern
                | BlockId::TallGrass
                | BlockId::LargeFern
        )
}

/// Reports whether `block` halts upward lava fire-spread probes.
pub const fn blocks_lava_fire_spread(block: u16) -> bool {
    !crate::is_empty_collision_block(block)
}

pub fn is_fluid_washable(block: u16) -> bool {
    block != AIR_BLOCK && block_fluid_info(block).is_spread_target()
}

pub fn fluid_own_height(block: u16) -> f32 {
    match block_fluid_info(block).raw_fluid {
        RawFluid::None => 0.0,
        RawFluid::Source(_) => 8.0 / 9.0,
        RawFluid::Flowing { amount, .. } => f32::from(amount) / 9.0,
    }
}

pub fn fluid_height_at(block: u16, above: impl FnOnce() -> Option<u16>) -> f32 {
    let Some(kind) = block_fluid_info(block).fluid_kind() else {
        return 0.0;
    };
    if above().is_some_and(|top| block_fluid_info(top).is_fluid_of(kind)) {
        1.0
    } else {
        fluid_own_height(block)
    }
}

pub fn fluid_camera_height_at(block: u16, above: impl FnOnce() -> Option<u16>) -> f32 {
    let info = block_fluid_info(block);
    let Some(kind) = info.fluid_kind() else {
        return 0.0;
    };
    let above_block = above();
    if info.is_source()
        && above_block.is_some_and(|b| is_face_sturdy(b, SupportFace::Down, SupportType::Full))
    {
        return 1.0;
    }
    if above_block.is_some_and(|top| block_fluid_info(top).is_fluid_of(kind)) {
        1.0
    } else {
        fluid_own_height(block)
    }
}

pub fn blocks_fluid_flow(block: u16) -> bool {
    let info = block_fluid_info(block);
    !info.can_hold_fluid && !info.is_fluid()
}

pub fn is_fluid_solid_wall_face(block: u16) -> bool {
    block_fluid_info(block).occludes_faces == OCCLUDES_ALL
}

pub fn water_cell_info(
    block: u16,
    above_is_water: bool,
) -> engine::native::contracts::physics::FluidCellInfo {
    let info = block_fluid_info(block);
    engine::native::contracts::physics::FluidCellInfo {
        is_water: info.is_water(),
        is_source: info.is_source_of(FluidKind::Water),
        is_falling: block == WATER_FALLING_BLOCK && above_is_water,
        own_height: if info.is_water() {
            fluid_own_height(block)
        } else {
            0.0
        },
        blocks_flow: blocks_fluid_flow(block),
        sturdy_down: is_face_sturdy(block, SupportFace::Down, SupportType::Full),
        solid_wall: is_fluid_solid_wall_face(block),
    }
}

#[cfg(test)]
#[path = "fluid_rules_tests.rs"]
mod tests;
