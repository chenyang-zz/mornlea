use crate::items::{
    ITEM_BED, ITEM_BLACK_BED, ITEM_BLACK_WOOL, ITEM_BLUE_BED, ITEM_BLUE_WOOL, ITEM_BROWN_BED,
    ITEM_BROWN_WOOL, ITEM_CYAN_BED, ITEM_CYAN_WOOL, ITEM_GRAY_BED, ITEM_GRAY_WOOL, ITEM_GREEN_BED,
    ITEM_GREEN_WOOL, ITEM_LIGHT_BLUE_BED, ITEM_LIGHT_BLUE_WOOL, ITEM_LIGHT_GRAY_BED,
    ITEM_LIGHT_GRAY_WOOL, ITEM_LIME_BED, ITEM_LIME_WOOL, ITEM_MAGENTA_BED, ITEM_MAGENTA_WOOL,
    ITEM_ORANGE_BED, ITEM_ORANGE_WOOL, ITEM_PINK_BED, ITEM_PINK_WOOL, ITEM_PURPLE_BED,
    ITEM_PURPLE_WOOL, ITEM_RED_BED, ITEM_RED_WOOL, ITEM_WHITE_WOOL, ITEM_YELLOW_BED,
    ITEM_YELLOW_WOOL,
};

use super::types::BlockId;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[repr(u8)]
pub enum DyeColor {
    White = 0,
    Orange = 1,
    Magenta = 2,
    LightBlue = 3,
    Yellow = 4,
    Lime = 5,
    Pink = 6,
    Gray = 7,
    LightGray = 8,
    Cyan = 9,
    Purple = 10,
    Blue = 11,
    Brown = 12,
    Green = 13,
    Red = 14,
    Black = 15,
}

impl DyeColor {
    pub const ALL: [Self; 16] = [
        Self::White,
        Self::Orange,
        Self::Magenta,
        Self::LightBlue,
        Self::Yellow,
        Self::Lime,
        Self::Pink,
        Self::Gray,
        Self::LightGray,
        Self::Cyan,
        Self::Purple,
        Self::Blue,
        Self::Brown,
        Self::Green,
        Self::Red,
        Self::Black,
    ];

