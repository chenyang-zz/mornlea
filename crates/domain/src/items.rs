use crate::blocks::DyeColor;
use crate::identity::DomainError;

pub const HOTBAR_SLOTS: usize = crate::HotbarSlot::COUNT as usize;
pub const BACKPACK_SLOTS: usize = 27;
pub const INVENTORY_SLOTS: usize = HOTBAR_SLOTS + BACKPACK_SLOTS;
pub const MAX_STACK_COUNT: u8 = 64;

pub const ITEM_NONE: u16 = 0;
pub const ITEM_STONE: u16 = 1;
pub const ITEM_DIRT: u16 = 2;
pub const ITEM_GRASS: u16 = 3;
pub const ITEM_STONE_BRICK: u16 = 4;
pub const ITEM_COAL: u16 = 5;
pub const ITEM_RAW_IRON: u16 = 6;
pub const ITEM_IRON_INGOT: u16 = 7;
pub const ITEM_FURNACE: u16 = 8;
pub const ITEM_IRON_BLOCK: u16 = 9;
pub const ITEM_STONE_PICKAXE: u16 = 10;
pub const ITEM_IRON_PICKAXE: u16 = 11;
pub const ITEM_BROKEN_STONE_PICKAXE: u16 = 12;
pub const ITEM_BROKEN_IRON_PICKAXE: u16 = 13;
pub const ITEM_CHEST: u16 = 14;
pub const ITEM_LIGHT_BLOCK: u16 = 15;
pub const ITEM_COBBLESTONE: u16 = 16;
pub const ITEM_SMOOTH_STONE: u16 = 17;
pub const ITEM_SAND: u16 = 18;
pub const ITEM_GRAVEL: u16 = 19;
pub const ITEM_OAK_LOG: u16 = 20;
pub const ITEM_OAK_PLANKS: u16 = 21;
pub const ITEM_LEAVES: u16 = 22;
pub const ITEM_GLASS: u16 = 23;
pub const ITEM_BRICK: u16 = 24;
pub const ITEM_WHITE_WOOL: u16 = 25;
pub const ITEM_ROOF_TILE: u16 = 26;
pub const ITEM_CLAY: u16 = 27;
pub const ITEM_SNOW_BLOCK: u16 = 28;
pub const ITEM_MOSSY_COBBLESTONE: u16 = 29;
pub const ITEM_STONE_HOE: u16 = 30;
pub const ITEM_IRON_HOE: u16 = 31;
pub const ITEM_BROKEN_STONE_HOE: u16 = 32;
pub const ITEM_BROKEN_IRON_HOE: u16 = 33;
pub const ITEM_WHEAT_SEEDS: u16 = 34;
pub const ITEM_WHEAT: u16 = 35;
pub const ITEM_BREAD: u16 = 36;
pub const ITEM_STICK: u16 = 37;
pub const ITEM_WORKBENCH: u16 = 38;
pub const ITEM_BONE_MEAL: u16 = 39;
pub const ITEM_POTATO: u16 = 40;
pub const ITEM_CARROT: u16 = 41;
pub const ITEM_POISONOUS_POTATO: u16 = 42;
pub const ITEM_DOOR: u16 = 43;
pub const ITEM_TORCH: u16 = 44;
pub const ITEM_ROTTEN_FLESH: u16 = 45;
pub const ITEM_BED: u16 = 46;
pub const ITEM_WOODEN_SWORD: u16 = 47;
pub const ITEM_STONE_SWORD: u16 = 48;
pub const ITEM_IRON_SWORD: u16 = 49;
pub const ITEM_BROKEN_WOODEN_SWORD: u16 = 50;
pub const ITEM_BROKEN_STONE_SWORD: u16 = 51;
pub const ITEM_BROKEN_IRON_SWORD: u16 = 52;
pub const ITEM_RAW_BEEF: u16 = 53;
pub const ITEM_COOKED_BEEF: u16 = 54;
pub const ITEM_EMPTY_BUCKET: u16 = 55;
pub const ITEM_WATER_BUCKET: u16 = 56;
pub const ITEM_SAPLING: u16 = 57;
pub const ITEM_IRON_HELMET: u16 = 58;
pub const ITEM_IRON_CHESTPLATE: u16 = 59;
pub const ITEM_IRON_LEGGINGS: u16 = 60;
pub const ITEM_IRON_BOOTS: u16 = 61;
pub const ITEM_BOW: u16 = 62;
pub const ITEM_ARROW: u16 = 63;
pub const ITEM_BONE: u16 = 64;
pub const ITEM_BROKEN_BOW: u16 = 65;
pub const ITEM_STONE_SHOVEL: u16 = 66;
pub const ITEM_IRON_SHOVEL: u16 = 67;
pub const ITEM_BROKEN_STONE_SHOVEL: u16 = 68;
pub const ITEM_BROKEN_IRON_SHOVEL: u16 = 69;
pub const ITEM_SHEARS: u16 = 70;
pub const ITEM_BROKEN_SHEARS: u16 = 71;
pub const ITEM_FLINT: u16 = 72;
pub const ITEM_FEATHER: u16 = 73;
pub const ITEM_DEEPSLATE: u16 = 74;
pub const ITEM_COBBLED_DEEPSLATE: u16 = 75;
pub const ITEM_RAW_COPPER: u16 = 76;
pub const ITEM_COPPER_INGOT: u16 = 77;
pub const ITEM_RAW_GOLD: u16 = 78;
pub const ITEM_GOLD_INGOT: u16 = 79;
pub const ITEM_REDSTONE: u16 = 80;
pub const ITEM_LAPIS_LAZULI: u16 = 81;
pub const ITEM_DIAMOND: u16 = 82;
pub const ITEM_BIRCH_LOG: u16 = 83;
pub const ITEM_SPRUCE_LOG: u16 = 84;
pub const ITEM_JUNGLE_LOG: u16 = 85;
pub const ITEM_ACACIA_LOG: u16 = 86;
pub const ITEM_BIRCH_PLANKS: u16 = 87;
pub const ITEM_SPRUCE_PLANKS: u16 = 88;
pub const ITEM_JUNGLE_PLANKS: u16 = 89;
pub const ITEM_ACACIA_PLANKS: u16 = 90;
pub const ITEM_BIRCH_LEAVES: u16 = 91;
pub const ITEM_SPRUCE_LEAVES: u16 = 92;
pub const ITEM_JUNGLE_LEAVES: u16 = 93;
pub const ITEM_ACACIA_LEAVES: u16 = 94;
pub const ITEM_BIRCH_SAPLING: u16 = 95;
pub const ITEM_SPRUCE_SAPLING: u16 = 96;
pub const ITEM_JUNGLE_SAPLING: u16 = 97;
pub const ITEM_ACACIA_SAPLING: u16 = 98;
pub const ITEM_DANDELION: u16 = 99;
pub const ITEM_POPPY: u16 = 100;
pub const ITEM_BLUE_ORCHID: u16 = 101;
pub const ITEM_ALLIUM: u16 = 102;
pub const ITEM_AZURE_BLUET: u16 = 103;
pub const ITEM_OXEYE_DAISY: u16 = 104;
pub const ITEM_CORNFLOWER: u16 = 105;
pub const ITEM_LILY_OF_THE_VALLEY: u16 = 106;
pub const ITEM_FERN: u16 = 107;
pub const ITEM_SUGAR_CANE: u16 = 108;
pub const ITEM_CACTUS: u16 = 109;
pub const ITEM_BROWN_MUSHROOM: u16 = 110;
pub const ITEM_RED_MUSHROOM: u16 = 111;
pub const ITEM_PUMPKIN: u16 = 112;
pub const ITEM_MELON: u16 = 113;
pub const ITEM_MELON_SLICE: u16 = 114;
pub const ITEM_OAK_STAIRS: u16 = 115;
pub const ITEM_COBBLESTONE_STAIRS: u16 = 116;
pub const ITEM_OAK_SLAB: u16 = 117;
pub const ITEM_COBBLESTONE_SLAB: u16 = 118;
pub const ITEM_OAK_FENCE: u16 = 119;
pub const ITEM_OAK_FENCE_GATE: u16 = 120;
pub const ITEM_OAK_TRAPDOOR: u16 = 121;
pub const ITEM_LADDER: u16 = 122;
pub const ITEM_COBBLESTONE_WALL: u16 = 123;
pub const ITEM_GLASS_PANE: u16 = 124;
pub const ITEM_IRON_BARS: u16 = 125;
pub const ITEM_WHITE_CARPET: u16 = 126;
pub const ITEM_LAVA_BUCKET: u16 = 127;
pub const ITEM_OBSIDIAN: u16 = 128;
pub const ITEM_BASALT: u16 = 129;
pub const ITEM_SOUL_SOIL: u16 = 130;
pub const ITEM_BLUE_ICE: u16 = 131;
pub const ITEM_SANDSTONE: u16 = 132;
pub const ITEM_COAL_BLOCK: u16 = 133;
pub const ITEM_COPPER_BLOCK: u16 = 134;
pub const ITEM_GOLD_BLOCK: u16 = 135;
pub const ITEM_REDSTONE_BLOCK: u16 = 136;
pub const ITEM_LAPIS_BLOCK: u16 = 137;
pub const ITEM_DIAMOND_BLOCK: u16 = 138;
pub const ITEM_IRON_NUGGET: u16 = 139;
pub const ITEM_LANTERN: u16 = 140;
pub const ITEM_CAMPFIRE: u16 = 141;
pub const ITEM_GLOWSTONE: u16 = 142;
pub const ITEM_GLOWSTONE_DUST: u16 = 143;
pub const ITEM_ORANGE_WOOL: u16 = 144;
pub const ITEM_MAGENTA_WOOL: u16 = 145;
pub const ITEM_LIGHT_BLUE_WOOL: u16 = 146;
pub const ITEM_YELLOW_WOOL: u16 = 147;
pub const ITEM_LIME_WOOL: u16 = 148;
pub const ITEM_PINK_WOOL: u16 = 149;
pub const ITEM_GRAY_WOOL: u16 = 150;
pub const ITEM_LIGHT_GRAY_WOOL: u16 = 151;
pub const ITEM_CYAN_WOOL: u16 = 152;
pub const ITEM_PURPLE_WOOL: u16 = 153;
pub const ITEM_BLUE_WOOL: u16 = 154;
pub const ITEM_BROWN_WOOL: u16 = 155;
pub const ITEM_GREEN_WOOL: u16 = 156;
pub const ITEM_RED_WOOL: u16 = 157;
pub const ITEM_BLACK_WOOL: u16 = 158;
pub const ITEM_ORANGE_BED: u16 = 159;
pub const ITEM_MAGENTA_BED: u16 = 160;
pub const ITEM_LIGHT_BLUE_BED: u16 = 161;
pub const ITEM_YELLOW_BED: u16 = 162;
pub const ITEM_LIME_BED: u16 = 163;
pub const ITEM_PINK_BED: u16 = 164;
pub const ITEM_GRAY_BED: u16 = 165;
pub const ITEM_LIGHT_GRAY_BED: u16 = 166;
pub const ITEM_CYAN_BED: u16 = 167;
pub const ITEM_PURPLE_BED: u16 = 168;
pub const ITEM_BLUE_BED: u16 = 169;
pub const ITEM_BROWN_BED: u16 = 170;
pub const ITEM_GREEN_BED: u16 = 171;
pub const ITEM_RED_BED: u16 = 172;
pub const ITEM_BLACK_BED: u16 = 173;
pub const ITEM_ANVIL: u16 = 174;
pub const ITEM_CHIPPED_ANVIL: u16 = 175;
pub const ITEM_DAMAGED_ANVIL: u16 = 176;
pub const ITEM_ENCHANTING_TABLE: u16 = 177;
pub const ITEM_BOOKSHELF: u16 = 178;
pub const ITEM_PAPER: u16 = 179;
pub const ITEM_LEATHER: u16 = 180;
pub const ITEM_BOOK: u16 = 181;
pub const ITEM_BARREL: u16 = 182;
pub const ITEM_COMPOSTER: u16 = 183;
pub const ITEM_OAK_SIGN: u16 = 184;
pub const ITEM_RED_SAND: u16 = 185;
pub const ITEM_WHITE_CONCRETE_POWDER: u16 = 186;
pub const ITEM_WHITE_CONCRETE: u16 = 187;
pub const ITEM_DRAGON_EGG: u16 = 188;
pub const ITEM_POINTED_DRIPSTONE: u16 = 189;
pub const ITEM_APPLE: u16 = 190;
pub const ITEM_FLINT_AND_STEEL: u16 = 191;
pub const ITEM_NETHERRACK: u16 = 192;
pub const ITEM_TNT: u16 = 193;
pub const ITEM_GUNPOWDER: u16 = 194;
pub const ITEM_REDSTONE_TORCH: u16 = 195;
pub const ITEM_SEA_LANTERN: u16 = 196;
pub const ITEM_JACK_O_LANTERN: u16 = 197;
pub const ITEM_SOUL_TORCH: u16 = 198;
pub const ITEM_SOUL_LANTERN: u16 = 199;
pub const ITEM_SOUL_CAMPFIRE: u16 = 200;
pub const ITEM_REDSTONE_LAMP: u16 = 201;
pub const ITEM_SHROOMLIGHT: u16 = 202;
pub const ITEM_MAGMA_BLOCK: u16 = 203;
pub const ITEM_CRYING_OBSIDIAN: u16 = 204;
pub const ITEM_ID_MAX: u16 = 205;

