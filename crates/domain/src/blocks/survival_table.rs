use super::arch_table::arch_facing_ord;
use super::dye::DyeColor;
use super::props::{BedPart, HorizontalFacing, PropertyKey};
use super::state::{BlockProps, BlockState};
use super::survival::Facing6;
use super::types::BlockId;
use super::{
    ANVIL, BARREL, BLOCK_ID_MAX, BOOKSHELF, CAMPFIRE, CHIPPED_ANVIL, COAL_BLOCK, COMPOSTER,
    COPPER_BLOCK, DAMAGED_ANVIL, DIAMOND_BLOCK, ENCHANTING_TABLE, GLOWSTONE, GOLD_BLOCK, LANTERN,
    LAPIS_BLOCK, OAK_SIGN, OAK_WALL_SIGN, ORANGE_BED, ORANGE_WOOL, REDSTONE_BLOCK, SANDSTONE,
};

const SURVIVAL_FACINGS: [HorizontalFacing; 4] = [
    HorizontalFacing::North,
    HorizontalFacing::East,
    HorizontalFacing::South,
    HorizontalFacing::West,
];

const BARREL_FACINGS: [Facing6; 6] = [
    Facing6::North,
    Facing6::South,
    Facing6::West,
    Facing6::East,
    Facing6::Up,
    Facing6::Down,
];

const fn barrel_facing_ord(facing: Facing6) -> u16 {
    match facing {
        Facing6::North => 0,
        Facing6::South => 1,
        Facing6::West => 2,
        Facing6::East => 3,
        Facing6::Up => 4,
        Facing6::Down => 5,
    }
}

pub(super) const fn survival_property_keys(block: BlockId) -> Option<&'static [PropertyKey]> {
    if block.is_bed() {
        return Some(&[PropertyKey::Part, PropertyKey::Facing]);
    }
    match block {
        BlockId::Lantern => Some(&[PropertyKey::Hanging, PropertyKey::Waterlogged]),
        BlockId::Campfire => Some(&[
            PropertyKey::Facing,
            PropertyKey::Lit,
            PropertyKey::SignalFire,
            PropertyKey::Waterlogged,
        ]),
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => {
            Some(&[PropertyKey::Facing])
        }
        BlockId::Barrel => Some(&[PropertyKey::Facing, PropertyKey::Open]),
        BlockId::Composter => Some(&[PropertyKey::Level]),
        BlockId::OakSign => Some(&[PropertyKey::Rotation, PropertyKey::Waterlogged]),
        BlockId::OakWallSign => Some(&[PropertyKey::Facing, PropertyKey::Waterlogged]),
        _ => None,
    }
}

pub(super) const fn survival_state_count(block: BlockId) -> Option<usize> {
    if block.is_bed() {
        return Some(8);
    }
    match block {
        BlockId::Lantern | BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => {
            Some(4)
        }
        BlockId::Campfire | BlockId::OakSign => Some(32),
        BlockId::Barrel => Some(12),
        BlockId::Composter => Some(9),
        BlockId::OakWallSign => Some(8),
        _ => None,
    }
}

pub(super) const fn encode_survival_state(state: BlockState) -> u16 {
    let block = state.block();
    if let Some(color) = DyeColor::from_wool_block(block) {
        return ORANGE_WOOL + (color as u16 - 1);
    }
    if let Some(color) = DyeColor::from_bed_block(block) {
        let (Some(part), Some(facing)) = (state.bed_part(), state.facing()) else {
            unreachable!()
        };
        let part_idx = match part {
            BedPart::Foot => 0u16,
            BedPart::Head => 1u16,
        };
        return ORANGE_BED + (color as u16 - 1) * 8 + part_idx * 4 + facing as u16;
    }
    match block {
        BlockId::Sandstone => SANDSTONE,
        BlockId::CoalBlock => COAL_BLOCK,
        BlockId::CopperBlock => COPPER_BLOCK,
        BlockId::GoldBlock => GOLD_BLOCK,
        BlockId::RedstoneBlock => REDSTONE_BLOCK,
        BlockId::LapisBlock => LAPIS_BLOCK,
        BlockId::DiamondBlock => DIAMOND_BLOCK,
        BlockId::Glowstone => GLOWSTONE,
        BlockId::EnchantingTable => ENCHANTING_TABLE,
        BlockId::Bookshelf => BOOKSHELF,
        BlockId::Lantern => {
            let (Some(hanging), Some(waterlogged)) = (state.hanging(), state.waterlogged()) else {
                unreachable!()
            };
            LANTERN + (hanging as u16) * 2 + waterlogged as u16
        }
        BlockId::Campfire => {
            let (Some(facing), Some(lit), Some(signal), Some(waterlogged)) = (
                state.facing(),
                state.lit(),
                state.signal_fire(),
                state.waterlogged(),
            ) else {
                unreachable!()
            };
            CAMPFIRE
                + arch_facing_ord(facing) * 8
                + ((!lit) as u16) * 4
                + (signal as u16) * 2
                + waterlogged as u16
        }
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => {
            let Some(facing) = state.facing() else {
                unreachable!()
            };
            let base = match block {
                BlockId::Anvil => ANVIL,
                BlockId::ChippedAnvil => CHIPPED_ANVIL,
                BlockId::DamagedAnvil => DAMAGED_ANVIL,
                _ => unreachable!(),
            };
            base + arch_facing_ord(facing)
        }
        BlockId::Barrel => {
            let (Some(facing), Some(open)) = (state.facing6(), state.open()) else {
                unreachable!()
            };
            BARREL + barrel_facing_ord(facing) * 2 + open as u16
        }
        BlockId::Composter => match state.composter_level() {
            Some(level) => COMPOSTER + level as u16,
            None => unreachable!(),
        },
        BlockId::OakSign => {
            let (Some(rot), Some(waterlogged)) = (state.sign_rotation(), state.waterlogged())
            else {
                unreachable!()
            };
            OAK_SIGN + (rot as u16) * 2 + waterlogged as u16
        }
        BlockId::OakWallSign => {
            let (Some(facing), Some(waterlogged)) = (state.facing(), state.waterlogged()) else {
                unreachable!()
            };
            OAK_WALL_SIGN + arch_facing_ord(facing) * 2 + waterlogged as u16
        }
        _ => unreachable!(),
    }
}

