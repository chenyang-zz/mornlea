//! Typed block identities and re-exported property/state types.

pub use super::arch::{Connect4, SlabType, StairShape, VerticalHalf, WallSide};
pub use super::props::{
    Axis, BedPart, ChestType, DoorHalf, DoorHinge, HorizontalFacing, PlantHalf, PropertyKey,
    PropertyValue, TorchMount,
};
pub use super::state::BlockState;
pub use super::wood::WoodSpecies;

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
    LavaSource = 39,
    Deepslate = 40,
    CobbledDeepslate = 41,
    CopperOre = 42,
    GoldOre = 43,
    RedstoneOre = 44,
    LapisOre = 45,
    DiamondOre = 46,
    DeepslateCoalOre = 47,
    DeepslateIronOre = 48,
    DeepslateCopperOre = 49,
    DeepslateGoldOre = 50,
    DeepslateRedstoneOre = 51,
    DeepslateLapisOre = 52,
    DeepslateDiamondOre = 53,
    BirchLog = 54,
    SpruceLog = 55,
    JungleLog = 56,
    AcaciaLog = 57,
    BirchPlanks = 58,
    SprucePlanks = 59,
    JunglePlanks = 60,
    AcaciaPlanks = 61,
    BirchLeaves = 62,
    SpruceLeaves = 63,
    JungleLeaves = 64,
    AcaciaLeaves = 65,
    BirchSapling = 66,
    SpruceSapling = 67,
    JungleSapling = 68,
    AcaciaSapling = 69,
    Dandelion = 70,
    Poppy = 71,
    BlueOrchid = 72,
    Allium = 73,
    AzureBluet = 74,
    OxeyeDaisy = 75,
    Cornflower = 76,
    LilyOfTheValley = 77,
    Fern = 78,
    TallGrass = 79,
    LargeFern = 80,
    SugarCane = 81,
    Cactus = 82,
    BrownMushroom = 83,
    RedMushroom = 84,
    Pumpkin = 85,
    Melon = 86,
    OakStairs = 87,
    CobblestoneStairs = 88,
    OakSlab = 89,
    CobblestoneSlab = 90,
    OakFence = 91,
    OakFenceGate = 92,
    OakTrapdoor = 93,
    Ladder = 94,
    CobblestoneWall = 95,
    GlassPane = 96,
    IronBars = 97,
    WhiteCarpet = 98,
}

