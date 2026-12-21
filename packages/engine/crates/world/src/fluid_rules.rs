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
}
