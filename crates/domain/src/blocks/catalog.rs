use super::props::PropertyKey;
use super::state::BlockState;
use super::types::BlockId;
use super::wood::WoodSpecies;

impl BlockId {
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
            Self::Lava => "lava",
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
            Self::Obsidian => "obsidian",
            Self::Basalt => "basalt",
            Self::SoulSoil => "soul_soil",
            Self::BlueIce => "blue_ice",
            Self::Fire => "fire",
            Self::Sandstone => "sandstone",
            Self::CoalBlock => "coal_block",
            Self::CopperBlock => "copper_block",
            Self::GoldBlock => "gold_block",
            Self::RedstoneBlock => "redstone_block",
            Self::LapisBlock => "lapis_block",
            Self::DiamondBlock => "diamond_block",
            Self::Glowstone => "glowstone",
            Self::EnchantingTable => "enchanting_table",
            Self::Bookshelf => "bookshelf",
            Self::Lantern => "lantern",
            Self::Campfire => "campfire",
            Self::OrangeWool => "orange_wool",
            Self::MagentaWool => "magenta_wool",
            Self::LightBlueWool => "light_blue_wool",
            Self::YellowWool => "yellow_wool",
            Self::LimeWool => "lime_wool",
            Self::PinkWool => "pink_wool",
            Self::GrayWool => "gray_wool",
            Self::LightGrayWool => "light_gray_wool",
            Self::CyanWool => "cyan_wool",
            Self::PurpleWool => "purple_wool",
            Self::BlueWool => "blue_wool",
            Self::BrownWool => "brown_wool",
            Self::GreenWool => "green_wool",
            Self::RedWool => "red_wool",
            Self::BlackWool => "black_wool",
            Self::OrangeBed => "orange_bed",
            Self::MagentaBed => "magenta_bed",
            Self::LightBlueBed => "light_blue_bed",
            Self::YellowBed => "yellow_bed",
            Self::LimeBed => "lime_bed",
            Self::PinkBed => "pink_bed",
            Self::GrayBed => "gray_bed",
            Self::LightGrayBed => "light_gray_bed",
            Self::CyanBed => "cyan_bed",
            Self::PurpleBed => "purple_bed",
            Self::BlueBed => "blue_bed",
            Self::BrownBed => "brown_bed",
            Self::GreenBed => "green_bed",
            Self::RedBed => "red_bed",
            Self::BlackBed => "black_bed",
            Self::Anvil => "anvil",
            Self::ChippedAnvil => "chipped_anvil",
            Self::DamagedAnvil => "damaged_anvil",
            Self::Barrel => "barrel",
            Self::Composter => "composter",
            Self::OakSign => "oak_sign",
            Self::OakWallSign => "oak_wall_sign",
            Self::RedSand => "red_sand",
            Self::WhiteConcretePowder => "white_concrete_powder",
            Self::WhiteConcrete => "white_concrete",
            Self::DragonEgg => "dragon_egg",
            Self::PointedDripstone => "pointed_dripstone",
            Self::SoulFire => "soul_fire",
            Self::Netherrack => "netherrack",
            Self::Tnt => "tnt",
            Self::RedstoneTorch => "redstone_torch",
            Self::SeaLantern => "sea_lantern",
            Self::JackOLantern => "jack_o_lantern",
            Self::SoulTorch => "soul_torch",
            Self::SoulLantern => "soul_lantern",
            Self::SoulCampfire => "soul_campfire",
            Self::RedstoneLamp => "redstone_lamp",
            Self::Shroomlight => "shroomlight",
            Self::MagmaBlock => "magma_block",
            Self::CryingObsidian => "crying_obsidian",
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
        if let Some(keys) = super::survival_table::survival_property_keys(self) {
            return keys;
        }
        if let Some(keys) = super::gravity::gravity_property_keys(self) {
            return keys;
        }
        if let Some(keys) = super::luminous::luminous_property_keys(self) {
            return keys;
        }
        match self {
            Self::OakLog
            | Self::BirchLog
            | Self::SpruceLog
            | Self::JungleLog
            | Self::AcaciaLog
            | Self::Basalt => &[PropertyKey::Axis],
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
            Self::Water | Self::Lava => &[PropertyKey::Level],
            Self::Farmland => &[PropertyKey::Moisture],
            Self::Wheat
            | Self::Potato
            | Self::Carrot
            | Self::SugarCane
            | Self::Cactus
            | Self::Fire => &[PropertyKey::Age],
            Self::Door => &[
                PropertyKey::Facing,
                PropertyKey::Half,
                PropertyKey::Hinge,
                PropertyKey::Open,
            ],
            Self::Torch => &[PropertyKey::Mount],
            Self::SnowLayer => &[PropertyKey::Layers],
            Self::TallGrass | Self::LargeFern => &[PropertyKey::Half],
            _ => &[],
        }
    }

    pub const fn state_count(self) -> usize {
        if let Some(count) = super::arch_table::arch_state_count(self) {
            return count;
        }
        if let Some(count) = super::survival_table::survival_state_count(self) {
            return count;
        }
        if let Some(count) = super::gravity::gravity_state_count(self) {
            return count;
        }
        if let Some(count) = super::luminous::luminous_state_count(self) {
            return count;
        }
        match self {
            Self::OakLog
            | Self::BirchLog
            | Self::SpruceLog
            | Self::JungleLog
            | Self::AcaciaLog
            | Self::Basalt => 3,
            Self::Furnace => 8,
            Self::Chest => 24,
            Self::Leaves
            | Self::BirchLeaves
            | Self::SpruceLeaves
            | Self::JungleLeaves
            | Self::AcaciaLeaves => 28,
            Self::Water | Self::Lava | Self::Wheat | Self::Potato | Self::Carrot => 8,
            Self::Farmland | Self::TallGrass | Self::LargeFern => 2,
            Self::Door => 32,
            Self::Torch => 5,
            Self::SnowLayer => 4,
            Self::SugarCane | Self::Cactus | Self::Fire => 16,
            _ => 1,
        }
    }
}