const SINGLE_COUNT_ITEMS: [u16; 30] = [
    ITEM_STONE_PICKAXE,
    ITEM_IRON_PICKAXE,
    ITEM_BROKEN_STONE_PICKAXE,
    ITEM_BROKEN_IRON_PICKAXE,
    ITEM_STONE_HOE,
    ITEM_IRON_HOE,
    ITEM_BROKEN_STONE_HOE,
    ITEM_BROKEN_IRON_HOE,
    ITEM_WOODEN_SWORD,
    ITEM_STONE_SWORD,
    ITEM_IRON_SWORD,
    ITEM_BROKEN_WOODEN_SWORD,
    ITEM_BROKEN_STONE_SWORD,
    ITEM_BROKEN_IRON_SWORD,
    ITEM_EMPTY_BUCKET,
    ITEM_WATER_BUCKET,
    ITEM_LAVA_BUCKET,
    ITEM_IRON_HELMET,
    ITEM_IRON_CHESTPLATE,
    ITEM_IRON_LEGGINGS,
    ITEM_IRON_BOOTS,
    ITEM_BOW,
    ITEM_BROKEN_BOW,
    ITEM_STONE_SHOVEL,
    ITEM_IRON_SHOVEL,
    ITEM_BROKEN_STONE_SHOVEL,
    ITEM_BROKEN_IRON_SHOVEL,
    ITEM_SHEARS,
    ITEM_BROKEN_SHEARS,
    ITEM_FLINT_AND_STEEL,
];

