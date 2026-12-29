use domain::blocks::DyeColor;
use domain::items::{
    ITEM_ALLIUM, ITEM_ANVIL, ITEM_AZURE_BLUET, ITEM_BARREL, ITEM_BLACK_WOOL, ITEM_BLUE_ORCHID,
    ITEM_BLUE_WOOL, ITEM_BOOK, ITEM_BOOKSHELF, ITEM_BROWN_MUSHROOM, ITEM_BROWN_WOOL, ITEM_CACTUS,
    ITEM_CAMPFIRE, ITEM_COAL, ITEM_COAL_BLOCK, ITEM_COMPOSTER, ITEM_COPPER_BLOCK,
    ITEM_COPPER_INGOT, ITEM_CORNFLOWER, ITEM_CYAN_WOOL, ITEM_DANDELION, ITEM_DIAMOND,
    ITEM_DIAMOND_BLOCK, ITEM_ENCHANTING_TABLE, ITEM_GLOWSTONE, ITEM_GLOWSTONE_DUST,
    ITEM_GOLD_BLOCK, ITEM_GOLD_INGOT, ITEM_GRAY_WOOL, ITEM_GREEN_WOOL, ITEM_IRON_BLOCK,
    ITEM_IRON_INGOT, ITEM_IRON_NUGGET, ITEM_LANTERN, ITEM_LAPIS_BLOCK, ITEM_LAPIS_LAZULI,
    ITEM_LEATHER, ITEM_LIGHT_BLUE_WOOL, ITEM_LIGHT_GRAY_WOOL, ITEM_LIME_WOOL, ITEM_MAGENTA_WOOL,
    ITEM_OAK_PLANKS, ITEM_OAK_SIGN, ITEM_OAK_SLAB, ITEM_OBSIDIAN, ITEM_ORANGE_WOOL,
    ITEM_OXEYE_DAISY, ITEM_PAPER, ITEM_PINK_WOOL, ITEM_POPPY, ITEM_PURPLE_WOOL, ITEM_RED_WOOL,
    ITEM_REDSTONE, ITEM_REDSTONE_BLOCK, ITEM_SAND, ITEM_SANDSTONE, ITEM_STICK, ITEM_SUGAR_CANE,
    ITEM_TORCH, ITEM_WHITE_WOOL, ITEM_YELLOW_WOOL,
};

use super::recipes::{shaped, single};
use super::recipes_arch::empty_recipe;
use super::{CRAFTING_GRID_SLOTS, RecipePattern, TAG_ANY_LOG};

const fn pack3x3(input: u16, output: u16) -> RecipePattern {
    shaped(3, 3, [input; CRAFTING_GRID_SLOTS], output, 1, 0, true)
}

const fn dye_wool(a: u16, b: u16, output: u16, count: u8) -> RecipePattern {
    shaped(2, 1, [a, b, 0, 0, 0, 0, 0, 0, 0], output, count, 0, true)
}

const fn colored_bed(color: DyeColor) -> RecipePattern {
    let wool = color.wool_item();
    shaped(
        3,
        2,
        [
            wool,
            wool,
            wool,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            0,
            0,
        ],
        color.bed_item(),
        1,
        0,
        true,
    )
}

