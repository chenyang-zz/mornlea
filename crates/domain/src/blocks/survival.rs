use super::dye::DyeColor;
use super::props::{BedPart, HorizontalFacing};
use super::state::{BlockProps, BlockState};
use super::types::BlockId;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[repr(u8)]
pub enum Facing6 {
    Down = 0,
    Up = 1,
    North = 2,
    South = 3,
    West = 4,
    East = 5,
}

impl Facing6 {
    pub const ALL: [Self; 6] = [
        Self::Down,
        Self::Up,
        Self::North,
        Self::South,
        Self::West,
        Self::East,
    ];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
        }
    }

    pub const fn offset(self) -> (i32, i32, i32) {
        match self {
            Self::Down => (0, -1, 0),
            Self::Up => (0, 1, 0),
            Self::North => (0, 0, -1),
            Self::South => (0, 0, 1),
            Self::West => (-1, 0, 0),
            Self::East => (1, 0, 0),
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Down => "down",
            Self::Up => "up",
            Self::North => "north",
            Self::South => "south",
            Self::West => "west",
            Self::East => "east",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "down" => Some(Self::Down),
            "up" => Some(Self::Up),
            "north" => Some(Self::North),
            "south" => Some(Self::South),
            "west" => Some(Self::West),
            "east" => Some(Self::East),
            _ => None,
        }
    }
}

impl BlockId {
    pub const fn is_wool(self) -> bool {
        DyeColor::from_wool_block(self).is_some()
    }

    pub const fn is_bed(self) -> bool {
        DyeColor::from_bed_block(self).is_some()
    }

    pub const fn dye_color(self) -> Option<DyeColor> {
        DyeColor::from_block(self)
    }

    pub const fn is_anvil(self) -> bool {
        matches!(self, Self::Anvil | Self::ChippedAnvil | Self::DamagedAnvil)
    }

    pub const fn is_sign(self) -> bool {
        matches!(self, Self::OakSign | Self::OakWallSign)
    }

    pub const fn is_survival_sub_box(self) -> bool {
        matches!(
            self,
            Self::Lantern
                | Self::SoulLantern
                | Self::Campfire
                | Self::SoulCampfire
                | Self::Anvil
                | Self::ChippedAnvil
                | Self::DamagedAnvil
                | Self::EnchantingTable
                | Self::Composter
                | Self::OakSign
                | Self::OakWallSign
        )
    }

    pub(super) const fn is_survival_block(self) -> bool {
        let idx = self.index();
        idx >= Self::Sandstone.index() && idx <= Self::OakWallSign.index()
    }
}

impl BlockState {
    pub const fn bed_of(color: DyeColor, part: BedPart, facing: HorizontalFacing) -> Self {
        Self {
            block: color.bed_block(),
            props: BlockProps::Bed(part, facing),
        }
    }

    pub const fn lantern(hanging: bool, waterlogged: bool) -> Self {
        Self {
            block: BlockId::Lantern,
            props: BlockProps::Lantern(hanging, waterlogged),
        }
    }

    pub const fn campfire(
        facing: HorizontalFacing,
        lit: bool,
        signal_fire: bool,
        waterlogged: bool,
    ) -> Self {
        Self {
            block: BlockId::Campfire,
            props: BlockProps::Campfire(facing, lit, signal_fire, waterlogged),
        }
    }

    pub const fn anvil(block: BlockId, facing: HorizontalFacing) -> Option<Self> {
        if !block.is_anvil() {
            return None;
        }
        Some(Self {
            block,
            props: BlockProps::Anvil(facing),
        })
    }

    pub const fn barrel(facing: Facing6, open: bool) -> Self {
        Self {
            block: BlockId::Barrel,
            props: BlockProps::Barrel(facing, open),
        }
    }

    pub const fn composter(level: u8) -> Option<Self> {
        if level > 8 {
            return None;
        }
        Some(Self {
            block: BlockId::Composter,
            props: BlockProps::Composter(level),
        })
    }

    pub const fn oak_sign(rotation: u8, waterlogged: bool) -> Option<Self> {
        if rotation > 15 {
            return None;
        }
        Some(Self {
            block: BlockId::OakSign,
            props: BlockProps::OakSign(rotation, waterlogged),
        })
    }

    pub const fn oak_wall_sign(facing: HorizontalFacing, waterlogged: bool) -> Self {
        Self {
            block: BlockId::OakWallSign,
            props: BlockProps::OakWallSign(facing, waterlogged),
        }
    }

    pub const fn hanging(self) -> Option<bool> {
        match self.props {
            BlockProps::Lantern(hanging, _) => Some(hanging),
            _ => None,
        }
    }

    pub const fn signal_fire(self) -> Option<bool> {
        match self.props {
            BlockProps::Campfire(_, _, signal_fire, _) => Some(signal_fire),
            _ => None,
        }
    }

    pub const fn facing6(self) -> Option<Facing6> {
        match self.props {
            BlockProps::Barrel(facing, _) => Some(facing),
            _ => None,
        }
    }

    pub const fn composter_level(self) -> Option<u8> {
        match self.props {
            BlockProps::Composter(level) => Some(level),
            _ => None,
        }
    }

    pub const fn sign_rotation(self) -> Option<u8> {
        match self.props {
            BlockProps::OakSign(rotation, _) => Some(rotation),
            _ => None,
        }
    }

    pub const fn with_hanging(self, hanging: bool) -> Option<Self> {
        match self.props {
            BlockProps::Lantern(_, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Lantern(hanging, waterlogged),
            }),
            _ => None,
        }
    }

    pub const fn with_signal_fire(self, signal_fire: bool) -> Option<Self> {
        match self.props {
            BlockProps::Campfire(facing, lit, _, waterlogged) => Some(Self {
                block: self.block,
                props: BlockProps::Campfire(facing, lit, signal_fire, waterlogged),
            }),
            _ => None,
        }
    }

    pub const fn with_facing6(self, facing: Facing6) -> Option<Self> {
        match self.props {
            BlockProps::Barrel(_, open) => Some(Self::barrel(facing, open)),
            _ => None,
        }
    }

    pub const fn with_composter_level(self, level: u8) -> Option<Self> {
        match self.props {
            BlockProps::Composter(_) => Self::composter(level),
            _ => None,
        }
    }

    pub const fn with_sign_rotation(self, rotation: u8) -> Option<Self> {
        match self.props {
            BlockProps::OakSign(_, waterlogged) => Self::oak_sign(rotation, waterlogged),
            _ => None,
        }
    }
}

pub(super) const fn survival_default_state(block: BlockId) -> Option<BlockState> {
    if let Some(color) = DyeColor::from_bed_block(block) {
        return Some(BlockState::bed_of(
            color,
            BedPart::Foot,
            HorizontalFacing::South,
        ));
    }
    match block {
        BlockId::Lantern => Some(BlockState::lantern(false, false)),
        BlockId::Campfire => Some(BlockState::campfire(
            HorizontalFacing::North,
            true,
            false,
            false,
        )),
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => Some(BlockState {
            block,
            props: BlockProps::Anvil(HorizontalFacing::North),
        }),
        BlockId::Barrel => Some(BlockState::barrel(Facing6::North, false)),
        BlockId::Composter => Some(BlockState {
            block: BlockId::Composter,
            props: BlockProps::Composter(0),
        }),
        BlockId::OakSign => Some(BlockState {
            block: BlockId::OakSign,
            props: BlockProps::OakSign(0, false),
        }),
        BlockId::OakWallSign => Some(BlockState::oak_wall_sign(HorizontalFacing::North, false)),
        _ => None,
    }
}