const SIXTEEN_COUNT_ITEMS: [u16; 1] = [ITEM_OAK_SIGN];

const DURABILITY_MAXIMA: [(u16, u16); 16] = [
    (ITEM_STONE_PICKAXE, 131),
    (ITEM_IRON_PICKAXE, 250),
    (ITEM_STONE_HOE, 131),
    (ITEM_IRON_HOE, 250),
    (ITEM_WOODEN_SWORD, 59),
    (ITEM_STONE_SWORD, 131),
    (ITEM_IRON_SWORD, 250),
    (ITEM_IRON_HELMET, 165),
    (ITEM_IRON_CHESTPLATE, 240),
    (ITEM_IRON_LEGGINGS, 225),
    (ITEM_IRON_BOOTS, 195),
    (ITEM_BOW, 384),
    (ITEM_STONE_SHOVEL, 131),
    (ITEM_IRON_SHOVEL, 250),
    (ITEM_SHEARS, 238),
    (ITEM_FLINT_AND_STEEL, 64),
];

pub const ARMOR_SLOTS: usize = 4;
pub const MAX_ARMOR_POINTS: u8 = 20;
pub const FURNACE_SMELT_TICKS: u8 = 200;
pub const MAX_FURNACE_BURN_TICKS: u16 = 1600;