    pub const NON_WHITE: [Self; 15] = [
        Self::Orange,
        Self::Magenta,
        Self::LightBlue,
        Self::Yellow,
        Self::Lime,
        Self::Pink,
        Self::Gray,
        Self::LightGray,
        Self::Cyan,
        Self::Purple,
        Self::Blue,
        Self::Brown,
        Self::Green,
        Self::Red,
        Self::Black,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::White => "white",
            Self::Orange => "orange",
            Self::Magenta => "magenta",
            Self::LightBlue => "light_blue",
            Self::Yellow => "yellow",
            Self::Lime => "lime",
            Self::Pink => "pink",
            Self::Gray => "gray",
            Self::LightGray => "light_gray",
            Self::Cyan => "cyan",
            Self::Purple => "purple",
            Self::Blue => "blue",
            Self::Brown => "brown",
            Self::Green => "green",
            Self::Red => "red",
            Self::Black => "black",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::White => "White",
            Self::Orange => "Orange",
            Self::Magenta => "Magenta",
            Self::LightBlue => "Light Blue",
            Self::Yellow => "Yellow",
            Self::Lime => "Lime",
            Self::Pink => "Pink",
            Self::Gray => "Gray",
            Self::LightGray => "Light Gray",
            Self::Cyan => "Cyan",
            Self::Purple => "Purple",
            Self::Blue => "Blue",
            Self::Brown => "Brown",
            Self::Green => "Green",
            Self::Red => "Red",
            Self::Black => "Black",
        }
    }

    pub const fn rgb(self) -> u32 {
        match self {
            Self::White => 0xF9FFFE,
            Self::Orange => 0xF9801D,
            Self::Magenta => 0xC74EBD,
            Self::LightBlue => 0x3AB3DA,
            Self::Yellow => 0xFED83D,
            Self::Lime => 0x80C71F,
            Self::Pink => 0xF38BAA,
            Self::Gray => 0x474F52,
            Self::LightGray => 0x9D9D97,
            Self::Cyan => 0x169C9C,
            Self::Purple => 0x8932B8,
            Self::Blue => 0x3C44AA,
            Self::Brown => 0x835432,
            Self::Green => 0x5E7C16,
            Self::Red => 0xB02E26,
            Self::Black => 0x1D1D21,
        }
    }

    pub const fn wool_block(self) -> BlockId {
        match self {
            Self::White => BlockId::WhiteWool,
            Self::Orange => BlockId::OrangeWool,
            Self::Magenta => BlockId::MagentaWool,
            Self::LightBlue => BlockId::LightBlueWool,
            Self::Yellow => BlockId::YellowWool,
            Self::Lime => BlockId::LimeWool,
            Self::Pink => BlockId::PinkWool,
            Self::Gray => BlockId::GrayWool,
            Self::LightGray => BlockId::LightGrayWool,
            Self::Cyan => BlockId::CyanWool,
            Self::Purple => BlockId::PurpleWool,
            Self::Blue => BlockId::BlueWool,
            Self::Brown => BlockId::BrownWool,
            Self::Green => BlockId::GreenWool,
            Self::Red => BlockId::RedWool,
            Self::Black => BlockId::BlackWool,
        }
    }

    pub const fn bed_block(self) -> BlockId {
        match self {
            Self::White => BlockId::Bed,
            Self::Orange => BlockId::OrangeBed,
            Self::Magenta => BlockId::MagentaBed,
            Self::LightBlue => BlockId::LightBlueBed,
            Self::Yellow => BlockId::YellowBed,
            Self::Lime => BlockId::LimeBed,
            Self::Pink => BlockId::PinkBed,
            Self::Gray => BlockId::GrayBed,
            Self::LightGray => BlockId::LightGrayBed,
            Self::Cyan => BlockId::CyanBed,
            Self::Purple => BlockId::PurpleBed,
            Self::Blue => BlockId::BlueBed,
            Self::Brown => BlockId::BrownBed,
            Self::Green => BlockId::GreenBed,
            Self::Red => BlockId::RedBed,
            Self::Black => BlockId::BlackBed,
        }
    }

    pub const fn wool_item(self) -> u16 {
        match self {
            Self::White => ITEM_WHITE_WOOL,
            Self::Orange => ITEM_ORANGE_WOOL,
            Self::Magenta => ITEM_MAGENTA_WOOL,
            Self::LightBlue => ITEM_LIGHT_BLUE_WOOL,
            Self::Yellow => ITEM_YELLOW_WOOL,
            Self::Lime => ITEM_LIME_WOOL,
            Self::Pink => ITEM_PINK_WOOL,
            Self::Gray => ITEM_GRAY_WOOL,
            Self::LightGray => ITEM_LIGHT_GRAY_WOOL,
            Self::Cyan => ITEM_CYAN_WOOL,
            Self::Purple => ITEM_PURPLE_WOOL,
            Self::Blue => ITEM_BLUE_WOOL,
            Self::Brown => ITEM_BROWN_WOOL,
            Self::Green => ITEM_GREEN_WOOL,
            Self::Red => ITEM_RED_WOOL,
            Self::Black => ITEM_BLACK_WOOL,
        }
    }

    pub const fn bed_item(self) -> u16 {
        match self {
            Self::White => ITEM_BED,
            Self::Orange => ITEM_ORANGE_BED,
            Self::Magenta => ITEM_MAGENTA_BED,
            Self::LightBlue => ITEM_LIGHT_BLUE_BED,
            Self::Yellow => ITEM_YELLOW_BED,
            Self::Lime => ITEM_LIME_BED,
            Self::Pink => ITEM_PINK_BED,
            Self::Gray => ITEM_GRAY_BED,
            Self::LightGray => ITEM_LIGHT_GRAY_BED,
            Self::Cyan => ITEM_CYAN_BED,
            Self::Purple => ITEM_PURPLE_BED,
            Self::Blue => ITEM_BLUE_BED,
            Self::Brown => ITEM_BROWN_BED,
            Self::Green => ITEM_GREEN_BED,
            Self::Red => ITEM_RED_BED,
            Self::Black => ITEM_BLACK_BED,
        }
    }

    pub const fn from_wool_block(block: BlockId) -> Option<Self> {
        match block {
            BlockId::WhiteWool => Some(Self::White),
            BlockId::OrangeWool => Some(Self::Orange),
            BlockId::MagentaWool => Some(Self::Magenta),
            BlockId::LightBlueWool => Some(Self::LightBlue),
            BlockId::YellowWool => Some(Self::Yellow),
            BlockId::LimeWool => Some(Self::Lime),
            BlockId::PinkWool => Some(Self::Pink),
            BlockId::GrayWool => Some(Self::Gray),
            BlockId::LightGrayWool => Some(Self::LightGray),
            BlockId::CyanWool => Some(Self::Cyan),
            BlockId::PurpleWool => Some(Self::Purple),
            BlockId::BlueWool => Some(Self::Blue),
            BlockId::BrownWool => Some(Self::Brown),
            BlockId::GreenWool => Some(Self::Green),
            BlockId::RedWool => Some(Self::Red),
            BlockId::BlackWool => Some(Self::Black),
            _ => None,
        }
    }

    pub const fn from_bed_block(block: BlockId) -> Option<Self> {
        match block {
            BlockId::Bed => Some(Self::White),
            BlockId::OrangeBed => Some(Self::Orange),
            BlockId::MagentaBed => Some(Self::Magenta),
            BlockId::LightBlueBed => Some(Self::LightBlue),
            BlockId::YellowBed => Some(Self::Yellow),
            BlockId::LimeBed => Some(Self::Lime),
            BlockId::PinkBed => Some(Self::Pink),
            BlockId::GrayBed => Some(Self::Gray),
            BlockId::LightGrayBed => Some(Self::LightGray),
            BlockId::CyanBed => Some(Self::Cyan),
            BlockId::PurpleBed => Some(Self::Purple),
            BlockId::BlueBed => Some(Self::Blue),
            BlockId::BrownBed => Some(Self::Brown),
            BlockId::GreenBed => Some(Self::Green),
            BlockId::RedBed => Some(Self::Red),
            BlockId::BlackBed => Some(Self::Black),
            _ => None,
        }
    }

    pub const fn from_block(block: BlockId) -> Option<Self> {
        if let Some(color) = Self::from_wool_block(block) {
            return Some(color);
        }
        Self::from_bed_block(block)
    }

    pub const fn from_wool_item(item: u16) -> Option<Self> {
        match item {
            ITEM_WHITE_WOOL => Some(Self::White),
            ITEM_ORANGE_WOOL => Some(Self::Orange),
            ITEM_MAGENTA_WOOL => Some(Self::Magenta),
            ITEM_LIGHT_BLUE_WOOL => Some(Self::LightBlue),
            ITEM_YELLOW_WOOL => Some(Self::Yellow),
            ITEM_LIME_WOOL => Some(Self::Lime),
            ITEM_PINK_WOOL => Some(Self::Pink),
            ITEM_GRAY_WOOL => Some(Self::Gray),
            ITEM_LIGHT_GRAY_WOOL => Some(Self::LightGray),
            ITEM_CYAN_WOOL => Some(Self::Cyan),
            ITEM_PURPLE_WOOL => Some(Self::Purple),
            ITEM_BLUE_WOOL => Some(Self::Blue),
            ITEM_BROWN_WOOL => Some(Self::Brown),
            ITEM_GREEN_WOOL => Some(Self::Green),
            ITEM_RED_WOOL => Some(Self::Red),
            ITEM_BLACK_WOOL => Some(Self::Black),
            _ => None,
        }
    }

    pub const fn from_bed_item(item: u16) -> Option<Self> {
        match item {
            ITEM_BED => Some(Self::White),
            ITEM_ORANGE_BED => Some(Self::Orange),
            ITEM_MAGENTA_BED => Some(Self::Magenta),
            ITEM_LIGHT_BLUE_BED => Some(Self::LightBlue),
            ITEM_YELLOW_BED => Some(Self::Yellow),
            ITEM_LIME_BED => Some(Self::Lime),
            ITEM_PINK_BED => Some(Self::Pink),
            ITEM_GRAY_BED => Some(Self::Gray),
            ITEM_LIGHT_GRAY_BED => Some(Self::LightGray),
            ITEM_CYAN_BED => Some(Self::Cyan),
            ITEM_PURPLE_BED => Some(Self::Purple),
            ITEM_BLUE_BED => Some(Self::Blue),
            ITEM_BROWN_BED => Some(Self::Brown),
            ITEM_GREEN_BED => Some(Self::Green),
            ITEM_RED_BED => Some(Self::Red),
            ITEM_BLACK_BED => Some(Self::Black),
            _ => None,
        }
    }
}