impl BlockId {
    pub const COUNT: usize = 99;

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
        Self::LavaSource,
        Self::Deepslate,
        Self::CobbledDeepslate,
        Self::CopperOre,
        Self::GoldOre,
        Self::RedstoneOre,
        Self::LapisOre,
        Self::DiamondOre,
        Self::DeepslateCoalOre,
        Self::DeepslateIronOre,
        Self::DeepslateCopperOre,
        Self::DeepslateGoldOre,
        Self::DeepslateRedstoneOre,
        Self::DeepslateLapisOre,
        Self::DeepslateDiamondOre,
        Self::BirchLog,
        Self::SpruceLog,
        Self::JungleLog,
        Self::AcaciaLog,
        Self::BirchPlanks,
        Self::SprucePlanks,
        Self::JunglePlanks,
        Self::AcaciaPlanks,
        Self::BirchLeaves,
        Self::SpruceLeaves,
        Self::JungleLeaves,
        Self::AcaciaLeaves,
        Self::BirchSapling,
        Self::SpruceSapling,
        Self::JungleSapling,
        Self::AcaciaSapling,
        Self::Dandelion,
        Self::Poppy,
        Self::BlueOrchid,
        Self::Allium,
        Self::AzureBluet,
        Self::OxeyeDaisy,
        Self::Cornflower,
        Self::LilyOfTheValley,
        Self::Fern,
        Self::TallGrass,
        Self::LargeFern,
        Self::SugarCane,
        Self::Cactus,
        Self::BrownMushroom,
        Self::RedMushroom,
        Self::Pumpkin,
        Self::Melon,
        Self::OakStairs,
        Self::CobblestoneStairs,
        Self::OakSlab,
        Self::CobblestoneSlab,
        Self::OakFence,
        Self::OakFenceGate,
        Self::OakTrapdoor,
        Self::Ladder,
        Self::CobblestoneWall,
        Self::GlassPane,
        Self::IronBars,
        Self::WhiteCarpet,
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
            Self::LavaSource => "lava_source",
            Self::Deepslate => "deepslate",
            Self::CobbledDeepslate => "cobbled_deepslate",
            Self::CopperOre => "copper_ore",
            Self::GoldOre => "gold_ore",
            Self::RedstoneOre => "redstone_ore",
            Self::LapisOre => "lapis_ore",
            Self::DiamondOre => "diamond_ore",
            Self::DeepslateCoalOre => "deepslate_coal_ore",
            Self::DeepslateIronOre => "deepslate_iron_ore",
            Self::DeepslateCopperOre => "deepslate_copper_ore",
            Self::DeepslateGoldOre => "deepslate_gold_ore",
            Self::DeepslateRedstoneOre => "deepslate_redstone_ore",
            Self::DeepslateLapisOre => "deepslate_lapis_ore",
            Self::DeepslateDiamondOre => "deepslate_diamond_ore",
            Self::BirchLog => "birch_log",
            Self::SpruceLog => "spruce_log",
            Self::JungleLog => "jungle_log",
            Self::AcaciaLog => "acacia_log",
            Self::BirchPlanks => "birch_planks",
            Self::SprucePlanks => "spruce_planks",
            Self::JunglePlanks => "jungle_planks",
            Self::AcaciaPlanks => "acacia_planks",
            Self::BirchLeaves => "birch_leaves",
            Self::SpruceLeaves => "spruce_leaves",
            Self::JungleLeaves => "jungle_leaves",
            Self::AcaciaLeaves => "acacia_leaves",
            Self::BirchSapling => "birch_sapling",
            Self::SpruceSapling => "spruce_sapling",
            Self::JungleSapling => "jungle_sapling",
            Self::AcaciaSapling => "acacia_sapling",
            Self::Dandelion => "dandelion",
            Self::Poppy => "poppy",
            Self::BlueOrchid => "blue_orchid",
            Self::Allium => "allium",
            Self::AzureBluet => "azure_bluet",
            Self::OxeyeDaisy => "oxeye_daisy",
            Self::Cornflower => "cornflower",
            Self::LilyOfTheValley => "lily_of_the_valley",
            Self::Fern => "fern",
            Self::TallGrass => "tall_grass",
            Self::LargeFern => "large_fern",
            Self::SugarCane => "sugar_cane",
            Self::Cactus => "cactus",
            Self::BrownMushroom => "brown_mushroom",
            Self::RedMushroom => "red_mushroom",
            Self::Pumpkin => "pumpkin",
            Self::Melon => "melon",
            Self::OakStairs => "oak_stairs",
            Self::CobblestoneStairs => "cobblestone_stairs",
            Self::OakSlab => "oak_slab",
            Self::CobblestoneSlab => "cobblestone_slab",
            Self::OakFence => "oak_fence",
            Self::OakFenceGate => "oak_fence_gate",
            Self::OakTrapdoor => "oak_trapdoor",
            Self::Ladder => "ladder",
            Self::CobblestoneWall => "cobblestone_wall",
            Self::GlassPane => "glass_pane",
            Self::IronBars => "iron_bars",
            Self::WhiteCarpet => "white_carpet",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|block| block.name() == name)
    }

    pub const fn wood_species(self) -> Option<WoodSpecies> {
        WoodSpecies::from_block(self)
    }

    pub const fn is_log(self) -> bool {
        WoodSpecies::from_log_block(self).is_some()
    }

    pub const fn is_planks(self) -> bool {
        WoodSpecies::from_planks_block(self).is_some()
    }

    pub const fn is_leaves(self) -> bool {
        WoodSpecies::from_leaves_block(self).is_some()
    }

    pub const fn is_sapling(self) -> bool {
        WoodSpecies::from_sapling_block(self).is_some()
    }

    pub const fn is_flower(self) -> bool {
        matches!(
            self,
            Self::Dandelion
                | Self::Poppy
                | Self::BlueOrchid
                | Self::Allium
                | Self::AzureBluet
                | Self::OxeyeDaisy
                | Self::Cornflower
                | Self::LilyOfTheValley
        )
    }

    pub const fn is_double_plant(self) -> bool {
        matches!(self, Self::TallGrass | Self::LargeFern)
    }

    pub const fn is_mushroom(self) -> bool {
        matches!(self, Self::BrownMushroom | Self::RedMushroom)
    }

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

    pub const fn is_waterloggable(self) -> bool {
        self.is_leaves()
            || self.is_stairs()
            || self.is_slab()
            || self.is_pane_or_bars()
            || matches!(
                self,
                Self::Chest
                    | Self::OakFence
                    | Self::OakTrapdoor
                    | Self::Ladder
                    | Self::CobblestoneWall
            )
    }

    pub const fn default_state(self) -> BlockState {
        BlockState::default_of(self)
    }

    pub const fn default_state_id(self) -> u16 {
        self.default_state().id()
    }

    pub const fn property_keys(self) -> &'static [PropertyKey] {
        if let Some(keys) = super::arch_table::arch_property_keys(self) {
            return keys;
        }
        match self {
            Self::OakLog | Self::BirchLog | Self::SpruceLog | Self::JungleLog | Self::AcaciaLog => {
                &[PropertyKey::Axis]
            }
            Self::Furnace => &[PropertyKey::Facing, PropertyKey::Lit],
            Self::Chest => &[
                PropertyKey::Facing,
                PropertyKey::ChestType,
                PropertyKey::Waterlogged,
            ],
            Self::Leaves
            | Self::BirchLeaves
            | Self::SpruceLeaves
            | Self::JungleLeaves
            | Self::AcaciaLeaves => &[
                PropertyKey::Distance,
                PropertyKey::Persistent,
                PropertyKey::Waterlogged,
            ],
            Self::Water => &[PropertyKey::Level],
            Self::Farmland => &[PropertyKey::Moisture],
            Self::Wheat | Self::Potato | Self::Carrot | Self::SugarCane | Self::Cactus => {
                &[PropertyKey::Age]
            }
            Self::Door => &[
                PropertyKey::Facing,
                PropertyKey::Half,
                PropertyKey::Hinge,
                PropertyKey::Open,
            ],
            Self::Torch => &[PropertyKey::Mount],
            Self::Bed => &[PropertyKey::Part, PropertyKey::Facing],
            Self::SnowLayer => &[PropertyKey::Layers],
            Self::TallGrass | Self::LargeFern => &[PropertyKey::Half],
            _ => &[],
        }
    }

    pub const fn state_count(self) -> usize {
        if let Some(count) = super::arch_table::arch_state_count(self) {
            return count;
        }
        match self {
            Self::OakLog | Self::BirchLog | Self::SpruceLog | Self::JungleLog | Self::AcaciaLog => {
                3
            }
            Self::Furnace => 8,
            Self::Chest => 24,
            Self::Leaves
            | Self::BirchLeaves
            | Self::SpruceLeaves
            | Self::JungleLeaves
            | Self::AcaciaLeaves => 28,
            Self::Water | Self::Wheat | Self::Potato | Self::Carrot | Self::Bed => 8,
            Self::Farmland | Self::TallGrass | Self::LargeFern => 2,
            Self::Door => 32,
            Self::Torch => 5,
            Self::SnowLayer => 4,
            Self::SugarCane | Self::Cactus => 16,
            _ => 1,
        }
    }
}
