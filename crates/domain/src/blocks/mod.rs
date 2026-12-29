//! Typed block identities, state properties, and compact `u16` state ID mapping.
//!
//! Existing IDs `0..=104` stay pinned to their legacy meanings for save and
//! protocol compatibility. Extended legacy property combinations occupy `105..161`,
//! multi-species wood and flora states occupy `161..286`, architectural
//! component states occupy `286..619`, waterlogged states occupy `619..1015`,
//! flowing lava plus magma/fire reaction blocks occupy `1015..1029`, and
//! gravity blocks plus pointed dripstone (including waterlogged dripstone)
//! occupy `1029..1065`.

mod arch;
mod arch_table;
mod encode;
mod gravity;
mod ops;
mod props;
mod state;
mod table;
#[cfg(test)]
mod tests;
pub mod types;
mod waterlog;
mod wood;

pub use table::{ALL_STATES, all_states, block_id, state_id, state_of};
pub use types::{
    Axis, BedPart, BlockId, BlockState, ChestType, Connect4, DoorHalf, DoorHinge,
    DripstoneThickness, HorizontalFacing, PlantHalf, PropertyKey, PropertyValue, SlabType,
    StairShape, TorchMount, VerticalDirection, VerticalHalf, WallSide, WoodSpecies,
};
pub use waterlog::{WATERLOGGED_END, WATERLOGGED_FIRST, is_waterlogged_state_id};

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
pub const BIRCH_LOG: u16 = 161;
pub const SPRUCE_LOG: u16 = 164;
pub const JUNGLE_LOG: u16 = 167;
pub const ACACIA_LOG: u16 = 170;
pub const BIRCH_PLANKS: u16 = 173;
pub const SPRUCE_PLANKS: u16 = 174;
pub const JUNGLE_PLANKS: u16 = 175;
pub const ACACIA_PLANKS: u16 = 176;
pub const BIRCH_LEAVES: u16 = 177;
pub const SPRUCE_LEAVES: u16 = 191;
pub const JUNGLE_LEAVES: u16 = 205;
pub const ACACIA_LEAVES: u16 = 219;
pub const BIRCH_SAPLING: u16 = 233;
pub const SPRUCE_SAPLING: u16 = 234;
pub const JUNGLE_SAPLING: u16 = 235;
pub const ACACIA_SAPLING: u16 = 236;
pub const DANDELION: u16 = 237;
pub const POPPY: u16 = 238;
pub const BLUE_ORCHID: u16 = 239;
pub const ALLIUM: u16 = 240;
pub const AZURE_BLUET: u16 = 241;
pub const OXEYE_DAISY: u16 = 242;
pub const CORNFLOWER: u16 = 243;
pub const LILY_OF_THE_VALLEY: u16 = 244;
pub const FERN: u16 = 245;
pub const TALL_GRASS_LOWER: u16 = 246;
pub const TALL_GRASS_UPPER: u16 = 247;
pub const LARGE_FERN_LOWER: u16 = 248;
pub const LARGE_FERN_UPPER: u16 = 249;
pub const SUGAR_CANE: u16 = 250;
pub const CACTUS: u16 = 266;
pub const BROWN_MUSHROOM: u16 = 282;
pub const RED_MUSHROOM: u16 = 283;
pub const PUMPKIN: u16 = 284;
pub const MELON: u16 = 285;
pub const OAK_STAIRS: u16 = 286;
pub const COBBLESTONE_STAIRS: u16 = 326;
pub const OAK_SLAB: u16 = 366;
pub const COBBLESTONE_SLAB: u16 = 369;
pub const OAK_FENCE: u16 = 372;
pub const OAK_FENCE_GATE: u16 = 388;
pub const OAK_TRAPDOOR: u16 = 404;
pub const LADDER: u16 = 420;
pub const COBBLESTONE_WALL: u16 = 424;
pub const GLASS_PANE: u16 = 586;
pub const IRON_BARS: u16 = 602;
pub const WHITE_CARPET: u16 = 618;
pub const LAVA_FALLING: u16 = 1015;
pub const LAVA_LEVEL_7: u16 = 1021;
pub const OBSIDIAN: u16 = 1022;
pub const BASALT: u16 = 1023;
pub const SOUL_SOIL: u16 = 1026;
pub const BLUE_ICE: u16 = 1027;
pub const FIRE: u16 = 1028;
pub const RED_SAND: u16 = 1029;
pub const WHITE_CONCRETE_POWDER: u16 = 1030;
pub const WHITE_CONCRETE: u16 = 1031;
pub const ANVIL: u16 = 1032;
pub const CHIPPED_ANVIL: u16 = 1036;
pub const DAMAGED_ANVIL: u16 = 1040;
pub const DRAGON_EGG: u16 = 1044;
pub const POINTED_DRIPSTONE: u16 = 1045;
pub const POINTED_DRIPSTONE_WATERLOGGED_FIRST: u16 = 1055;
pub const POINTED_DRIPSTONE_WATERLOGGED_END: u16 = 1065;
pub const BLOCK_ID_MAX: u16 = 1065;