const FIXED_SURVIVAL_RECIPES: [RecipePattern; 43] = [
    shaped(
        2,
        2,
        [ITEM_SAND, ITEM_SAND, 0, ITEM_SAND, ITEM_SAND, 0, 0, 0, 0],
        ITEM_SANDSTONE,
        1,
        0,
        true,
    ),
    pack3x3(ITEM_COAL, ITEM_COAL_BLOCK),
    single(ITEM_COAL_BLOCK, ITEM_COAL, 9),
    pack3x3(ITEM_COPPER_INGOT, ITEM_COPPER_BLOCK),
    single(ITEM_COPPER_BLOCK, ITEM_COPPER_INGOT, 9),
    pack3x3(ITEM_GOLD_INGOT, ITEM_GOLD_BLOCK),
    single(ITEM_GOLD_BLOCK, ITEM_GOLD_INGOT, 9),
    pack3x3(ITEM_REDSTONE, ITEM_REDSTONE_BLOCK),
    single(ITEM_REDSTONE_BLOCK, ITEM_REDSTONE, 9),
    pack3x3(ITEM_LAPIS_LAZULI, ITEM_LAPIS_BLOCK),
    single(ITEM_LAPIS_BLOCK, ITEM_LAPIS_LAZULI, 9),
    pack3x3(ITEM_DIAMOND, ITEM_DIAMOND_BLOCK),
    single(ITEM_DIAMOND_BLOCK, ITEM_DIAMOND, 9),
    single(ITEM_IRON_INGOT, ITEM_IRON_NUGGET, 9),
    pack3x3(ITEM_IRON_NUGGET, ITEM_IRON_INGOT),
    shaped(
        3,
        3,
        [
            ITEM_IRON_NUGGET,
            ITEM_IRON_NUGGET,
            ITEM_IRON_NUGGET,
            ITEM_IRON_NUGGET,
            ITEM_TORCH,
            ITEM_IRON_NUGGET,
            ITEM_IRON_NUGGET,
            ITEM_IRON_NUGGET,
            ITEM_IRON_NUGGET,
        ],
        ITEM_LANTERN,
        1,
        0,
        true,
    ),
    shaped(
        3,
        3,
        [
            0,
            ITEM_STICK,
            0,
            ITEM_STICK,
            ITEM_COAL,
            ITEM_STICK,
            TAG_ANY_LOG,
            TAG_ANY_LOG,
            TAG_ANY_LOG,
        ],
        ITEM_CAMPFIRE,
        1,
        0,
        true,
    ),
    shaped(
        2,
        2,
        [
            ITEM_GLOWSTONE_DUST,
            ITEM_GLOWSTONE_DUST,
            0,
            ITEM_GLOWSTONE_DUST,
            ITEM_GLOWSTONE_DUST,
            0,
            0,
            0,
            0,
        ],
        ITEM_GLOWSTONE,
        1,
        0,
        true,
    ),
    shaped(
        3,
        1,
        [
            ITEM_SUGAR_CANE,
            ITEM_SUGAR_CANE,
            ITEM_SUGAR_CANE,
            0,
            0,
            0,
            0,
            0,
            0,
        ],
        ITEM_PAPER,
        3,
        0,
        true,
    ),
    shaped(
        2,
        2,
        [
            ITEM_PAPER,
            ITEM_PAPER,
            0,
            ITEM_PAPER,
            ITEM_LEATHER,
            0,
            0,
            0,
            0,
        ],
        ITEM_BOOK,
        1,
        0,
        true,
    ),
    shaped(
        3,
        3,
        [
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_BOOK,
            ITEM_BOOK,
            ITEM_BOOK,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
        ],
        ITEM_BOOKSHELF,
        1,
        0,
        true,
    ),
    shaped(
        3,
        3,
        [
            0,
            ITEM_BOOK,
            0,
            ITEM_DIAMOND,
            ITEM_OBSIDIAN,
            ITEM_DIAMOND,
            ITEM_OBSIDIAN,
            ITEM_OBSIDIAN,
            ITEM_OBSIDIAN,
        ],
        ITEM_ENCHANTING_TABLE,
        1,
        0,
        true,
    ),
    shaped(
        3,
        3,
        [
            ITEM_IRON_BLOCK,
            ITEM_IRON_BLOCK,
            ITEM_IRON_BLOCK,
            0,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
        ],
        ITEM_ANVIL,
        1,
        0,
        true,
    ),
    shaped(
        3,
        3,
        [
            ITEM_OAK_PLANKS,
            ITEM_OAK_SLAB,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_SLAB,
            ITEM_OAK_PLANKS,
        ],
        ITEM_BARREL,
        1,
        0,
        true,
    ),
    shaped(
        3,
        3,
        [
            ITEM_OAK_SLAB,
            0,
            ITEM_OAK_SLAB,
            ITEM_OAK_SLAB,
            0,
            ITEM_OAK_SLAB,
            ITEM_OAK_SLAB,
            ITEM_OAK_SLAB,
            ITEM_OAK_SLAB,
        ],
        ITEM_COMPOSTER,
        1,
        0,
        true,
    ),
    shaped(
        3,
        3,
        [
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            ITEM_STICK,
            0,
        ],
        ITEM_OAK_SIGN,
        3,
        0,
        true,
    ),
    dye_wool(ITEM_WHITE_WOOL, ITEM_DANDELION, ITEM_YELLOW_WOOL, 1),
    dye_wool(ITEM_WHITE_WOOL, ITEM_POPPY, ITEM_RED_WOOL, 1),
    dye_wool(ITEM_WHITE_WOOL, ITEM_BLUE_ORCHID, ITEM_LIGHT_BLUE_WOOL, 1),
    dye_wool(ITEM_WHITE_WOOL, ITEM_ALLIUM, ITEM_MAGENTA_WOOL, 1),
    dye_wool(ITEM_WHITE_WOOL, ITEM_AZURE_BLUET, ITEM_LIGHT_GRAY_WOOL, 1),
    dye_wool(ITEM_WHITE_WOOL, ITEM_OXEYE_DAISY, ITEM_LIGHT_GRAY_WOOL, 1),
    dye_wool(ITEM_WHITE_WOOL, ITEM_CORNFLOWER, ITEM_BLUE_WOOL, 1),
    dye_wool(ITEM_WHITE_WOOL, ITEM_LAPIS_LAZULI, ITEM_BLUE_WOOL, 1),
    dye_wool(ITEM_WHITE_WOOL, ITEM_CACTUS, ITEM_GREEN_WOOL, 1),
    dye_wool(ITEM_WHITE_WOOL, ITEM_COAL, ITEM_BLACK_WOOL, 1),
    dye_wool(ITEM_WHITE_WOOL, ITEM_BROWN_MUSHROOM, ITEM_BROWN_WOOL, 1),
    dye_wool(ITEM_RED_WOOL, ITEM_YELLOW_WOOL, ITEM_ORANGE_WOOL, 2),
    dye_wool(ITEM_GREEN_WOOL, ITEM_WHITE_WOOL, ITEM_LIME_WOOL, 2),
    dye_wool(ITEM_RED_WOOL, ITEM_WHITE_WOOL, ITEM_PINK_WOOL, 2),
    dye_wool(ITEM_BLACK_WOOL, ITEM_WHITE_WOOL, ITEM_GRAY_WOOL, 2),
    dye_wool(ITEM_BLUE_WOOL, ITEM_GREEN_WOOL, ITEM_CYAN_WOOL, 2),
    dye_wool(ITEM_BLUE_WOOL, ITEM_RED_WOOL, ITEM_PURPLE_WOOL, 2),
];

pub(super) const SURVIVAL_RECIPE_COUNT: usize =
    FIXED_SURVIVAL_RECIPES.len() + DyeColor::NON_WHITE.len();

const fn build_survival_recipes() -> [RecipePattern; SURVIVAL_RECIPE_COUNT] {
    let mut out = [empty_recipe(); SURVIVAL_RECIPE_COUNT];
    let mut i = 0;
    while i < FIXED_SURVIVAL_RECIPES.len() {
        out[i] = FIXED_SURVIVAL_RECIPES[i];
        i += 1;
    }
    let mut c = 0;
    while c < DyeColor::NON_WHITE.len() {
        out[FIXED_SURVIVAL_RECIPES.len() + c] = colored_bed(DyeColor::NON_WHITE[c]);
        c += 1;
    }
    out
}

pub(super) const SURVIVAL_RECIPES: [RecipePattern; SURVIVAL_RECIPE_COUNT] =
    build_survival_recipes();
