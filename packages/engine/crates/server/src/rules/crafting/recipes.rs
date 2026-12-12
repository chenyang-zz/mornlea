use super::*;

/// The fixed recipe registry, ascending by the stable recipe numbers 1..=25
/// (`recipePattern`, the append-only table). Every value is pinned by
/// `packages/shared/core/recipe.go` and by the sealed
/// `testdata/runtime-migration/server/capability-inventory.json` `recipes`
/// rows; the trailing name on each row is the Go const.
pub(super) const RECIPES: [RecipePattern; 25] = [
    // RecipeStoneBricks
    RecipePattern {
        width: 2,
        height: 2,
        cells: [
            ITEM_STONE, ITEM_STONE, ITEM_NONE, ITEM_STONE, ITEM_STONE, ITEM_NONE, ITEM_NONE,
            ITEM_NONE, ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_STONE_BRICK,
            count: 4,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeFurnace
    RecipePattern {
        width: 3,
        height: 3,
        cells: [
            ITEM_STONE, ITEM_STONE, ITEM_STONE, ITEM_STONE, ITEM_NONE, ITEM_STONE, ITEM_STONE,
            ITEM_STONE, ITEM_STONE,
        ],
        output: ItemStack {
            item: ITEM_FURNACE,
            count: 1,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeIronBlock
    RecipePattern {
        width: 3,
        height: 3,
        cells: [ITEM_IRON_INGOT; CRAFTING_GRID_SLOTS],
        output: ItemStack {
            item: ITEM_IRON_BLOCK,
            count: 1,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeStonePickaxe
    RecipePattern {
        width: 3,
        height: 3,
        cells: [
            ITEM_STONE, ITEM_STONE, ITEM_STONE, ITEM_NONE, ITEM_STICK, ITEM_NONE, ITEM_NONE,
            ITEM_STICK, ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_STONE_PICKAXE,
            count: 1,
            durability: 131,
        },
        mirror: false,
    },
    // RecipeIronPickaxe
    RecipePattern {
        width: 3,
        height: 3,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_STICK,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_STICK,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_IRON_PICKAXE,
            count: 1,
            durability: 250,
        },
        mirror: false,
    },
    // RecipeChest
    RecipePattern {
        width: 3,
        height: 3,
        cells: [
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_NONE,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
        ],
        output: ItemStack {
            item: ITEM_CHEST,
            count: 1,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeOakPlanks
    RecipePattern {
        width: 1,
        height: 1,
        cells: [
            ITEM_OAK_LOG,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_OAK_PLANKS,
            count: 4,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeLightBlock
    RecipePattern {
        width: 2,
        height: 2,
        cells: [
            ITEM_GLASS, ITEM_GLASS, ITEM_NONE, ITEM_GLASS, ITEM_GLASS, ITEM_NONE, ITEM_NONE,
            ITEM_NONE, ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_LIGHT_BLOCK,
            count: 4,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeStoneHoe
    RecipePattern {
        width: 2,
        height: 2,
        cells: [
            ITEM_STONE, ITEM_STICK, ITEM_NONE, ITEM_STONE, ITEM_STICK, ITEM_NONE, ITEM_NONE,
            ITEM_NONE, ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_STONE_HOE,
            count: 1,
            durability: 131,
        },
        mirror: false,
    },
    // RecipeIronHoe
    RecipePattern {
        width: 2,
        height: 2,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_STICK,
            ITEM_NONE,
            ITEM_IRON_INGOT,
            ITEM_STICK,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_IRON_HOE,
            count: 1,
            durability: 250,
        },
        mirror: false,
    },
    // RecipeBread
    RecipePattern {
        width: 3,
        height: 1,
        cells: [
            ITEM_WHEAT, ITEM_WHEAT, ITEM_WHEAT, ITEM_NONE, ITEM_NONE, ITEM_NONE, ITEM_NONE,
            ITEM_NONE, ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_BREAD,
            count: 1,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeStick
    RecipePattern {
        width: 1,
        height: 2,
        cells: [
            ITEM_OAK_PLANKS,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_OAK_PLANKS,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_STICK,
            count: 4,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeWorkbench
    RecipePattern {
        width: 2,
        height: 2,
        cells: [
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_NONE,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_WORKBENCH,
            count: 1,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeDoor
    RecipePattern {
        width: 2,
        height: 3,
        cells: [
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_NONE,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_NONE,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_DOOR,
            count: 3,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeTorch
    RecipePattern {
        width: 1,
        height: 2,
        cells: [
            ITEM_COAL, ITEM_NONE, ITEM_NONE, ITEM_STICK, ITEM_NONE, ITEM_NONE, ITEM_NONE,
            ITEM_NONE, ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_TORCH,
            count: 4,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeBed
    RecipePattern {
        width: 3,
        height: 3,
        cells: [
            ITEM_WHEAT,
            ITEM_WHEAT,
            ITEM_WHEAT,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
        ],
        output: ItemStack {
            item: ITEM_BED,
            count: 1,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeWoodenSword
    RecipePattern {
        width: 1,
        height: 3,
        cells: [
            ITEM_OAK_PLANKS,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_OAK_PLANKS,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_STICK,
            ITEM_NONE,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_WOODEN_SWORD,
            count: 1,
            durability: 59,
        },
        mirror: true,
    },
    // RecipeStoneSword
    RecipePattern {
        width: 1,
        height: 3,
        cells: [
            ITEM_STONE, ITEM_NONE, ITEM_NONE, ITEM_STONE, ITEM_NONE, ITEM_NONE, ITEM_STICK,
            ITEM_NONE, ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_STONE_SWORD,
            count: 1,
            durability: 131,
        },
        mirror: true,
    },
    // RecipeIronSword
    RecipePattern {
        width: 1,
        height: 3,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_STICK,
            ITEM_NONE,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_IRON_SWORD,
            count: 1,
            durability: 250,
        },
        mirror: true,
    },
    // RecipeBucket
    RecipePattern {
        width: 3,
        height: 2,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_EMPTY_BUCKET,
            count: 1,
            durability: 0,
        },
        mirror: true,
    },
    // RecipeIronHelmet
    RecipePattern {
        width: 3,
        height: 2,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_IRON_HELMET,
            count: 1,
            durability: 165,
        },
        mirror: true,
    },
    // RecipeIronChestplate
    RecipePattern {
        width: 3,
        height: 3,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
        ],
        output: ItemStack {
            item: ITEM_IRON_CHESTPLATE,
            count: 1,
            durability: 240,
        },
        mirror: true,
    },
    // RecipeIronLeggings
    RecipePattern {
        width: 3,
        height: 3,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_IRON_INGOT,
        ],
        output: ItemStack {
            item: ITEM_IRON_LEGGINGS,
            count: 1,
            durability: 225,
        },
        mirror: true,
    },
    // RecipeIronBoots
    RecipePattern {
        width: 3,
        height: 2,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_IRON_INGOT,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_IRON_BOOTS,
            count: 1,
            durability: 195,
        },
        mirror: true,
    },
    // RecipeArrow
    RecipePattern {
        width: 1,
        height: 2,
        cells: [
            ITEM_GRAVEL,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_STICK,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
            ITEM_NONE,
        ],
        output: ItemStack {
            item: ITEM_ARROW,
            count: 2,
            durability: 0,
        },
        mirror: true,
    },
];
