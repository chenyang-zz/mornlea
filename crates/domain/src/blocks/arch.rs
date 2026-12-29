use super::props::HorizontalFacing;
use super::state::{BlockProps, BlockState};
use super::types::BlockId;

impl BlockId {
    pub const fn is_arch_block(self) -> bool {
        matches!(
            self,
            Self::OakStairs
                | Self::CobblestoneStairs
                | Self::OakSlab
                | Self::CobblestoneSlab
                | Self::OakFence
                | Self::OakFenceGate
                | Self::OakTrapdoor
                | Self::Ladder
                | Self::CobblestoneWall
                | Self::GlassPane
                | Self::IronBars
                | Self::WhiteCarpet
        )
    }

    pub const fn is_stairs(self) -> bool {
        matches!(self, Self::OakStairs | Self::CobblestoneStairs)
    }

    pub const fn is_slab(self) -> bool {
        matches!(self, Self::OakSlab | Self::CobblestoneSlab)
    }

    pub const fn is_pane_or_bars(self) -> bool {
        matches!(self, Self::GlassPane | Self::IronBars)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum VerticalHalf {
    Bottom,
    Top,
}

impl VerticalHalf {
    pub const ALL: [Self; 2] = [Self::Bottom, Self::Top];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Bottom => Self::Top,
            Self::Top => Self::Bottom,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Top => "top",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "bottom" => Some(Self::Bottom),
            "top" => Some(Self::Top),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum StairShape {
    Straight,
    InnerLeft,
    InnerRight,
    OuterLeft,
    OuterRight,
}

impl StairShape {
    pub const ALL: [Self; 5] = [
        Self::Straight,
        Self::InnerLeft,
        Self::InnerRight,
        Self::OuterLeft,
        Self::OuterRight,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Straight => "straight",
            Self::InnerLeft => "inner_left",
            Self::InnerRight => "inner_right",
            Self::OuterLeft => "outer_left",
            Self::OuterRight => "outer_right",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "straight" => Some(Self::Straight),
            "inner_left" => Some(Self::InnerLeft),
            "inner_right" => Some(Self::InnerRight),
            "outer_left" => Some(Self::OuterLeft),
            "outer_right" => Some(Self::OuterRight),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum SlabType {
    Bottom,
    Top,
    Double,
}

impl SlabType {
    pub const ALL: [Self; 3] = [Self::Bottom, Self::Top, Self::Double];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Top => "top",
            Self::Double => "double",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "bottom" => Some(Self::Bottom),
            "top" => Some(Self::Top),
            "double" => Some(Self::Double),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum WallSide {
    None,
    Low,
    Tall,
}

impl WallSide {
    pub const ALL: [Self; 3] = [Self::None, Self::Low, Self::Tall];

    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Low => "low",
            Self::Tall => "tall",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "none" => Some(Self::None),
            "low" => Some(Self::Low),
            "tall" => Some(Self::Tall),
            _ => None,
        }
    }
}

/// Four-bit horizontal connection mask (`bit0=N, bit1=E, bit2=S, bit3=W`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Connect4(pub(super) u8);

impl Connect4 {
    pub const NONE: Self = Self(0);
    pub const NORTH: u8 = 1 << 0;
    pub const EAST: u8 = 1 << 1;
    pub const SOUTH: u8 = 1 << 2;
    pub const WEST: u8 = 1 << 3;

    pub const fn from_mask(mask: u8) -> Option<Self> {
        if mask < 16 { Some(Self(mask)) } else { None }
    }

    pub const fn from_dirs(north: bool, east: bool, south: bool, west: bool) -> Self {
        let mask = (north as u8) | ((east as u8) << 1) | ((south as u8) << 2) | ((west as u8) << 3);
        Self(mask)
    }

    pub const fn mask(self) -> u8 {
        self.0
    }

    pub const fn bit_for(dir: HorizontalFacing) -> u8 {
        match dir {
            HorizontalFacing::North => Self::NORTH,
            HorizontalFacing::East => Self::EAST,
            HorizontalFacing::South => Self::SOUTH,
            HorizontalFacing::West => Self::WEST,
        }
    }

    pub const fn has(self, dir: HorizontalFacing) -> bool {
        self.0 & Self::bit_for(dir) != 0
    }

    pub const fn with(self, dir: HorizontalFacing, connected: bool) -> Self {
        let bit = Self::bit_for(dir);
        if connected {
            Self(self.0 | bit)
        } else {
            Self(self.0 & !bit)
        }
    }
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
            props: BlockProps::Stairs(facing, half, shape, false),
        })
    }

    pub const fn slab(block: BlockId, slab_type: SlabType) -> Option<Self> {
        if !block.is_slab() {
            return None;
        }
        Some(Self {
            block,
            props: BlockProps::Slab(slab_type, false),
        })
    }

    pub const fn fence(connections: Connect4) -> Self {
        Self {
            block: BlockId::OakFence,
            props: BlockProps::Connect4(connections, false),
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
            props: BlockProps::Trapdoor(facing, half, open, false),
        }
    }

    pub const fn ladder(facing: HorizontalFacing) -> Self {
        Self {
            block: BlockId::Ladder,
            props: BlockProps::Ladder(facing, false),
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
            props: BlockProps::Wall(up, north, east, south, west, false),
        }
    }

    pub const fn glass_pane(connections: Connect4) -> Self {
        Self {
            block: BlockId::GlassPane,
            props: BlockProps::Connect4(connections, false),
        }
    }

    pub const fn iron_bars(connections: Connect4) -> Self {
        Self {
            block: BlockId::IronBars,
            props: BlockProps::Connect4(connections, false),
        }
    }

    pub const fn vertical_half(self) -> Option<VerticalHalf> {
        match self.props {
            BlockProps::Stairs(_, half, _, _) | BlockProps::Trapdoor(_, half, _, _) => Some(half),
            _ => None,
        }
    }

    pub const fn stair_shape(self) -> Option<StairShape> {
        match self.props {
            BlockProps::Stairs(_, _, shape, _) => Some(shape),
            _ => None,
        }
    }

    pub const fn slab_type(self) -> Option<SlabType> {
        match self.props {
            BlockProps::Slab(slab, _) => Some(slab),
            _ => None,
        }
    }

    pub const fn connect4(self) -> Option<Connect4> {
        match self.props {
            BlockProps::Connect4(mask, _) => Some(mask),
            _ => None,
        }
    }

    pub(super) const fn connect4_mask_unchecked(self) -> u8 {
        match self.props {
            BlockProps::Connect4(mask, _) => mask.mask(),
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
            BlockProps::Wall(up, _, _, _, _, _) => Some(up),
            _ => None,
        }
    }

    pub const fn wall_sides(self) -> Option<[WallSide; 4]> {
        match self.props {
            BlockProps::Wall(_, n, e, s, w, _) => Some([n, e, s, w]),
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

pub(super) const fn arch_default_state(block: BlockId) -> Option<BlockState> {
    match block {
        BlockId::OakStairs | BlockId::CobblestoneStairs => Some(BlockState {
            block,
            props: BlockProps::Stairs(
                HorizontalFacing::North,
                VerticalHalf::Bottom,
                StairShape::Straight,
                false,
            ),
        }),
        BlockId::OakSlab | BlockId::CobblestoneSlab => Some(BlockState {
            block,
            props: BlockProps::Slab(SlabType::Bottom, false),
        }),
        BlockId::OakFence | BlockId::GlassPane | BlockId::IronBars => Some(BlockState {
            block,
            props: BlockProps::Connect4(Connect4::NONE, false),
        }),
        BlockId::OakFenceGate => Some(BlockState::fence_gate(
            HorizontalFacing::North,
            false,
            false,
        )),
        BlockId::OakTrapdoor => Some(BlockState::trapdoor(
            HorizontalFacing::North,
            VerticalHalf::Bottom,
            false,
        )),
        BlockId::Ladder => Some(BlockState::ladder(HorizontalFacing::North)),
        BlockId::CobblestoneWall => Some(BlockState::wall(
            true,
            WallSide::None,
            WallSide::None,
            WallSide::None,
            WallSide::None,
        )),
        _ => None,
    }
}