pub(super) const fn fill_survival_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
) -> usize {
    const SINGLES: [BlockId; 10] = [
        BlockId::Sandstone,
        BlockId::CoalBlock,
        BlockId::CopperBlock,
        BlockId::GoldBlock,
        BlockId::RedstoneBlock,
        BlockId::LapisBlock,
        BlockId::DiamondBlock,
        BlockId::Glowstone,
        BlockId::EnchantingTable,
        BlockId::Bookshelf,
    ];
    assert!(cursor == SANDSTONE as usize);
    let mut i = 0usize;
    while i < SINGLES.len() {
        table[cursor] = BlockState::default_of(SINGLES[i]);
        cursor += 1;
        i += 1;
    }

    assert!(cursor == LANTERN as usize);
    let mut h = 0usize;
    while h < 2 {
        let mut w = 0usize;
        while w < 2 {
            table[cursor] = BlockState::lantern(h == 1, w == 1);
            cursor += 1;
            w += 1;
        }
        h += 1;
    }

    assert!(cursor == CAMPFIRE as usize);
    let mut fi = 0usize;
    while fi < SURVIVAL_FACINGS.len() {
        let mut li = 0usize;
        while li < 2 {
            let mut si = 0usize;
            while si < 2 {
                let mut wi = 0usize;
                while wi < 2 {
                    table[cursor] =
                        BlockState::campfire(SURVIVAL_FACINGS[fi], li == 0, si == 1, wi == 1);
                    cursor += 1;
                    wi += 1;
                }
                si += 1;
            }
            li += 1;
        }
        fi += 1;
    }

    assert!(cursor == ORANGE_WOOL as usize);
    let mut ci = 0usize;
    while ci < DyeColor::NON_WHITE.len() {
        table[cursor] = BlockState::default_of(DyeColor::NON_WHITE[ci].wool_block());
        cursor += 1;
        ci += 1;
    }

    assert!(cursor == ORANGE_BED as usize);
    let mut ci = 0usize;
    while ci < DyeColor::NON_WHITE.len() {
        let color = DyeColor::NON_WHITE[ci];
        let mut pi = 0usize;
        while pi < BedPart::ALL.len() {
            let mut fi = 0usize;
            while fi < HorizontalFacing::ALL.len() {
                table[cursor] =
                    BlockState::bed_of(color, BedPart::ALL[pi], HorizontalFacing::ALL[fi]);
                cursor += 1;
                fi += 1;
            }
            pi += 1;
        }
        ci += 1;
    }

    const ANVILS: [BlockId; 3] = [BlockId::Anvil, BlockId::ChippedAnvil, BlockId::DamagedAnvil];
    assert!(cursor == ANVIL as usize);
    let mut ai = 0usize;
    while ai < ANVILS.len() {
        let mut fi = 0usize;
        while fi < SURVIVAL_FACINGS.len() {
            table[cursor] = BlockState {
                block: ANVILS[ai],
                props: BlockProps::Anvil(SURVIVAL_FACINGS[fi]),
            };
            cursor += 1;
            fi += 1;
        }
        ai += 1;
    }

    assert!(cursor == BARREL as usize);
    let mut fi = 0usize;
    while fi < BARREL_FACINGS.len() {
        let mut oi = 0usize;
        while oi < 2 {
            table[cursor] = BlockState::barrel(BARREL_FACINGS[fi], oi == 1);
            cursor += 1;
            oi += 1;
        }
        fi += 1;
    }

    assert!(cursor == COMPOSTER as usize);
    let mut level = 0u8;
    while level <= 8 {
        table[cursor] = BlockState {
            block: BlockId::Composter,
            props: BlockProps::Composter(level),
        };
        cursor += 1;
        level += 1;
    }

    assert!(cursor == OAK_SIGN as usize);
    let mut rot = 0u8;
    while rot <= 15 {
        let mut wi = 0usize;
        while wi < 2 {
            table[cursor] = BlockState {
                block: BlockId::OakSign,
                props: BlockProps::OakSign(rot, wi == 1),
            };
            cursor += 1;
            wi += 1;
        }
        rot += 1;
    }

    assert!(cursor == OAK_WALL_SIGN as usize);
    let mut fi = 0usize;
    while fi < SURVIVAL_FACINGS.len() {
        let mut wi = 0usize;
        while wi < 2 {
            table[cursor] = BlockState::oak_wall_sign(SURVIVAL_FACINGS[fi], wi == 1);
            cursor += 1;
            wi += 1;
        }
        fi += 1;
    }

    cursor
}
