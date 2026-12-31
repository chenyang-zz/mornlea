use super::*;
use domain::items::{
    ITEM_ACACIA_LOG, ITEM_ACACIA_PLANKS, ITEM_BIRCH_LOG, ITEM_BIRCH_PLANKS, ITEM_COBBLED_DEEPSLATE,
    ITEM_FLINT_AND_STEEL, ITEM_GRAVEL, ITEM_GUNPOWDER, ITEM_JUNGLE_LOG, ITEM_JUNGLE_PLANKS,
    ITEM_MELON, ITEM_MELON_SLICE, ITEM_SAND, ITEM_SPRUCE_LOG, ITEM_SPRUCE_PLANKS, ITEM_TNT,
    ITEM_WHITE_CONCRETE_POWDER, ITEM_WHITE_WOOL,
};

pub(super) const fn shaped(
    width: usize,
    height: usize,
    cells: [u16; CRAFTING_GRID_SLOTS],
    item: u16,
    count: u8,
    durability: u16,
    mirror: bool,
) -> RecipePattern {
    RecipePattern {
        width,
        height,
        cells,
        output: RecipeOutput::plain(item, count, durability),
        mirror,
    }
}

pub(super) const fn single(input: u16, item: u16, count: u8) -> RecipePattern {
    shaped(1, 1, [input, 0, 0, 0, 0, 0, 0, 0, 0], item, count, 0, true)
}

const fn ring(edge: u16, item: u16) -> RecipePattern {
    shaped(
        3,
        3,
        [edge, edge, edge, edge, 0, edge, edge, edge, edge],
        item,
        1,
        0,
        true,
    )
}

pub(super) const fn pickaxe(head: u16, item: u16, durability: u16) -> RecipePattern {
    shaped(
        3,
        3,
        [head, head, head, 0, ITEM_STICK, 0, 0, ITEM_STICK, 0],
        item,
        1,
        durability,
        false,
    )
}

pub(super) const fn hoe(head: u16, item: u16, durability: u16) -> RecipePattern {
    shaped(
        2,
        3,
        [head, head, 0, 0, ITEM_STICK, 0, 0, ITEM_STICK, 0],
        item,
        1,
        durability,
        true,
    )
}

pub(super) const fn sword(blade: u16, item: u16, durability: u16) -> RecipePattern {
    shaped(
        1,
        3,
        [blade, 0, 0, blade, 0, 0, ITEM_STICK, 0, 0],
        item,
        1,
        durability,
        true,
    )
}

pub(super) const fn shovel(head: u16, item: u16, durability: u16) -> RecipePattern {
    shaped(
        1,
        3,
        [head, 0, 0, ITEM_STICK, 0, 0, ITEM_STICK, 0, 0],
        item,
        1,
        durability,
        true,
    )
}

const _: u16 = ITEM_NONE;

