use engine::native::contracts::fluid::{FluidBlockInfo, RawWater, WallOcclusion, WaterState};

pub const WATER_SOURCE_BLOCK: u16 = 27;
pub const WATER_FALLING_BLOCK: u16 = 28;
pub const WATER_LEVEL_7_BLOCK: u16 = 34;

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

const FLUID_BLOCK_TABLE: [FluidBlockInfo; 90] = {
    let mut table = [SOLID; 90];
    table[0] = AIR;
    table[27] = SOURCE;
    table[28] = flowing(7);
    table[29] = flowing(6);
    table[30] = flowing(5);
    table[31] = flowing(4);
    table[32] = flowing(3);
    table[33] = flowing(2);
    table[34] = flowing(1);
    table[35] = PARTIAL_SOLID;
    table[36] = PARTIAL_SOLID;
    let mut id = 37;
    while id <= 44 {
        table[id] = AIR;
        id += 1;
    }
    let mut id = 46;
    while id <= 61 {
        table[id] = AIR;
        id += 1;
    }
    let mut id = 62;
    while id <= 70 {
        table[id] = PARTIAL_SOLID;
        id += 1;
    }
    let mut id = 71;
    while id <= 75 {
        table[id] = AIR;
        id += 1;
    }
    let mut id = 76;
    while id <= 83 {
        table[id] = PARTIAL_SOLID;
        id += 1;
    }
    table[84] = AIR;
    let mut id = 85;
    while id <= 89 {
        table[id] = AIR;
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
        WaterState::Empty => 0,
        WaterState::Source => WATER_SOURCE_BLOCK,
        WaterState::Falling => WATER_FALLING_BLOCK,
        WaterState::Flowing { amount } => 35 - u16::from(amount.clamp(1, 7)),
    }
}

pub fn is_fluid_washable_non_water(block: u16) -> bool {
    block != 0 && block_fluid_info(block).is_spread_target()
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
        for id in 0..=90u16 {
            let info = block_fluid_info(id);
            match id {
                0 => assert!(info.is_spread_target() && !info.solid_support),
                27 => {
                    assert!(info.is_source() && !info.can_hold_water && !info.is_spread_target());
                    assert!(info.supports_infinite_water());
                }
                28..=34 => {
                    let expected = (35 - id) as u8;
                    assert_eq!(info.raw_water, RawWater::Flowing(expected));
                    assert!(info.is_water() && info.can_hold_water && !info.is_source());
                }
                35..=36 | 62..=70 | 76..=83 => {
                    assert!(!info.can_hold_water && info.solid_support);
                    assert_eq!(info.occludes_wall, WallOcclusion::Partial);
                }
                37..=44 | 46..=61 | 71..=75 | 84..=89 => {
                    assert!(info.is_spread_target());
                    assert!(is_fluid_washable_non_water(id));
                    assert_eq!(info.occludes_wall, WallOcclusion::Empty);
                }
                _ => {
                    assert_eq!(info, FluidBlockInfo::SEALED, "block {id}");
                    assert!(!is_fluid_washable_non_water(id));
                }
            }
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
        for id in 0..90u16 {
            called.set(false);
            let h = fluid_height_at(id, || {
                called.set(true);
                Some(0)
            });
            match id {
                27 => {
                    assert!(called.get());
                    assert_eq!(fluid_own_height(id), 8.0 / 9.0);
                    assert_eq!(h, 8.0 / 9.0);
                    assert_eq!(fluid_height_at(id, || Some(28)), 1.0);
                    assert_eq!(fluid_camera_height_at(id, || Some(2)), 1.0);
                    assert_eq!(fluid_camera_height_at(id, || Some(0)), 8.0 / 9.0);
                    assert!(!blocks_fluid_flow(id));
                    assert!(!is_fluid_solid_wall_face(id));
                }
                28..=34 => {
                    assert!(called.get());
                    let expected = f32::from((35 - id) as u8) / 9.0;
                    assert_eq!(fluid_own_height(id), expected);
                    assert_eq!(h, expected);
                    assert_eq!(fluid_height_at(id, || Some(27)), 1.0);
                    assert_eq!(fluid_camera_height_at(id, || Some(2)), expected);
                    assert!(!blocks_fluid_flow(id));
                    assert!(!is_fluid_solid_wall_face(id));
                }
                0 | 37..=44 | 46..=61 | 71..=75 | 84..=89 => {
                    assert!(!called.get());
                    assert_eq!(fluid_own_height(id), 0.0);
                    assert_eq!(h, 0.0);
                    assert!(!blocks_fluid_flow(id));
                    assert!(!is_fluid_solid_wall_face(id));
                }
                35..=36 | 62..=70 | 76..=83 => {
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