const SMELTING_INPUTS: [(u16, u16); 9] = [
    (ITEM_RAW_IRON, ITEM_IRON_INGOT),
    (ITEM_SAND, ITEM_GLASS),
    (ITEM_CLAY, ITEM_BRICK),
    (ITEM_RAW_BEEF, ITEM_COOKED_BEEF),
    (ITEM_COBBLESTONE, ITEM_STONE),
    (ITEM_STONE, ITEM_SMOOTH_STONE),
    (ITEM_COBBLED_DEEPSLATE, ITEM_DEEPSLATE),
    (ITEM_RAW_COPPER, ITEM_COPPER_INGOT),
    (ITEM_RAW_GOLD, ITEM_GOLD_INGOT),
];

const FURNACE_FUELS: [(u16, u16); 41] = [
    (ITEM_COAL, 1600),
    (ITEM_OAK_LOG, 300),
    (ITEM_BIRCH_LOG, 300),
    (ITEM_SPRUCE_LOG, 300),
    (ITEM_JUNGLE_LOG, 300),
    (ITEM_ACACIA_LOG, 300),
    (ITEM_OAK_PLANKS, 300),
    (ITEM_BIRCH_PLANKS, 300),
    (ITEM_SPRUCE_PLANKS, 300),
    (ITEM_JUNGLE_PLANKS, 300),
    (ITEM_ACACIA_PLANKS, 300),
    (ITEM_WORKBENCH, 300),
    (ITEM_CHEST, 300),
    (ITEM_BOOKSHELF, 300),
    (ITEM_BARREL, 300),
    (ITEM_COMPOSTER, 300),
    (ITEM_DOOR, 200),
    (ITEM_WOODEN_SWORD, 200),
    (ITEM_OAK_SIGN, 200),
    (ITEM_STICK, 100),
    (ITEM_SAPLING, 100),
    (ITEM_BIRCH_SAPLING, 100),
    (ITEM_SPRUCE_SAPLING, 100),
    (ITEM_JUNGLE_SAPLING, 100),
    (ITEM_ACACIA_SAPLING, 100),
    (ITEM_WHITE_WOOL, 100),
    (ITEM_ORANGE_WOOL, 100),
    (ITEM_MAGENTA_WOOL, 100),
    (ITEM_LIGHT_BLUE_WOOL, 100),
    (ITEM_YELLOW_WOOL, 100),
    (ITEM_LIME_WOOL, 100),
    (ITEM_PINK_WOOL, 100),
    (ITEM_GRAY_WOOL, 100),
    (ITEM_LIGHT_GRAY_WOOL, 100),
    (ITEM_CYAN_WOOL, 100),
    (ITEM_PURPLE_WOOL, 100),
    (ITEM_BLUE_WOOL, 100),
    (ITEM_BROWN_WOOL, 100),
    (ITEM_GREEN_WOOL, 100),
    (ITEM_RED_WOOL, 100),
    (ITEM_BLACK_WOOL, 100),
];

