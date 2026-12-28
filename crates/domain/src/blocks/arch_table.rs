//! Architectural block state constructors, getters, and compact ID table filling.

use super::arch::{Connect4, SlabType, StairShape, VerticalHalf, WallSide};
use super::props::{HorizontalFacing, PropertyKey};
use super::state::{BlockProps, BlockState};
use super::types::BlockId;
use super::{
    BLOCK_ID_MAX, COBBLESTONE_SLAB, COBBLESTONE_STAIRS, COBBLESTONE_WALL, GLASS_PANE, IRON_BARS,
    LADDER, OAK_FENCE, OAK_FENCE_GATE, OAK_SLAB, OAK_STAIRS, OAK_TRAPDOOR, WHITE_CARPET,
};

const ARCH_FACINGS: [HorizontalFacing; 4] = [
    HorizontalFacing::North,
    HorizontalFacing::East,
    HorizontalFacing::South,
    HorizontalFacing::West,
];

const fn arch_facing_ord(facing: HorizontalFacing) -> u16 {
    match facing {
        HorizontalFacing::North => 0,
        HorizontalFacing::East => 1,
        HorizontalFacing::South => 2,
        HorizontalFacing::West => 3,
    }
}

const fn vertical_half_ord(half: VerticalHalf) -> u16 {
    match half {
        VerticalHalf::Bottom => 0,
        VerticalHalf::Top => 1,
    }
}

const fn stair_shape_ord(shape: StairShape) -> u16 {
    match shape {
        StairShape::Straight => 0,
        StairShape::InnerLeft => 1,
        StairShape::InnerRight => 2,
        StairShape::OuterLeft => 3,
        StairShape::OuterRight => 4,
    }
}

const fn slab_type_ord(slab: SlabType) -> u16 {
    match slab {
        SlabType::Bottom => 0,
        SlabType::Top => 1,
        SlabType::Double => 2,
    }
}

const fn wall_side_ord(side: WallSide) -> u16 {
    match side {
        WallSide::None => 0,
        WallSide::Low => 1,
        WallSide::Tall => 2,
    }
}

pub(super) const fn encode_arch_state(state: BlockState) -> u16 {
    match state.block() {
        BlockId::OakStairs | BlockId::CobblestoneStairs => {
            let base = if matches!(state.block(), BlockId::OakStairs) {
                OAK_STAIRS
            } else {
                COBBLESTONE_STAIRS
            };
            let (Some(facing), Some(half), Some(shape)) =
                (state.facing(), state.vertical_half(), state.stair_shape())
            else {
                unreachable!()
            };
            base + arch_facing_ord(facing) * 10
                + vertical_half_ord(half) * 5
                + stair_shape_ord(shape)
        }
        BlockId::OakSlab | BlockId::CobblestoneSlab => {
            let base = if matches!(state.block(), BlockId::OakSlab) {
                OAK_SLAB
            } else {
                COBBLESTONE_SLAB
            };
            let Some(slab) = state.slab_type() else {
                unreachable!()
            };
            base + slab_type_ord(slab)
        }
        BlockId::OakFence => OAK_FENCE + state.connect4_mask_unchecked() as u16,
        BlockId::OakFenceGate => {
            let (Some(facing), Some(open), Some(in_wall)) =
                (state.facing(), state.open(), state.in_wall())
            else {
                unreachable!()
            };
            OAK_FENCE_GATE + arch_facing_ord(facing) * 4 + (open as u16) * 2 + in_wall as u16
        }
        BlockId::OakTrapdoor => {
            let (Some(facing), Some(half), Some(open)) =
                (state.facing(), state.vertical_half(), state.open())
            else {
                unreachable!()
            };
            OAK_TRAPDOOR + arch_facing_ord(facing) * 4 + vertical_half_ord(half) * 2 + open as u16
        }
        BlockId::Ladder => {
            let Some(facing) = state.facing() else {
                unreachable!()
            };
            LADDER + arch_facing_ord(facing)
        }
        BlockId::CobblestoneWall => {
            let (Some(up), Some([n, e, s, w])) = (state.wall_up(), state.wall_sides()) else {
                unreachable!()
            };
            let up_idx = if up { 0u16 } else { 1u16 };
            let sides = wall_side_ord(n) * 27
                + wall_side_ord(e) * 9
                + wall_side_ord(s) * 3
                + wall_side_ord(w);
            COBBLESTONE_WALL + up_idx * 81 + sides
        }
        BlockId::GlassPane => GLASS_PANE + state.connect4_mask_unchecked() as u16,
        BlockId::IronBars => IRON_BARS + state.connect4_mask_unchecked() as u16,
        BlockId::WhiteCarpet => WHITE_CARPET,
        _ => unreachable!(),
    }
}

