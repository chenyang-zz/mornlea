use domain::blocks::{
    AIR as AIR_BLOCK, BLOCK_ID_MAX, BlockId, WATER_FALLING, WATER_LEVEL_7, WATER_SOURCE, state_of,
};
use engine::native::contracts::fluid::{FluidBlockInfo, RawWater, WallOcclusion, WaterState};

pub const WATER_SOURCE_BLOCK: u16 = WATER_SOURCE;
pub const WATER_FALLING_BLOCK: u16 = WATER_FALLING;
pub const WATER_LEVEL_7_BLOCK: u16 = WATER_LEVEL_7;

const AIR: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: true,
    solid_support: false,
    raw_water: RawWater::None,
    occludes_wall: WallOcclusion::Empty,
};

const SOLID: FluidBlockInfo = FluidBlockInfo::SEALED;

const PARTIAL_SOLID: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: false,
    solid_support: true,
    raw_water: RawWater::None,
    occludes_wall: WallOcclusion::Partial,
};

const SOURCE: FluidBlockInfo = FluidBlockInfo {
    can_hold_water: false,
    solid_support: false,
    raw_water: RawWater::Source,
    occludes_wall: WallOcclusion::Empty,
};

const fn flowing(amount: u8) -> FluidBlockInfo {
    FluidBlockInfo {
        can_hold_water: true,
        solid_support: false,
        raw_water: RawWater::Flowing(amount),
        occludes_wall: WallOcclusion::Empty,
    }
}

