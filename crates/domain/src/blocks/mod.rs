//! Typed block identities, state properties, and compact `u16` state ID mapping.
//!
//! Existing IDs `0..=104` stay pinned to their legacy meanings for save and
//! protocol compatibility. Extended property combinations occupy `105..161`.

mod props;
mod state;
mod table;
#[cfg(test)]
mod tests;
pub mod types;

pub use table::{ALL_STATES, all_states, block_id, state_id, state_of};
pub use types::{
    Axis, BedPart, BlockId, BlockState, ChestType, DoorHalf, DoorHinge, HorizontalFacing,
    PropertyKey, PropertyValue, TorchMount,
};

pub const AIR: u16 = 0;
pub const BARRIER: u16 = 1;
pub const STONE: u16 = 2;
pub const DIRT: u16 = 3;
pub const GRASS: u16 = 4;
pub const BEDROCK: u16 = 5;
pub const STONE_BRICK: u16 = 6;
pub const COAL_ORE: u16 = 7;
pub const IRON_ORE: u16 = 8;
pub const FURNACE: u16 = 9;
pub const IRON_BLOCK: u16 = 10;
pub const CHEST: u16 = 11;
pub const LIGHT_BLOCK: u16 = 12;
pub const COBBLESTONE: u16 = 13;
pub const SMOOTH_STONE: u16 = 14;
pub const SAND: u16 = 15;
pub const GRAVEL: u16 = 16;
pub const OAK_LOG: u16 = 17;
pub const OAK_PLANKS: u16 = 18;
pub const LEAVES: u16 = 19;
pub const GLASS: u16 = 20;
pub const BRICK: u16 = 21;
pub const WHITE_WOOL: u16 = 22;
pub const ROOF_TILE: u16 = 23;
pub const CLAY: u16 = 24;
pub const SNOW_BLOCK: u16 = 25;
pub const MOSSY_COBBLESTONE: u16 = 26;
pub const WATER_SOURCE: u16 = 27;
pub const WATER_FALLING: u16 = 28;
pub const WATER_LEVEL_7: u16 = 34;
pub const FARMLAND_DRY: u16 = 35;
pub const FARMLAND_WET: u16 = 36;
pub const WHEAT_FIRST: u16 = 37;
pub const WHEAT_MATURE: u16 = 44;
pub const WORKBENCH: u16 = 45;
pub const POTATO_FIRST: u16 = 46;
pub const POTATO_MATURE: u16 = 53;
pub const CARROT_FIRST: u16 = 54;
pub const CARROT_MATURE: u16 = 61;
pub const DOOR_LOWER_SOUTH_CLOSED: u16 = 62;
pub const DOOR_LOWER_SOUTH_OPEN: u16 = 63;
pub const DOOR_LOWER_WEST_CLOSED: u16 = 64;
pub const DOOR_LOWER_WEST_OPEN: u16 = 65;
pub const DOOR_LOWER_NORTH_CLOSED: u16 = 66;
pub const DOOR_LOWER_NORTH_OPEN: u16 = 67;
pub const DOOR_LOWER_EAST_CLOSED: u16 = 68;
pub const DOOR_LOWER_EAST_OPEN: u16 = 69;
pub const DOOR_LOWER_FIRST: u16 = DOOR_LOWER_SOUTH_CLOSED;
pub const DOOR_LOWER_LAST: u16 = DOOR_LOWER_EAST_OPEN;
pub const DOOR_UPPER: u16 = 70;
pub const TORCH_STANDING: u16 = 71;
pub const TORCH_WALL_POS_X: u16 = 72;
pub const TORCH_WALL_NEG_X: u16 = 73;
pub const TORCH_WALL_POS_Z: u16 = 74;
pub const TORCH_WALL_NEG_Z: u16 = 75;
pub const BED_FOOT_SOUTH: u16 = 76;
pub const BED_FOOT_EAST: u16 = 79;
pub const BED_HEAD_SOUTH: u16 = 80;
pub const BED_HEAD_EAST: u16 = 83;
pub const SHORT_GRASS: u16 = 84;
pub const SNOW_LAYER_1: u16 = 85;
pub const SNOW_LAYER_2: u16 = 86;
pub const SNOW_LAYER_3: u16 = 87;
pub const SNOW_LAYER_4: u16 = 88;
pub const SAPLING: u16 = 89;
pub const LAVA_SOURCE: u16 = 90;
pub const DEEPSLATE: u16 = 91;
pub const COBBLED_DEEPSLATE: u16 = 92;
pub const COPPER_ORE: u16 = 93;
pub const GOLD_ORE: u16 = 94;
pub const REDSTONE_ORE: u16 = 95;
pub const LAPIS_ORE: u16 = 96;
pub const DIAMOND_ORE: u16 = 97;
pub const DEEPSLATE_COAL_ORE: u16 = 98;
pub const DEEPSLATE_IRON_ORE: u16 = 99;
pub const DEEPSLATE_COPPER_ORE: u16 = 100;
pub const DEEPSLATE_GOLD_ORE: u16 = 101;
pub const DEEPSLATE_REDSTONE_ORE: u16 = 102;
pub const DEEPSLATE_LAPIS_ORE: u16 = 103;
pub const DEEPSLATE_DIAMOND_ORE: u16 = 104;
pub const BLOCK_ID_MAX: u16 = 161;