pub(super) const fn arch_property_keys(block: BlockId) -> Option<&'static [PropertyKey]> {
    match block {
        BlockId::OakStairs | BlockId::CobblestoneStairs => Some(&[
            PropertyKey::Facing,
            PropertyKey::VerticalHalf,
            PropertyKey::StairShape,
        ]),
        BlockId::OakSlab | BlockId::CobblestoneSlab => Some(&[PropertyKey::SlabType]),
        BlockId::OakFence | BlockId::GlassPane | BlockId::IronBars => Some(&[
            PropertyKey::North,
            PropertyKey::East,
            PropertyKey::South,
            PropertyKey::West,
        ]),
        BlockId::OakFenceGate => {
            Some(&[PropertyKey::Facing, PropertyKey::Open, PropertyKey::InWall])
        }
        BlockId::OakTrapdoor => Some(&[
            PropertyKey::Facing,
            PropertyKey::VerticalHalf,
            PropertyKey::Open,
        ]),
        BlockId::Ladder => Some(&[PropertyKey::Facing]),
        BlockId::CobblestoneWall => Some(&[
            PropertyKey::Up,
            PropertyKey::North,
            PropertyKey::East,
            PropertyKey::South,
            PropertyKey::West,
        ]),
        _ => None,
    }
}

pub(super) const fn arch_state_count(block: BlockId) -> Option<usize> {
    match block {
        BlockId::OakStairs | BlockId::CobblestoneStairs => Some(40),
        BlockId::OakSlab | BlockId::CobblestoneSlab => Some(3),
        BlockId::OakFence
        | BlockId::OakFenceGate
        | BlockId::OakTrapdoor
        | BlockId::GlassPane
        | BlockId::IronBars => Some(16),
        BlockId::Ladder => Some(4),
        BlockId::CobblestoneWall => Some(162),
        BlockId::WhiteCarpet => Some(1),
        _ => None,
    }
}

const fn fill_stairs(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
    block: BlockId,
) -> usize {
    let mut fi = 0usize;
    while fi < ARCH_FACINGS.len() {
        let mut hi = 0usize;
        while hi < VerticalHalf::ALL.len() {
            let mut si = 0usize;
            while si < StairShape::ALL.len() {
                table[cursor] = BlockState {
                    block,
                    props: BlockProps::Stairs(
                        ARCH_FACINGS[fi],
                        VerticalHalf::ALL[hi],
                        StairShape::ALL[si],
                    ),
                };
                cursor += 1;
                si += 1;
            }
            hi += 1;
        }
        fi += 1;
    }
    cursor
}

const fn fill_slabs(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
    block: BlockId,
) -> usize {
    let mut si = 0usize;
    while si < SlabType::ALL.len() {
        table[cursor] = BlockState {
            block,
            props: BlockProps::Slab(SlabType::ALL[si]),
        };
        cursor += 1;
        si += 1;
    }
    cursor
}

const fn fill_connect4(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
    block: BlockId,
) -> usize {
    let mut mask = 0u8;
    while mask < 16 {
        table[cursor] = BlockState {
            block,
            props: BlockProps::Connect4(Connect4(mask)),
        };
        cursor += 1;
        mask += 1;
    }
    cursor
}

pub(super) const fn fill_arch_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
) -> usize {
    assert!(cursor == OAK_STAIRS as usize);
    cursor = fill_stairs(table, cursor, BlockId::OakStairs);
    assert!(cursor == COBBLESTONE_STAIRS as usize);
    cursor = fill_stairs(table, cursor, BlockId::CobblestoneStairs);

    assert!(cursor == OAK_SLAB as usize);
    cursor = fill_slabs(table, cursor, BlockId::OakSlab);
    assert!(cursor == COBBLESTONE_SLAB as usize);
    cursor = fill_slabs(table, cursor, BlockId::CobblestoneSlab);

    assert!(cursor == OAK_FENCE as usize);
    cursor = fill_connect4(table, cursor, BlockId::OakFence);

    assert!(cursor == OAK_FENCE_GATE as usize);
    let mut fi = 0usize;
    while fi < ARCH_FACINGS.len() {
        let mut oi = 0usize;
        while oi < 2 {
            let mut wi = 0usize;
            while wi < 2 {
                table[cursor] = BlockState::fence_gate(ARCH_FACINGS[fi], oi == 1, wi == 1);
                cursor += 1;
                wi += 1;
            }
            oi += 1;
        }
        fi += 1;
    }

    assert!(cursor == OAK_TRAPDOOR as usize);
    let mut fi = 0usize;
    while fi < ARCH_FACINGS.len() {
        let mut hi = 0usize;
        while hi < VerticalHalf::ALL.len() {
            let mut oi = 0usize;
            while oi < 2 {
                table[cursor] =
                    BlockState::trapdoor(ARCH_FACINGS[fi], VerticalHalf::ALL[hi], oi == 1);
                cursor += 1;
                oi += 1;
            }
            hi += 1;
        }
        fi += 1;
    }

    assert!(cursor == LADDER as usize);
    let mut fi = 0usize;
    while fi < ARCH_FACINGS.len() {
        table[cursor] = BlockState::ladder(ARCH_FACINGS[fi]);
        cursor += 1;
        fi += 1;
    }

    assert!(cursor == COBBLESTONE_WALL as usize);
    let mut ui = 0usize;
    while ui < 2 {
        let up = ui == 0;
        let mut n = 0usize;
        while n < 3 {
            let mut e = 0usize;
            while e < 3 {
                let mut s = 0usize;
                while s < 3 {
                    let mut w = 0usize;
                    while w < 3 {
                        table[cursor] = BlockState::wall(
                            up,
                            WallSide::ALL[n],
                            WallSide::ALL[e],
                            WallSide::ALL[s],
                            WallSide::ALL[w],
                        );
                        cursor += 1;
                        w += 1;
                    }
                    s += 1;
                }
                e += 1;
            }
            n += 1;
        }
        ui += 1;
    }

    assert!(cursor == GLASS_PANE as usize);
    cursor = fill_connect4(table, cursor, BlockId::GlassPane);
    assert!(cursor == IRON_BARS as usize);
    cursor = fill_connect4(table, cursor, BlockId::IronBars);
    assert!(cursor == WHITE_CARPET as usize);
    table[cursor] = BlockState::default_of(BlockId::WhiteCarpet);
    cursor + 1
}