const BASE_RECIPES: [RecipePattern; 48] = [
    shaped(
        2,
        2,
        [
            ITEM_STONE, ITEM_STONE, 0, ITEM_STONE, ITEM_STONE, 0, 0, 0, 0,
        ],
        ITEM_STONE_BRICK,
        4,
        0,
        true,
    ),
    ring(ITEM_COBBLESTONE, ITEM_FURNACE),
    shaped(
        3,
        3,
        [ITEM_IRON_INGOT; CRAFTING_GRID_SLOTS],
        ITEM_IRON_BLOCK,
        1,
        0,
        true,
    ),
    pickaxe(ITEM_COBBLESTONE, ITEM_STONE_PICKAXE, 131),
    pickaxe(ITEM_IRON_INGOT, ITEM_IRON_PICKAXE, 250),
    ring(ITEM_OAK_PLANKS, ITEM_CHEST),
    single(ITEM_OAK_LOG, ITEM_OAK_PLANKS, 4),
    shaped(
        2,
        2,
        [
            ITEM_GLASS, ITEM_GLASS, 0, ITEM_GLASS, ITEM_GLASS, 0, 0, 0, 0,
        ],
        ITEM_LIGHT_BLOCK,
        4,
        0,
        true,
    ),
    hoe(ITEM_COBBLESTONE, ITEM_STONE_HOE, 131),
    hoe(ITEM_IRON_INGOT, ITEM_IRON_HOE, 250),
    shaped(
        3,
        1,
        [ITEM_WHEAT, ITEM_WHEAT, ITEM_WHEAT, 0, 0, 0, 0, 0, 0],
        ITEM_BREAD,
        1,
        0,
        true,
    ),
    shaped(
        1,
        2,
        [ITEM_OAK_PLANKS, 0, 0, ITEM_OAK_PLANKS, 0, 0, 0, 0, 0],
        ITEM_STICK,
        4,
        0,
        true,
    ),
    shaped(
        2,
        2,
        [
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            0,
            0,
            0,
        ],
        ITEM_WORKBENCH,
        1,
        0,
        true,
    ),
    shaped(
        2,
        3,
        [
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
        ],
        ITEM_DOOR,
        3,
        0,
        true,
    ),
    shaped(
        1,
        2,
        [ITEM_COAL, 0, 0, ITEM_STICK, 0, 0, 0, 0, 0],
        ITEM_TORCH,
        4,
        0,
        true,
    ),
    shaped(
        3,
        3,
        [
            ITEM_WHEAT,
            ITEM_WHEAT,
            ITEM_WHEAT,
            0,
            0,
            0,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
        ],
        ITEM_BED,
        1,
        0,
        true,
    ),
    shaped(
        3,
        2,
        [
            ITEM_WHITE_WOOL,
            ITEM_WHITE_WOOL,
            ITEM_WHITE_WOOL,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            0,
            0,
        ],
        ITEM_BED,
        1,
        0,
        true,
    ),
    sword(ITEM_OAK_PLANKS, ITEM_WOODEN_SWORD, 59),
    sword(ITEM_COBBLESTONE, ITEM_STONE_SWORD, 131),
    sword(ITEM_IRON_INGOT, ITEM_IRON_SWORD, 250),
    shaped(
        3,
        2,
        [
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            0,
            0,
            0,
            0,
        ],
        ITEM_EMPTY_BUCKET,
        1,
        0,
        true,
    ),
    shaped(
        3,
        2,
        [
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            0,
            0,
            0,
        ],
        ITEM_IRON_HELMET,
        1,
        165,
        true,
    ),
    shaped(
        3,
        3,
        [
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
        ],
        ITEM_IRON_CHESTPLATE,
        1,
        240,
        true,
    ),
    shaped(
        3,
        3,
        [
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
        ],
        ITEM_IRON_LEGGINGS,
        1,
        225,
        true,
    ),
    shaped(
        3,
        2,
        [
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            0,
            0,
            0,
        ],
        ITEM_IRON_BOOTS,
        1,
        195,
        true,
    ),
    shaped(
        3,
        3,
        [
            0,
            ITEM_STICK,
            ITEM_WHITE_WOOL,
            ITEM_STICK,
            0,
            ITEM_WHITE_WOOL,
            0,
            ITEM_STICK,
            ITEM_WHITE_WOOL,
        ],
        ITEM_BOW,
        1,
        384,
        true,
    ),
    shaped(
        1,
        3,
        [ITEM_FLINT, 0, 0, ITEM_STICK, 0, 0, ITEM_FEATHER, 0, 0],
        ITEM_ARROW,
        4,
        0,
        true,
    ),
    single(ITEM_BONE, ITEM_BONE_MEAL, 3),
    single(ITEM_IRON_BLOCK, ITEM_IRON_INGOT, 9),
    ring(ITEM_STONE, ITEM_FURNACE),
    pickaxe(ITEM_STONE, ITEM_STONE_PICKAXE, 131),
    hoe(ITEM_STONE, ITEM_STONE_HOE, 131),
    sword(ITEM_STONE, ITEM_STONE_SWORD, 131),
    shovel(ITEM_COBBLESTONE, ITEM_STONE_SHOVEL, 131),
    shovel(ITEM_STONE, ITEM_STONE_SHOVEL, 131),
    shovel(ITEM_IRON_INGOT, ITEM_IRON_SHOVEL, 250),
    shaped(
        2,
        2,
        [0, ITEM_IRON_INGOT, 0, ITEM_IRON_INGOT, 0, 0, 0, 0, 0],
        ITEM_SHEARS,
        1,
        238,
        true,
    ),
    ring(ITEM_COBBLED_DEEPSLATE, ITEM_FURNACE),
    pickaxe(ITEM_COBBLED_DEEPSLATE, ITEM_STONE_PICKAXE, 131),
    hoe(ITEM_COBBLED_DEEPSLATE, ITEM_STONE_HOE, 131),
    sword(ITEM_COBBLED_DEEPSLATE, ITEM_STONE_SWORD, 131),
    shovel(ITEM_COBBLED_DEEPSLATE, ITEM_STONE_SHOVEL, 131),
    single(ITEM_BIRCH_LOG, ITEM_BIRCH_PLANKS, 4),
    single(ITEM_SPRUCE_LOG, ITEM_SPRUCE_PLANKS, 4),
    single(ITEM_JUNGLE_LOG, ITEM_JUNGLE_PLANKS, 4),
    single(ITEM_ACACIA_LOG, ITEM_ACACIA_PLANKS, 4),
    shaped(
        3,
        3,
        [ITEM_MELON_SLICE; CRAFTING_GRID_SLOTS],
        ITEM_MELON,
        1,
        0,
        true,
    ),
    shaped(
        3,
        3,
        [
            ITEM_GUNPOWDER,
            TAG_ANY_SAND,
            ITEM_GUNPOWDER,
            TAG_ANY_SAND,
            ITEM_GUNPOWDER,
            TAG_ANY_SAND,
            ITEM_GUNPOWDER,
            TAG_ANY_SAND,
            ITEM_GUNPOWDER,
        ],
        ITEM_TNT,
        1,
        0,
        true,
    ),
];

