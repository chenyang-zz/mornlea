//! Architectural block property enums (`VerticalHalf`, `StairShape`, `SlabType`,
//! `WallSide`, and `Connect4`).

use super::props::HorizontalFacing;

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