pub const fn is_planks(item: u16) -> bool {
    matches!(
        item,
        ITEM_OAK_PLANKS
            | ITEM_BIRCH_PLANKS
            | ITEM_SPRUCE_PLANKS
            | ITEM_JUNGLE_PLANKS
            | ITEM_ACACIA_PLANKS
    )
}

pub const fn is_log(item: u16) -> bool {
    matches!(
        item,
        ITEM_OAK_LOG | ITEM_BIRCH_LOG | ITEM_SPRUCE_LOG | ITEM_JUNGLE_LOG | ITEM_ACACIA_LOG
    )
}

pub const fn is_wool(item: u16) -> bool {
    DyeColor::from_wool_item(item).is_some()
}

pub const fn is_bed(item: u16) -> bool {
    DyeColor::from_bed_item(item).is_some()
}

pub fn fuel_burn_ticks(item: u16) -> Option<u16> {
    FURNACE_FUELS
        .iter()
        .find(|(id, _)| *id == item)
        .map(|(_, ticks)| *ticks)
}

pub fn is_furnace_fuel(item: u16) -> bool {
    fuel_burn_ticks(item).is_some()
}

pub fn armor_slot_for_item(item: u16) -> Option<(usize, u8)> {
    match item {
        ITEM_IRON_HELMET => Some((0, 2)),
        ITEM_IRON_CHESTPLATE => Some((1, 6)),
        ITEM_IRON_LEGGINGS => Some((2, 5)),
        ITEM_IRON_BOOTS => Some((3, 2)),
        _ => None,
    }
}

