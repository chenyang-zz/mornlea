use domain::items::{
    ITEM_BOW, ITEM_COBBLED_DEEPSLATE, ITEM_COBBLESTONE, ITEM_DIAMOND, ITEM_DIAMOND_AXE,
    ITEM_DIAMOND_BOOTS, ITEM_DIAMOND_CHESTPLATE, ITEM_DIAMOND_HELMET, ITEM_DIAMOND_HOE,
    ITEM_DIAMOND_LEGGINGS, ITEM_DIAMOND_PICKAXE, ITEM_DIAMOND_SHOVEL, ITEM_DIAMOND_SWORD,
    ITEM_GOLD_INGOT, ITEM_GOLDEN_AXE, ITEM_GOLDEN_BOOTS, ITEM_GOLDEN_CHESTPLATE,
    ITEM_GOLDEN_HELMET, ITEM_GOLDEN_HOE, ITEM_GOLDEN_LEGGINGS, ITEM_GOLDEN_PICKAXE,
    ITEM_GOLDEN_SHOVEL, ITEM_GOLDEN_SWORD, ITEM_IRON_AXE, ITEM_IRON_INGOT, ITEM_LEATHER,
    ITEM_LEATHER_BOOTS, ITEM_LEATHER_CHESTPLATE, ITEM_LEATHER_HELMET, ITEM_LEATHER_LEGGINGS,
    ITEM_OAK_PLANKS, ITEM_SHIELD, ITEM_STICK, ITEM_STONE, ITEM_STONE_AXE, ITEM_STRING,
    ITEM_WHITE_WOOL, ITEM_WOODEN_AXE, ITEM_WOODEN_HOE, ITEM_WOODEN_PICKAXE, ITEM_WOODEN_SHOVEL,
};

use super::RecipePattern;
use super::recipes::{hoe, pickaxe, shaped, shovel, sword};

const fn axe(head: u16, item: u16, durability: u16) -> RecipePattern {
    shaped(
        2,
        3,
        [head, head, 0, head, ITEM_STICK, 0, 0, ITEM_STICK, 0],
        item,
        1,
        durability,
        true,
    )
}

const fn helmet(material: u16, item: u16, durability: u16) -> RecipePattern {
    shaped(
        3,
        2,
        [material, material, material, material, 0, material, 0, 0, 0],
        item,
        1,
        durability,
        true,
    )
}

const fn chestplate(material: u16, item: u16, durability: u16) -> RecipePattern {
    shaped(
        3,
        3,
        [
            material, 0, material, material, material, material, material, material, material,
        ],
        item,
        1,
        durability,
        true,
    )
}

const fn leggings(material: u16, item: u16, durability: u16) -> RecipePattern {
    shaped(
        3,
        3,
        [
            material, material, material, material, 0, material, material, 0, material,
        ],
        item,
        1,
        durability,
        true,
    )
}

const fn boots(material: u16, item: u16, durability: u16) -> RecipePattern {
    shaped(
        3,
        2,
        [material, 0, material, material, 0, material, 0, 0, 0],
        item,
        1,
        durability,
        true,
    )
}

// Chainmail armor is intentionally uncraftable, matching vanilla and Horizon.
pub(super) const EQUIPMENT_RECIPES: [RecipePattern; 33] = [
    pickaxe(ITEM_OAK_PLANKS, ITEM_WOODEN_PICKAXE, 59),
    shovel(ITEM_OAK_PLANKS, ITEM_WOODEN_SHOVEL, 59),
    axe(ITEM_OAK_PLANKS, ITEM_WOODEN_AXE, 59),
    hoe(ITEM_OAK_PLANKS, ITEM_WOODEN_HOE, 59),
    axe(ITEM_COBBLESTONE, ITEM_STONE_AXE, 131),
    axe(ITEM_STONE, ITEM_STONE_AXE, 131),
    axe(ITEM_COBBLED_DEEPSLATE, ITEM_STONE_AXE, 131),
    axe(ITEM_IRON_INGOT, ITEM_IRON_AXE, 250),
    sword(ITEM_GOLD_INGOT, ITEM_GOLDEN_SWORD, 32),
    pickaxe(ITEM_GOLD_INGOT, ITEM_GOLDEN_PICKAXE, 32),
    shovel(ITEM_GOLD_INGOT, ITEM_GOLDEN_SHOVEL, 32),
    axe(ITEM_GOLD_INGOT, ITEM_GOLDEN_AXE, 32),
    hoe(ITEM_GOLD_INGOT, ITEM_GOLDEN_HOE, 32),
    sword(ITEM_DIAMOND, ITEM_DIAMOND_SWORD, 1561),
    pickaxe(ITEM_DIAMOND, ITEM_DIAMOND_PICKAXE, 1561),
    shovel(ITEM_DIAMOND, ITEM_DIAMOND_SHOVEL, 1561),
    axe(ITEM_DIAMOND, ITEM_DIAMOND_AXE, 1561),
    hoe(ITEM_DIAMOND, ITEM_DIAMOND_HOE, 1561),
    helmet(ITEM_LEATHER, ITEM_LEATHER_HELMET, 55),
    chestplate(ITEM_LEATHER, ITEM_LEATHER_CHESTPLATE, 80),
    leggings(ITEM_LEATHER, ITEM_LEATHER_LEGGINGS, 75),
    boots(ITEM_LEATHER, ITEM_LEATHER_BOOTS, 65),
    helmet(ITEM_GOLD_INGOT, ITEM_GOLDEN_HELMET, 77),
    chestplate(ITEM_GOLD_INGOT, ITEM_GOLDEN_CHESTPLATE, 112),
    leggings(ITEM_GOLD_INGOT, ITEM_GOLDEN_LEGGINGS, 105),
    boots(ITEM_GOLD_INGOT, ITEM_GOLDEN_BOOTS, 91),
    helmet(ITEM_DIAMOND, ITEM_DIAMOND_HELMET, 363),
    chestplate(ITEM_DIAMOND, ITEM_DIAMOND_CHESTPLATE, 528),
    leggings(ITEM_DIAMOND, ITEM_DIAMOND_LEGGINGS, 495),
    boots(ITEM_DIAMOND, ITEM_DIAMOND_BOOTS, 429),
    shaped(
        3,
        3,
        [
            ITEM_OAK_PLANKS,
            ITEM_IRON_INGOT,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            ITEM_OAK_PLANKS,
            0,
        ],
        ITEM_SHIELD,
        1,
        336,
        true,
    ),
    shaped(
        2,
        2,
        [
            ITEM_STRING,
            ITEM_STRING,
            0,
            ITEM_STRING,
            ITEM_STRING,
            0,
            0,
            0,
            0,
        ],
        ITEM_WHITE_WOOL,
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
            ITEM_STRING,
            ITEM_STICK,
            0,
            ITEM_STRING,
            0,
            ITEM_STICK,
            ITEM_STRING,
        ],
        ITEM_BOW,
        1,
        384,
        true,
    ),
];
