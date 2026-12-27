//! Typed block identities and re-exported property/state types.

pub use super::props::{
    Axis, BedPart, ChestType, DoorHalf, DoorHinge, HorizontalFacing, PropertyKey, PropertyValue,
    TorchMount,
};
pub use super::state::BlockState;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[repr(u8)]
pub enum BlockId {
    Air = 0,
    Barrier = 1,
    Stone = 2,
    Dirt = 3,
    Grass = 4,
    Bedrock = 5,
    StoneBrick = 6,
    CoalOre = 7,
    IronOre = 8,
    Furnace = 9,
    IronBlock = 10,
    Chest = 11,
    LightBlock = 12,
    Cobblestone = 13,
    SmoothStone = 14,
    Sand = 15,
    Gravel = 16,
    OakLog = 17,
    OakPlanks = 18,
    Leaves = 19,
    Glass = 20,
    Brick = 21,
    WhiteWool = 22,
    RoofTile = 23,
    Clay = 24,
    SnowBlock = 25,
    MossyCobblestone = 26,
    Water = 27,
    Farmland = 28,
    Wheat = 29,
    Workbench = 30,
    Potato = 31,
    Carrot = 32,
    Door = 33,
    Torch = 34,
    Bed = 35,
    ShortGrass = 36,
    SnowLayer = 37,
    Sapling = 38,
}

impl BlockId {
    pub const COUNT: usize = 39;

    pub const ALL: [Self; Self::COUNT] = [
        Self::Air,
        Self::Barrier,
        Self::Stone,
        Self::Dirt,
        Self::Grass,
        Self::Bedrock,
        Self::StoneBrick,
        Self::CoalOre,
        Self::IronOre,
        Self::Furnace,
        Self::IronBlock,
        Self::Chest,
        Self::LightBlock,
        Self::Cobblestone,
        Self::SmoothStone,
        Self::Sand,
        Self::Gravel,
        Self::OakLog,
        Self::OakPlanks,
        Self::Leaves,
        Self::Glass,
        Self::Brick,
        Self::WhiteWool,
        Self::RoofTile,
        Self::Clay,
        Self::SnowBlock,
        Self::MossyCobblestone,
        Self::Water,
        Self::Farmland,
        Self::Wheat,
        Self::Workbench,
        Self::Potato,
        Self::Carrot,
        Self::Door,
        Self::Torch,
        Self::Bed,
        Self::ShortGrass,
        Self::SnowLayer,
        Self::Sapling,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Air => "air",
            Self::Barrier => "barrier",
            Self::Stone => "stone",
            Self::Dirt => "dirt",
            Self::Grass => "grass",
            Self::Bedrock => "bedrock",
            Self::StoneBrick => "stone_brick",
            Self::CoalOre => "coal_ore",
            Self::IronOre => "iron_ore",
            Self::Furnace => "furnace",
            Self::IronBlock => "iron_block",
            Self::Chest => "chest",
            Self::LightBlock => "light_block",
            Self::Cobblestone => "cobblestone",
            Self::SmoothStone => "smooth_stone",
            Self::Sand => "sand",
            Self::Gravel => "gravel",
            Self::OakLog => "oak_log",
            Self::OakPlanks => "oak_planks",
            Self::Leaves => "leaves",
            Self::Glass => "glass",
            Self::Brick => "brick",
            Self::WhiteWool => "white_wool",
            Self::RoofTile => "roof_tile",
            Self::Clay => "clay",
            Self::SnowBlock => "snow_block",
            Self::MossyCobblestone => "mossy_cobblestone",
            Self::Water => "water",
            Self::Farmland => "farmland",
            Self::Wheat => "wheat",
            Self::Workbench => "workbench",
            Self::Potato => "potato",
            Self::Carrot => "carrot",
            Self::Door => "door",
            Self::Torch => "torch",
            Self::Bed => "bed",
            Self::ShortGrass => "short_grass",
            Self::SnowLayer => "snow_layer",
            Self::Sapling => "sapling",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "air" => Some(Self::Air),
            "barrier" => Some(Self::Barrier),
            "stone" => Some(Self::Stone),
            "dirt" => Some(Self::Dirt),
            "grass" => Some(Self::Grass),
            "bedrock" => Some(Self::Bedrock),
            "stone_brick" => Some(Self::StoneBrick),
            "coal_ore" => Some(Self::CoalOre),
            "iron_ore" => Some(Self::IronOre),
            "furnace" => Some(Self::Furnace),
            "iron_block" => Some(Self::IronBlock),
            "chest" => Some(Self::Chest),
            "light_block" => Some(Self::LightBlock),
            "cobblestone" => Some(Self::Cobblestone),
            "smooth_stone" => Some(Self::SmoothStone),
            "sand" => Some(Self::Sand),
            "gravel" => Some(Self::Gravel),
            "oak_log" => Some(Self::OakLog),
            "oak_planks" => Some(Self::OakPlanks),
            "leaves" => Some(Self::Leaves),
            "glass" => Some(Self::Glass),
            "brick" => Some(Self::Brick),
            "white_wool" => Some(Self::WhiteWool),
            "roof_tile" => Some(Self::RoofTile),
            "clay" => Some(Self::Clay),
            "snow_block" => Some(Self::SnowBlock),
            "mossy_cobblestone" => Some(Self::MossyCobblestone),
            "water" => Some(Self::Water),
            "farmland" => Some(Self::Farmland),
            "wheat" => Some(Self::Wheat),
            "workbench" => Some(Self::Workbench),
            "potato" => Some(Self::Potato),
            "carrot" => Some(Self::Carrot),
            "door" => Some(Self::Door),
            "torch" => Some(Self::Torch),
            "bed" => Some(Self::Bed),
            "short_grass" => Some(Self::ShortGrass),
            "snow_layer" => Some(Self::SnowLayer),
            "sapling" => Some(Self::Sapling),
            _ => None,
        }
    }

    pub const fn default_state(self) -> BlockState {
        BlockState::default_of(self)
    }

    pub const fn default_state_id(self) -> u16 {
        self.default_state().id()
    }

    pub const fn property_keys(self) -> &'static [PropertyKey] {
        match self {
            Self::OakLog => &[PropertyKey::Axis],
            Self::Furnace => &[PropertyKey::Facing, PropertyKey::Lit],
            Self::Chest => &[PropertyKey::Facing, PropertyKey::ChestType],
            Self::Leaves => &[PropertyKey::Distance, PropertyKey::Persistent],
            Self::Water => &[PropertyKey::Level],
            Self::Farmland => &[PropertyKey::Moisture],
            Self::Wheat | Self::Potato | Self::Carrot => &[PropertyKey::Age],
            Self::Door => &[
                PropertyKey::Facing,
                PropertyKey::Half,
                PropertyKey::Hinge,
                PropertyKey::Open,
            ],
            Self::Torch => &[PropertyKey::Mount],
            Self::Bed => &[PropertyKey::Part, PropertyKey::Facing],
            Self::SnowLayer => &[PropertyKey::Layers],
            _ => &[],
        }
    }

    pub const fn state_count(self) -> usize {
        match self {
            Self::OakLog => 3,
            Self::Furnace => 8,
            Self::Chest => 12,
            Self::Leaves => 14,
            Self::Water | Self::Wheat | Self::Potato | Self::Carrot | Self::Bed => 8,
            Self::Farmland => 2,
            Self::Door => 32,
            Self::Torch => 5,
            Self::SnowLayer => 4,
            _ => 1,
        }
    }
}