const FLUID_BLOCK_TABLE: [FluidBlockInfo; BLOCK_ID_MAX as usize] = {
    let mut table = [SOLID; BLOCK_ID_MAX as usize];
    let mut id = 0u16;
    while id < BLOCK_ID_MAX {
        table[id as usize] = match state_of(id) {
            Some(state) => {
                let block = state.block();
                if matches!(
                    block,
                    BlockId::Air
                        | BlockId::Wheat
                        | BlockId::Potato
                        | BlockId::Carrot
                        | BlockId::Torch
                        | BlockId::ShortGrass
                        | BlockId::SnowLayer
                        | BlockId::Fern
                ) || block.is_sapling()
                    || block.is_flower()
                    || block.is_mushroom()
                    || block.is_double_plant()
                {
                    AIR
                } else {
                    match block {
                        BlockId::Water => match state.water_level() {
                            Some(0) => SOURCE,
                            Some(level) => flowing(8 - level),
                            None => SOLID,
                        },
                        BlockId::WhiteCarpet => AIR,
                        BlockId::Farmland
                        | BlockId::Door
                        | BlockId::Bed
                        | BlockId::OakStairs
                        | BlockId::CobblestoneStairs
                        | BlockId::OakFence
                        | BlockId::OakFenceGate
                        | BlockId::OakTrapdoor
                        | BlockId::Ladder
                        | BlockId::CobblestoneWall
                        | BlockId::GlassPane
                        | BlockId::IronBars => PARTIAL_SOLID,
                        BlockId::OakSlab | BlockId::CobblestoneSlab => match state.slab_type() {
                            Some(domain::blocks::SlabType::Double) => SOLID,
                            _ => PARTIAL_SOLID,
                        },
                        _ => SOLID,
                    }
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
    if info.is_source() && above_block.is_some_and(is_fluid_solid_wall_face) {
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
    block_fluid_info(block) == FluidBlockInfo::SEALED
}

pub fn fluid_cell_info(
    block: u16,
    above_is_water: bool,
) -> engine::native::contracts::physics::FluidCellInfo {
    let info = block_fluid_info(block);
    let solid_wall = info == FluidBlockInfo::SEALED;
    engine::native::contracts::physics::FluidCellInfo {
        is_water: info.is_water(),
        is_source: info.is_source(),
        is_falling: block == WATER_FALLING_BLOCK && above_is_water,
        own_height: fluid_own_height(block),
        blocks_flow: !info.can_hold_water && !info.is_water(),
        sturdy_down: solid_wall,
        solid_wall,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_covers_all_registered_blocks_and_horizon_rules() {
        use domain::blocks::{
            BIRCH_LOG, BROWN_MUSHROOM, CACTUS, DANDELION, FERN, JUNGLE_LEAVES, LARGE_FERN_LOWER,
            LARGE_FERN_UPPER, LAVA_SOURCE, MELON, PUMPKIN, RED_MUSHROOM, SPRUCE_PLANKS,
            SPRUCE_SAPLING, SUGAR_CANE, TALL_GRASS_LOWER, TALL_GRASS_UPPER,
        };

        for id in 0..=BLOCK_ID_MAX {
            let info = block_fluid_info(id);
            match state_of(id) {
                Some(state) => match state.block() {
                    BlockId::Air => assert!(info.is_spread_target() && !info.solid_support),
                    BlockId::Water if state.water_level() == Some(0) => {
                        assert!(
                            info.is_source() && !info.can_hold_water && !info.is_spread_target()
                        );
                        assert!(info.supports_infinite_water());
                    }
                    BlockId::Water => {
                        let expected = 8 - state.water_level().expect("water level");
                        assert_eq!(info.raw_water, RawWater::Flowing(expected));
                        assert!(info.is_water() && info.can_hold_water && !info.is_source());
                    }
                    BlockId::Farmland
                    | BlockId::Door
                    | BlockId::Bed
                    | BlockId::OakStairs
                    | BlockId::CobblestoneStairs
                    | BlockId::OakFence
                    | BlockId::OakFenceGate
                    | BlockId::OakTrapdoor
                    | BlockId::Ladder
                    | BlockId::CobblestoneWall
                    | BlockId::GlassPane
                    | BlockId::IronBars => {
                        assert!(!info.can_hold_water && info.solid_support);
                        assert_eq!(info.occludes_wall, WallOcclusion::Partial);
                    }
                    BlockId::OakSlab | BlockId::CobblestoneSlab
                        if state.slab_type() != Some(domain::blocks::SlabType::Double) =>
                    {
                        assert!(!info.can_hold_water && info.solid_support);
                        assert_eq!(info.occludes_wall, WallOcclusion::Partial);
                    }
                    block
                        if matches!(
                            block,
                            BlockId::Wheat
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
                            || block.is_double_plant() =>
                    {
                        assert!(info.is_spread_target(), "washable {id}");
                        assert!(is_fluid_washable_non_water(id), "washable {id}");
                        assert_eq!(info.occludes_wall, WallOcclusion::Empty, "washable {id}");
                    }
                    _ => {
                        assert_eq!(info, FluidBlockInfo::SEALED, "block {id}");
                        assert!(!is_fluid_washable_non_water(id));
                    }
                },
                None => {
                    assert_eq!(info, FluidBlockInfo::SEALED, "unregistered {id}");
                    assert!(!is_fluid_washable_non_water(id));
                }
            }
        }
        for washable in [
            SPRUCE_SAPLING,
            DANDELION,
            FERN,
            TALL_GRASS_LOWER,
            TALL_GRASS_UPPER,
            LARGE_FERN_LOWER,
            LARGE_FERN_UPPER,
            BROWN_MUSHROOM,
            RED_MUSHROOM,
        ] {
            assert!(is_fluid_washable_non_water(washable));
        }
        for sealed in [
            SUGAR_CANE,
            CACTUS,
            PUMPKIN,
            MELON,
            BIRCH_LOG,
            SPRUCE_PLANKS,
            JUNGLE_LEAVES,
            LAVA_SOURCE,
        ] {
            assert_eq!(block_fluid_info(sealed), FluidBlockInfo::SEALED);
            assert!(!is_fluid_washable_non_water(sealed));
        }
        assert!(!is_fluid_washable_non_water(0));
        assert!(!is_fluid_washable_non_water(27));
        assert!(!is_fluid_washable_non_water(28));
    }

    #[test]
    fn water_state_round_trips_to_block_ids() {
        assert_eq!(water_state_to_block(WaterState::Empty), 0);
        assert_eq!(water_state_to_block(WaterState::Source), 27);
        assert_eq!(water_state_to_block(WaterState::Falling), 28);
        for amount in 1..=7u8 {
            let block = water_state_to_block(WaterState::Flowing { amount });
            assert_eq!(block_fluid_info(block).raw_water, RawWater::Flowing(amount));
        }
    }

    #[test]
    fn flow_and_height_helpers_cover_all_registered_blocks() {
        let called = std::cell::Cell::new(false);
        for id in 0..=BLOCK_ID_MAX {
            called.set(false);
            let h = fluid_height_at(id, || {
                called.set(true);
                Some(0)
            });
            match state_of(id) {
                Some(state) if state.block() == BlockId::Water => {
                    let level = state.water_level().expect("water level");
                    assert!(called.get());
                    if level == 0 {
                        assert_eq!(fluid_own_height(id), 8.0 / 9.0);
                        assert_eq!(h, 8.0 / 9.0);
                        assert_eq!(fluid_height_at(id, || Some(28)), 1.0);
                        assert_eq!(fluid_camera_height_at(id, || Some(2)), 1.0);
                        assert_eq!(fluid_camera_height_at(id, || Some(0)), 8.0 / 9.0);
                    } else {
                        let expected = f32::from(8 - level) / 9.0;
                        assert_eq!(fluid_own_height(id), expected);
                        assert_eq!(h, expected);
                        assert_eq!(fluid_height_at(id, || Some(27)), 1.0);
                        assert_eq!(fluid_camera_height_at(id, || Some(2)), expected);
                    }
                    assert!(!blocks_fluid_flow(id));
                    assert!(!is_fluid_solid_wall_face(id));
                }
                Some(state)
                    if matches!(
                        state.block(),
                        BlockId::Air
                            | BlockId::Wheat
                            | BlockId::Potato
                            | BlockId::Carrot
                            | BlockId::Torch
                            | BlockId::ShortGrass
                            | BlockId::SnowLayer
                            | BlockId::Fern
                            | BlockId::WhiteCarpet
                    ) || state.block().is_sapling()
                        || state.block().is_flower()
                        || state.block().is_mushroom()
                        || state.block().is_double_plant() =>
                {
                    assert!(!called.get());
                    assert_eq!(fluid_own_height(id), 0.0);
                    assert_eq!(h, 0.0);
                    assert!(!blocks_fluid_flow(id));
                    assert!(!is_fluid_solid_wall_face(id));
                }
                Some(state)
                    if matches!(
                        state.block(),
                        BlockId::Farmland | BlockId::Door | BlockId::Bed
                    ) || crate::arch_shapes::is_non_full_arch_block(id) =>
                {
                    assert!(!called.get());
                    assert_eq!(fluid_own_height(id), 0.0);
                    assert_eq!(h, 0.0);
                    assert!(blocks_fluid_flow(id));
                    assert!(!is_fluid_solid_wall_face(id));
                }
                _ => {
                    assert!(!called.get());
                    assert_eq!(fluid_own_height(id), 0.0);
                    assert_eq!(h, 0.0);
                    assert!(blocks_fluid_flow(id));
                    assert!(is_fluid_solid_wall_face(id));
                }
            }
        }
    }
}