impl BlockState {
    pub const fn stairs(
        block: BlockId,
        facing: HorizontalFacing,
        half: VerticalHalf,
        shape: StairShape,
    ) -> Option<Self> {
        if !block.is_stairs() {
            return None;
        }
        Some(Self {
            block,
            props: BlockProps::Stairs(facing, half, shape),
        })
    }

    pub const fn slab(block: BlockId, slab_type: SlabType) -> Option<Self> {
        if !block.is_slab() {
            return None;
        }
        Some(Self {
            block,
            props: BlockProps::Slab(slab_type),
        })
    }

    pub const fn fence(connections: Connect4) -> Self {
        Self {
            block: BlockId::OakFence,
            props: BlockProps::Connect4(connections),
        }
    }

    pub const fn fence_gate(facing: HorizontalFacing, open: bool, in_wall: bool) -> Self {
        Self {
            block: BlockId::OakFenceGate,
            props: BlockProps::FenceGate(facing, open, in_wall),
        }
    }

    pub const fn trapdoor(facing: HorizontalFacing, half: VerticalHalf, open: bool) -> Self {
        Self {
            block: BlockId::OakTrapdoor,
            props: BlockProps::Trapdoor(facing, half, open),
        }
    }

    pub const fn ladder(facing: HorizontalFacing) -> Self {
        Self {
            block: BlockId::Ladder,
            props: BlockProps::Ladder(facing),
        }
    }

    pub const fn wall(
        up: bool,
        north: WallSide,
        east: WallSide,
        south: WallSide,
        west: WallSide,
    ) -> Self {
        Self {
            block: BlockId::CobblestoneWall,
            props: BlockProps::Wall(up, north, east, south, west),
        }
    }

    pub const fn glass_pane(connections: Connect4) -> Self {
        Self {
            block: BlockId::GlassPane,
            props: BlockProps::Connect4(connections),
        }
    }

    pub const fn iron_bars(connections: Connect4) -> Self {
        Self {
            block: BlockId::IronBars,
            props: BlockProps::Connect4(connections),
        }
    }

    pub const fn vertical_half(self) -> Option<VerticalHalf> {
        match self.props {
            BlockProps::Stairs(_, half, _) | BlockProps::Trapdoor(_, half, _) => Some(half),
            _ => None,
        }
    }

    pub const fn stair_shape(self) -> Option<StairShape> {
        match self.props {
            BlockProps::Stairs(_, _, shape) => Some(shape),
            _ => None,
        }
    }

    pub const fn slab_type(self) -> Option<SlabType> {
        match self.props {
            BlockProps::Slab(slab) => Some(slab),
            _ => None,
        }
    }

    pub const fn connect4(self) -> Option<Connect4> {
        match self.props {
            BlockProps::Connect4(mask) => Some(mask),
            _ => None,
        }
    }

    const fn connect4_mask_unchecked(self) -> u8 {
        match self.props {
            BlockProps::Connect4(mask) => mask.mask(),
            _ => unreachable!(),
        }
    }

    pub const fn in_wall(self) -> Option<bool> {
        match self.props {
            BlockProps::FenceGate(_, _, in_wall) => Some(in_wall),
            _ => None,
        }
    }

    pub const fn wall_up(self) -> Option<bool> {
        match self.props {
            BlockProps::Wall(up, _, _, _, _) => Some(up),
            _ => None,
        }
    }

    pub const fn wall_sides(self) -> Option<[WallSide; 4]> {
        match self.props {
            BlockProps::Wall(_, n, e, s, w) => Some([n, e, s, w]),
            _ => None,
        }
    }

    pub const fn wall_side(self, dir: HorizontalFacing) -> Option<WallSide> {
        match self.wall_sides() {
            Some([n, e, s, w]) => Some(match dir {
                HorizontalFacing::North => n,
                HorizontalFacing::East => e,
                HorizontalFacing::South => s,
                HorizontalFacing::West => w,
            }),
            None => None,
        }
    }
}