const TOTAL_RECIPES: usize = BASE_RECIPES.len()
    + super::recipes_arch::ARCH_RECIPES.len()
    + super::recipes_survival::SURVIVAL_RECIPE_COUNT
    + super::recipes_equipment::EQUIPMENT_RECIPES.len();

const fn merge_recipes() -> [RecipePattern; TOTAL_RECIPES] {
    let mut out = [super::recipes_arch::empty_recipe(); TOTAL_RECIPES];
    let mut i = 0;
    while i < BASE_RECIPES.len() {
        out[i] = BASE_RECIPES[i];
        i += 1;
    }
    let arch_offset = BASE_RECIPES.len();
    let mut j = 0;
    while j < super::recipes_arch::ARCH_RECIPES.len() {
        out[arch_offset + j] = super::recipes_arch::ARCH_RECIPES[j];
        j += 1;
    }
    let survival_offset = arch_offset + super::recipes_arch::ARCH_RECIPES.len();
    let mut k = 0;
    while k < super::recipes_survival::SURVIVAL_RECIPES.len() {
        out[survival_offset + k] = super::recipes_survival::SURVIVAL_RECIPES[k];
        k += 1;
    }
    let equip_offset = survival_offset + super::recipes_survival::SURVIVAL_RECIPES.len();
    let mut m = 0;
    while m < super::recipes_equipment::EQUIPMENT_RECIPES.len() {
        out[equip_offset + m] = super::recipes_equipment::EQUIPMENT_RECIPES[m];
        m += 1;
    }
    out
}

pub(super) const RECIPES: [RecipePattern; TOTAL_RECIPES] = merge_recipes();

pub(super) const SHAPELESS_RECIPES: [ShapelessRecipe; 2] = [
    ShapelessRecipe {
        ingredients: &[(ITEM_BONE_MEAL, 1), (ITEM_SAND, 4), (ITEM_GRAVEL, 4)],
        output: RecipeOutput::plain(ITEM_WHITE_CONCRETE_POWDER, 8, 0),
    },
    ShapelessRecipe {
        ingredients: &[(ITEM_IRON_INGOT, 1), (ITEM_FLINT, 1)],
        output: RecipeOutput::plain(ITEM_FLINT_AND_STEEL, 1, 64),
    },
];
