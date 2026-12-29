use super::arch_table::{ARCH_FACINGS, arch_facing_ord};
use super::props::{DripstoneThickness, HorizontalFacing, PropertyKey, VerticalDirection};
use super::state::{BlockProps, BlockState};
use super::types::BlockId;
use super::{
    ANVIL, BLOCK_ID_MAX, CHIPPED_ANVIL, DAMAGED_ANVIL, DRAGON_EGG, POINTED_DRIPSTONE,
    POINTED_DRIPSTONE_WATERLOGGED_END, POINTED_DRIPSTONE_WATERLOGGED_FIRST, RED_SAND,
    WHITE_CONCRETE, WHITE_CONCRETE_POWDER,
};

impl BlockId {
    pub const fn is_anvil(self) -> bool {
        matches!(self, Self::Anvil | Self::ChippedAnvil | Self::DamagedAnvil)
    }

    pub const fn anvil_wear_next(self) -> Option<Self> {
        match self {
            Self::Anvil => Some(Self::ChippedAnvil),
            Self::ChippedAnvil => Some(Self::DamagedAnvil),
            _ => None,
        }
    }

    pub const fn concrete_solid_pair(self) -> Option<Self> {
        match self {
            Self::WhiteConcretePowder => Some(Self::WhiteConcrete),
            _ => None,
        }
    }
}

impl BlockState {
    pub const fn anvil(block: BlockId, facing: HorizontalFacing) -> Option<Self> {
        if !block.is_anvil() {
            return None;
        }
        Some(Self {
            block,
            props: BlockProps::Anvil(facing),
        })
    }

    pub const fn pointed_dripstone(
        direction: VerticalDirection,
        thickness: DripstoneThickness,
        waterlogged: bool,
    ) -> Self {
        Self {
            block: BlockId::PointedDripstone,
            props: BlockProps::PointedDripstone(direction, thickness, waterlogged),
        }
    }

    pub const fn vertical_direction(self) -> Option<VerticalDirection> {
        match self.props {
            BlockProps::PointedDripstone(direction, _, _) => Some(direction),
            _ => None,
        }
    }

    pub const fn dripstone_thickness(self) -> Option<DripstoneThickness> {
        match self.props {
            BlockProps::PointedDripstone(_, thickness, _) => Some(thickness),
            _ => None,
        }
    }

    pub const fn with_vertical_direction(self, direction: VerticalDirection) -> Option<Self> {
        match self.props {
            BlockProps::PointedDripstone(_, thickness, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::PointedDripstone(direction, thickness, waterlogged),
            }),
            _ => None,
        }
    }

    pub const fn with_dripstone_thickness(self, thickness: DripstoneThickness) -> Option<Self> {
        match self.props {
            BlockProps::PointedDripstone(direction, _, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::PointedDripstone(direction, thickness, waterlogged),
            }),
            _ => None,
        }
    }
}

pub(super) const fn gravity_property_keys(block: BlockId) -> Option<&'static [PropertyKey]> {
    match block {
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => {
            Some(&[PropertyKey::Facing])
        }
        BlockId::PointedDripstone => Some(&[
            PropertyKey::VerticalDirection,
            PropertyKey::Thickness,
            PropertyKey::Waterlogged,
        ]),
        _ => None,
    }
}

pub(super) const fn gravity_state_count(block: BlockId) -> Option<usize> {
    match block {
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => Some(4),
        BlockId::PointedDripstone => Some(20),
        _ => None,
    }
}

pub(super) const fn pointed_dripstone_offset(state: BlockState) -> u16 {
    let (Some(direction), Some(thickness)) =
        (state.vertical_direction(), state.dripstone_thickness())
    else {
        unreachable!()
    };
    (direction as u16) * 5 + (thickness as u16)
}

pub(super) const fn encode_gravity_state(state: BlockState) -> u16 {
    match state.block() {
        BlockId::RedSand => RED_SAND,
        BlockId::WhiteConcretePowder => WHITE_CONCRETE_POWDER,
        BlockId::WhiteConcrete => WHITE_CONCRETE,
        BlockId::Anvil => match state.facing() {
            Some(facing) => ANVIL + arch_facing_ord(facing),
            None => unreachable!(),
        },
        BlockId::ChippedAnvil => match state.facing() {
            Some(facing) => CHIPPED_ANVIL + arch_facing_ord(facing),
            None => unreachable!(),
        },
        BlockId::DamagedAnvil => match state.facing() {
            Some(facing) => DAMAGED_ANVIL + arch_facing_ord(facing),
            None => unreachable!(),
        },
        BlockId::DragonEgg => DRAGON_EGG,
        BlockId::PointedDripstone => POINTED_DRIPSTONE + pointed_dripstone_offset(state),
        _ => unreachable!(),
    }
}

const fn fill_anvil_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
    block: BlockId,
) -> usize {
    let mut fi = 0usize;
    while fi < ARCH_FACINGS.len() {
        table[cursor] = BlockState {
            block,
            props: BlockProps::Anvil(ARCH_FACINGS[fi]),
        };
        cursor += 1;
        fi += 1;
    }
    cursor
}

const fn fill_dripstone_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
    waterlogged: bool,
) -> usize {
    let mut di = 0usize;
    while di < VerticalDirection::ALL.len() {
        let mut ti = 0usize;
        while ti < DripstoneThickness::ALL.len() {
            table[cursor] = BlockState::pointed_dripstone(
                VerticalDirection::ALL[di],
                DripstoneThickness::ALL[ti],
                waterlogged,
            );
            cursor += 1;
            ti += 1;
        }
        di += 1;
    }
    cursor
}

pub(super) const fn fill_gravity_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
) -> usize {
    assert!(cursor == RED_SAND as usize);
    table[cursor] = BlockState::default_of(BlockId::RedSand);
    cursor += 1;

    assert!(cursor == WHITE_CONCRETE_POWDER as usize);
    table[cursor] = BlockState::default_of(BlockId::WhiteConcretePowder);
    cursor += 1;

    assert!(cursor == WHITE_CONCRETE as usize);
    table[cursor] = BlockState::default_of(BlockId::WhiteConcrete);
    cursor += 1;

    assert!(cursor == ANVIL as usize);
    cursor = fill_anvil_states(table, cursor, BlockId::Anvil);
    assert!(cursor == CHIPPED_ANVIL as usize);
    cursor = fill_anvil_states(table, cursor, BlockId::ChippedAnvil);
    assert!(cursor == DAMAGED_ANVIL as usize);
    cursor = fill_anvil_states(table, cursor, BlockId::DamagedAnvil);

    assert!(cursor == DRAGON_EGG as usize);
    table[cursor] = BlockState::default_of(BlockId::DragonEgg);
    cursor += 1;

    assert!(cursor == POINTED_DRIPSTONE as usize);
    cursor = fill_dripstone_states(table, cursor, false);
    assert!(cursor == POINTED_DRIPSTONE_WATERLOGGED_FIRST as usize);
    cursor = fill_dripstone_states(table, cursor, true);
    assert!(cursor == POINTED_DRIPSTONE_WATERLOGGED_END as usize);
    cursor
}