/// Returns the armor toughness contributed by one piece, or `0.0` for non-armor items.
pub fn armor_toughness_for_item(item: u16) -> f32 {
    match item {
        ITEM_IRON_HELMET | ITEM_IRON_CHESTPLATE | ITEM_IRON_LEGGINGS | ITEM_IRON_BOOTS => 0.0,
        _ => 0.0,
    }
}

pub fn is_repairable(item: u16) -> bool {
    durability_max(item).is_some()
}

/// Returns the per-slot count limit, or `None` for an unregistered item.
pub fn item_stack_limit(item: u16) -> Option<u8> {
    if item == ITEM_NONE || item >= ITEM_ID_MAX {
        return None;
    }
    Some(if SINGLE_COUNT_ITEMS.contains(&item) {
        1
    } else if SIXTEEN_COUNT_ITEMS.contains(&item) {
        16
    } else {
        MAX_STACK_COUNT
    })
}

/// Returns the durability maximum, or `None` for nondurable or unregistered items.
pub fn durability_max(item: u16) -> Option<u16> {
    DURABILITY_MAXIMA
        .iter()
        .find(|(id, _)| *id == item)
        .map(|(_, max)| *max)
}

pub fn smelting_output(item: u16) -> Option<u16> {
    SMELTING_INPUTS
        .iter()
        .find(|(input, _)| *input == item)
        .map(|(_, output)| *output)
}

pub fn is_smelting_product(item: u16) -> bool {
    SMELTING_INPUTS.iter().any(|(_, output)| *output == item)
}

/// Ordinary inventory, crafting, container, or drop slot stack; all-zero is empty.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemStack {
    item: u16,
    count: u8,
    durability: u16,
}

impl ItemStack {
    pub const EMPTY: Self = Self {
        item: ITEM_NONE,
        count: 0,
        durability: 0,
    };

    /// Rejects unregistered items, out-of-range counts, and invalid durability for durable or nondurable items.
    pub fn try_new(item: u16, count: u8, durability: u16) -> Result<Self, DomainError> {
        if item == ITEM_NONE {
            if count == 0 && durability == 0 {
                return Ok(Self::EMPTY);
            }
            if count != 0 {
                return Err(DomainError::InvalidCount);
            }
            return Err(DomainError::InvalidDurability);
        }
        let limit = item_stack_limit(item).ok_or(DomainError::InvalidItem)?;
        if count == 0 || count > limit {
            return Err(DomainError::InvalidCount);
        }
        match durability_max(item) {
            Some(max) if (1..=max).contains(&durability) => Ok(Self {
                item,
                count,
                durability,
            }),
            Some(_) => Err(DomainError::InvalidDurability),
            None if durability == 0 => Ok(Self {
                item,
                count,
                durability,
            }),
            None => Err(DomainError::InvalidDurability),
        }
    }

    pub fn item(self) -> u16 {
        self.item
    }

    pub fn count(self) -> u8 {
        self.count
    }

    pub fn durability(self) -> u16 {
        self.durability
    }
}
