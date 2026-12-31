mod equipment;
mod survival;

#[cfg(test)]
pub(crate) const BASE_LAYER_COUNT: usize = 522;
pub(crate) const TILE_SIDE: usize = 16;
pub(crate) const LEVEL0_BYTES: usize = TILE_SIDE * TILE_SIDE * 4;
pub(crate) const LAYER_BYTES: usize = (16 * 16 + 8 * 8 + 4 * 4 + 2 * 2 + 1) * 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AlphaRule {
    Opaque,
    Cutout,
    Any,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MipAlphaMode {
    BoxAverage,
    MaxAlpha,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SlotDef {
    pub(crate) name: &'static str,
    pub(crate) layer: u16,
    pub(crate) alpha: AlphaRule,
    pub(crate) mip_alpha: MipAlphaMode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ToolShape {
    Pickaxe,
    Hoe,
    Sword,
    Shovel,
    Axe,
    Shears,
    Bow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BreakMaterial {
    Wood,
    Stone,
    Iron,
    Gold,
    Diamond,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BrokenToolSpec {
    pub(crate) intact_layer: u16,
    pub(crate) broken_layer: u16,
    pub(crate) shape: ToolShape,
    pub(crate) material: BreakMaterial,
}

pub(super) const fn broken_spec(
    intact_layer: u16,
    broken_layer: u16,
    shape: ToolShape,
    material: BreakMaterial,
) -> BrokenToolSpec {
    BrokenToolSpec {
        intact_layer,
        broken_layer,
        shape,
        material,
    }
}

const BASE_BROKEN_TOOL_PAIRS: [BrokenToolSpec; 11] = [
    broken_spec(86, 88, ToolShape::Pickaxe, BreakMaterial::Stone),
    broken_spec(87, 89, ToolShape::Pickaxe, BreakMaterial::Iron),
    broken_spec(90, 92, ToolShape::Hoe, BreakMaterial::Stone),
    broken_spec(91, 93, ToolShape::Hoe, BreakMaterial::Iron),
    broken_spec(106, 109, ToolShape::Sword, BreakMaterial::Wood),
    broken_spec(107, 110, ToolShape::Sword, BreakMaterial::Stone),
    broken_spec(108, 111, ToolShape::Sword, BreakMaterial::Iron),
    broken_spec(173, 175, ToolShape::Shovel, BreakMaterial::Stone),
    broken_spec(174, 176, ToolShape::Shovel, BreakMaterial::Iron),
    broken_spec(177, 178, ToolShape::Shears, BreakMaterial::Iron),
    broken_spec(169, 172, ToolShape::Bow, BreakMaterial::Wood),
];

const TOTAL_BROKEN_PAIRS: usize =
    BASE_BROKEN_TOOL_PAIRS.len() + equipment::EQUIPMENT_BROKEN_PAIRS.len();

const fn merge_broken_pairs() -> [BrokenToolSpec; TOTAL_BROKEN_PAIRS] {
    let mut out = [BASE_BROKEN_TOOL_PAIRS[0]; TOTAL_BROKEN_PAIRS];
    let mut i = 0;
    while i < BASE_BROKEN_TOOL_PAIRS.len() {
        out[i] = BASE_BROKEN_TOOL_PAIRS[i];
        i += 1;
    }
    let mut j = 0;
    while j < equipment::EQUIPMENT_BROKEN_PAIRS.len() {
        out[BASE_BROKEN_TOOL_PAIRS.len() + j] = equipment::EQUIPMENT_BROKEN_PAIRS[j];
        j += 1;
    }
    out
}

const ALL_BROKEN_TOOL_PAIRS: [BrokenToolSpec; TOTAL_BROKEN_PAIRS] = merge_broken_pairs();

pub(crate) const BROKEN_TOOL_PAIRS: &[BrokenToolSpec] = &ALL_BROKEN_TOOL_PAIRS;

pub(super) const fn slot(
    name: &'static str,
    layer: u16,
    alpha: AlphaRule,
    mip_alpha: MipAlphaMode,
) -> SlotDef {
    SlotDef {
        name,
        layer,
        alpha,
        mip_alpha,
    }
}

use AlphaRule::{Any, Cutout, Opaque};
use MipAlphaMode::{BoxAverage, MaxAlpha};

const BASE_SLOTS: [SlotDef; 209] = [
    slot("stone", 0, Opaque, BoxAverage),
    slot("dirt", 1, Opaque, BoxAverage),
    slot("grass_top", 2, Opaque, BoxAverage),
    slot("grass_side", 3, Opaque, BoxAverage),
    slot("bedrock", 4, Opaque, BoxAverage),
    slot("stone_brick", 5, Opaque, BoxAverage),
    slot("coal_ore", 6, Opaque, BoxAverage),
    slot("iron_ore", 7, Opaque, BoxAverage),
    slot("furnace", 8, Opaque, BoxAverage),
    slot("iron_block", 9, Opaque, BoxAverage),
    slot("chest", 10, Opaque, BoxAverage),
    slot("light_block", 11, Opaque, BoxAverage),
    slot("leaves", 12, Cutout, MaxAlpha),
    slot("glass", 13, Cutout, MaxAlpha),
    slot("cobblestone", 14, Opaque, BoxAverage),
    slot("smooth_stone", 15, Opaque, BoxAverage),
    slot("sand", 16, Opaque, BoxAverage),
    slot("gravel", 17, Opaque, BoxAverage),
    slot("oak_log_side", 18, Opaque, BoxAverage),
    slot("oak_log_top", 19, Opaque, BoxAverage),
    slot("oak_planks", 20, Opaque, BoxAverage),
    slot("brick", 21, Opaque, BoxAverage),
    slot("white_wool", 22, Opaque, BoxAverage),
    slot("roof_tile", 23, Opaque, BoxAverage),
    slot("clay", 24, Opaque, BoxAverage),
    slot("snow_top", 25, Opaque, BoxAverage),
    slot("snow_side", 26, Opaque, BoxAverage),
    slot("mossy_cobblestone", 27, Opaque, BoxAverage),
    slot("water", 28, Any, BoxAverage),
    slot("farmland_dry", 29, Opaque, BoxAverage),
    slot("farmland_wet", 30, Opaque, BoxAverage),
    slot("wheat_0", 31, Cutout, MaxAlpha),
    slot("wheat_1", 32, Cutout, MaxAlpha),
    slot("wheat_2", 33, Cutout, MaxAlpha),
    slot("wheat_3", 34, Cutout, MaxAlpha),
    slot("wheat_4", 35, Cutout, MaxAlpha),
    slot("wheat_5", 36, Cutout, MaxAlpha),
    slot("wheat_6", 37, Cutout, MaxAlpha),
    slot("wheat_7", 38, Cutout, MaxAlpha),
    slot("potato_0", 39, Cutout, MaxAlpha),
    slot("potato_1", 40, Cutout, MaxAlpha),
    slot("potato_2", 41, Cutout, MaxAlpha),
    slot("potato_3", 42, Cutout, MaxAlpha),
    slot("potato_4", 43, Cutout, MaxAlpha),
    slot("potato_5", 44, Cutout, MaxAlpha),
    slot("potato_6", 45, Cutout, MaxAlpha),
    slot("potato_7", 46, Cutout, MaxAlpha),
    slot("carrot_0", 47, Cutout, MaxAlpha),
    slot("carrot_1", 48, Cutout, MaxAlpha),
    slot("carrot_2", 49, Cutout, MaxAlpha),
    slot("carrot_3", 50, Cutout, MaxAlpha),
    slot("carrot_4", 51, Cutout, MaxAlpha),
    slot("carrot_5", 52, Cutout, MaxAlpha),
    slot("carrot_6", 53, Cutout, MaxAlpha),
    slot("carrot_7", 54, Cutout, MaxAlpha),
    slot("door", 55, Opaque, BoxAverage),
    slot("workbench_top", 56, Opaque, BoxAverage),
    slot("workbench_side", 57, Opaque, BoxAverage),
    slot("workbench_bottom", 58, Opaque, BoxAverage),
    slot("torch", 59, Cutout, MaxAlpha),
    slot("bed_foot_south", 60, Opaque, BoxAverage),
    slot("bed_foot_west", 61, Opaque, BoxAverage),
    slot("bed_foot_north", 62, Opaque, BoxAverage),
    slot("bed_foot_east", 63, Opaque, BoxAverage),
    slot("bed_head_south", 64, Opaque, BoxAverage),
    slot("bed_head_west", 65, Opaque, BoxAverage),
    slot("bed_head_north", 66, Opaque, BoxAverage),
    slot("bed_head_east", 67, Opaque, BoxAverage),
    slot("short_grass", 68, Cutout, MaxAlpha),
    slot("crack_0", 69, Any, MaxAlpha),
    slot("crack_1", 70, Any, MaxAlpha),
    slot("crack_2", 71, Any, MaxAlpha),
    slot("crack_3", 72, Any, MaxAlpha),
    slot("crack_4", 73, Any, MaxAlpha),
    slot("crack_5", 74, Any, MaxAlpha),
    slot("crack_6", 75, Any, MaxAlpha),
    slot("crack_7", 76, Any, MaxAlpha),
    slot("crack_8", 77, Any, MaxAlpha),
    slot("crack_9", 78, Any, MaxAlpha),
    slot("cow_hide", 79, Any, BoxAverage),
    slot("cow_head", 80, Any, BoxAverage),
    slot("raw_beef", 81, Any, MaxAlpha),
    slot("cooked_beef", 82, Any, MaxAlpha),
    slot("coal", 83, Any, MaxAlpha),
    slot("raw_iron", 84, Any, MaxAlpha),
    slot("iron_ingot", 85, Any, MaxAlpha),
    slot("stone_pickaxe", 86, Any, MaxAlpha),
    slot("iron_pickaxe", 87, Any, MaxAlpha),
    slot("broken_stone_pickaxe", 88, Any, MaxAlpha),
    slot("broken_iron_pickaxe", 89, Any, MaxAlpha),
    slot("stone_hoe", 90, Any, MaxAlpha),
    slot("iron_hoe", 91, Any, MaxAlpha),
    slot("broken_stone_hoe", 92, Any, MaxAlpha),
    slot("broken_iron_hoe", 93, Any, MaxAlpha),
    slot("wheat_seeds", 94, Any, MaxAlpha),
    slot("wheat", 95, Any, MaxAlpha),
    slot("bread", 96, Any, MaxAlpha),
    slot("stick", 97, Any, MaxAlpha),
    slot("bone_meal", 98, Any, MaxAlpha),
    slot("potato", 99, Any, MaxAlpha),
    slot("carrot", 100, Any, MaxAlpha),
    slot("poisonous_potato", 101, Any, MaxAlpha),
    slot("door_item", 102, Any, MaxAlpha),
    slot("torch_item", 103, Any, MaxAlpha),
    slot("rotten_flesh", 104, Any, MaxAlpha),
    slot("bed", 105, Any, MaxAlpha),
    slot("wooden_sword", 106, Any, MaxAlpha),
    slot("stone_sword", 107, Any, MaxAlpha),
    slot("iron_sword", 108, Any, MaxAlpha),
    slot("broken_wooden_sword", 109, Any, MaxAlpha),
    slot("broken_stone_sword", 110, Any, MaxAlpha),
    slot("broken_iron_sword", 111, Any, MaxAlpha),
    slot("bucket", 112, Any, MaxAlpha),
    slot("water_bucket", 113, Any, MaxAlpha),
    slot("snow_layer_top", 162, Opaque, BoxAverage),
    slot("snow_layer_side", 163, Opaque, BoxAverage),
    slot("sapling", 164, Cutout, MaxAlpha),
    slot("iron_helmet", 165, Any, MaxAlpha),
    slot("iron_chestplate", 166, Any, MaxAlpha),
    slot("iron_leggings", 167, Any, MaxAlpha),
    slot("iron_boots", 168, Any, MaxAlpha),
    slot("bow", 169, Any, MaxAlpha),
    slot("arrow", 170, Any, MaxAlpha),
    slot("bone", 171, Any, MaxAlpha),
    slot("broken_bow", 172, Any, MaxAlpha),
    slot("stone_shovel", 173, Any, MaxAlpha),
    slot("iron_shovel", 174, Any, MaxAlpha),
    slot("broken_stone_shovel", 175, Any, MaxAlpha),
    slot("broken_iron_shovel", 176, Any, MaxAlpha),
    slot("shears", 177, Any, MaxAlpha),
    slot("broken_shears", 178, Any, MaxAlpha),
    slot("flint", 179, Any, MaxAlpha),
    slot("feather", 180, Any, MaxAlpha),
    slot("lava", 181, Opaque, BoxAverage),
    slot("deepslate_top", 182, Opaque, BoxAverage),
    slot("deepslate_side", 183, Opaque, BoxAverage),
    slot("cobbled_deepslate", 184, Opaque, BoxAverage),
    slot("copper_ore", 185, Opaque, BoxAverage),
    slot("gold_ore", 186, Opaque, BoxAverage),
    slot("redstone_ore", 187, Opaque, BoxAverage),
    slot("lapis_ore", 188, Opaque, BoxAverage),
    slot("diamond_ore", 189, Opaque, BoxAverage),
    slot("deepslate_coal_ore", 190, Opaque, BoxAverage),
    slot("deepslate_iron_ore", 191, Opaque, BoxAverage),
    slot("deepslate_copper_ore", 192, Opaque, BoxAverage),
    slot("deepslate_gold_ore", 193, Opaque, BoxAverage),
    slot("deepslate_redstone_ore", 194, Opaque, BoxAverage),
    slot("deepslate_lapis_ore", 195, Opaque, BoxAverage),
    slot("deepslate_diamond_ore", 196, Opaque, BoxAverage),
    slot("raw_copper", 197, Any, MaxAlpha),
    slot("copper_ingot", 198, Any, MaxAlpha),
    slot("raw_gold", 199, Any, MaxAlpha),
    slot("gold_ingot", 200, Any, MaxAlpha),
    slot("redstone", 201, Any, MaxAlpha),
    slot("lapis_lazuli", 202, Any, MaxAlpha),
    slot("diamond", 203, Any, MaxAlpha),
    slot("birch_log_side", 204, Opaque, BoxAverage),
    slot("birch_log_top", 205, Opaque, BoxAverage),
    slot("spruce_log_side", 206, Opaque, BoxAverage),
    slot("spruce_log_top", 207, Opaque, BoxAverage),
    slot("jungle_log_side", 208, Opaque, BoxAverage),
    slot("jungle_log_top", 209, Opaque, BoxAverage),
    slot("acacia_log_side", 210, Opaque, BoxAverage),
    slot("acacia_log_top", 211, Opaque, BoxAverage),
    slot("birch_planks", 212, Opaque, BoxAverage),
    slot("spruce_planks", 213, Opaque, BoxAverage),
    slot("jungle_planks", 214, Opaque, BoxAverage),
    slot("acacia_planks", 215, Opaque, BoxAverage),
    slot("cactus_top", 216, Opaque, BoxAverage),
    slot("cactus_side", 217, Opaque, BoxAverage),
    slot("pumpkin_top", 218, Opaque, BoxAverage),
    slot("pumpkin_side", 219, Opaque, BoxAverage),
    slot("melon_top", 220, Opaque, BoxAverage),
    slot("melon_side", 221, Opaque, BoxAverage),
    slot("birch_leaves", 222, Cutout, MaxAlpha),
    slot("spruce_leaves", 223, Cutout, MaxAlpha),
    slot("jungle_leaves", 224, Cutout, MaxAlpha),
    slot("acacia_leaves", 225, Cutout, MaxAlpha),
    slot("birch_sapling", 226, Cutout, MaxAlpha),
    slot("spruce_sapling", 227, Cutout, MaxAlpha),
    slot("jungle_sapling", 228, Cutout, MaxAlpha),
    slot("acacia_sapling", 229, Cutout, MaxAlpha),
    slot("dandelion", 230, Cutout, MaxAlpha),
    slot("poppy", 231, Cutout, MaxAlpha),
    slot("blue_orchid", 232, Cutout, MaxAlpha),
    slot("allium", 233, Cutout, MaxAlpha),
    slot("azure_bluet", 234, Cutout, MaxAlpha),
    slot("oxeye_daisy", 235, Cutout, MaxAlpha),
    slot("cornflower", 236, Cutout, MaxAlpha),
    slot("lily_of_the_valley", 237, Cutout, MaxAlpha),
    slot("fern", 238, Cutout, MaxAlpha),
    slot("tall_grass_lower", 239, Cutout, MaxAlpha),
    slot("tall_grass_upper", 240, Cutout, MaxAlpha),
    slot("large_fern_lower", 241, Cutout, MaxAlpha),
    slot("large_fern_upper", 242, Cutout, MaxAlpha),
    slot("sugar_cane", 243, Cutout, MaxAlpha),
    slot("brown_mushroom", 244, Cutout, MaxAlpha),
    slot("red_mushroom", 245, Cutout, MaxAlpha),
    slot("melon_slice", 246, Any, MaxAlpha),
    slot("oak_trapdoor", 247, Cutout, MaxAlpha),
    slot("ladder", 248, Cutout, MaxAlpha),
    slot("iron_bars", 249, Cutout, MaxAlpha),
    slot("obsidian", 250, Opaque, BoxAverage),
    slot("basalt_side", 251, Opaque, BoxAverage),
    slot("basalt_top", 252, Opaque, BoxAverage),
    slot("soul_soil", 253, Opaque, BoxAverage),
    slot("blue_ice", 254, Opaque, BoxAverage),
    slot("fire", 255, Cutout, MaxAlpha),
    slot("lava_bucket", 256, Any, MaxAlpha),
];

const GRAVITY_SLOTS: [SlotDef; 6] = [
    slot("red_sand", 445, Opaque, BoxAverage),
    slot("white_concrete_powder", 446, Opaque, BoxAverage),
    slot("white_concrete", 447, Opaque, BoxAverage),
    slot("dragon_egg", 448, Opaque, BoxAverage),
    slot("pointed_dripstone", 449, Opaque, BoxAverage),
    slot("pointed_dripstone_item", 450, Cutout, MaxAlpha),
];

const LEAF_LOOT_SLOTS: [SlotDef; 1] = [slot("apple", 451, Any, MaxAlpha)];

const FIRE_SLOTS: [SlotDef; 3] = [
    slot("soul_fire", 452, Cutout, MaxAlpha),
    slot("netherrack", 453, Opaque, BoxAverage),
    slot("flint_and_steel", 454, Any, MaxAlpha),
];

const EXPLOSION_SLOTS: [SlotDef; 4] = [
    slot("tnt_side", 455, Opaque, BoxAverage),
    slot("tnt_top", 456, Opaque, BoxAverage),
    slot("tnt_bottom", 457, Opaque, BoxAverage),
    slot("gunpowder", 458, Any, MaxAlpha),
];

const LUMINOUS_SLOTS: [SlotDef; 12] = [
    slot("redstone_torch", 459, Cutout, MaxAlpha),
    slot("redstone_torch_off", 460, Cutout, MaxAlpha),
    slot("sea_lantern", 461, Opaque, BoxAverage),
    slot("jack_o_lantern", 462, Opaque, BoxAverage),
    slot("soul_torch", 463, Cutout, MaxAlpha),
    slot("soul_lantern", 464, Opaque, BoxAverage),
    slot("soul_campfire_log_lit", 465, Opaque, BoxAverage),
    slot("redstone_lamp", 466, Opaque, BoxAverage),
    slot("redstone_lamp_on", 467, Opaque, BoxAverage),
    slot("shroomlight", 468, Opaque, BoxAverage),
    slot("magma_block", 469, Opaque, BoxAverage),
    slot("crying_obsidian", 470, Opaque, BoxAverage),
];

const TOTAL_SLOT_COUNT: usize = BASE_SLOTS.len()
    + survival::SURVIVAL_SLOTS.len()
    + GRAVITY_SLOTS.len()
    + LEAF_LOOT_SLOTS.len()
    + FIRE_SLOTS.len()
    + EXPLOSION_SLOTS.len()
    + LUMINOUS_SLOTS.len()
    + equipment::EQUIPMENT_SLOTS.len();

const fn merge_slots() -> [SlotDef; TOTAL_SLOT_COUNT] {
    let mut out = [BASE_SLOTS[0]; TOTAL_SLOT_COUNT];
    let mut i = 0;
    while i < BASE_SLOTS.len() {
        out[i] = BASE_SLOTS[i];
        i += 1;
    }
    let mut j = 0;
    while j < survival::SURVIVAL_SLOTS.len() {
        out[BASE_SLOTS.len() + j] = survival::SURVIVAL_SLOTS[j];
        j += 1;
    }
    let mut k = 0;
    while k < GRAVITY_SLOTS.len() {
        out[BASE_SLOTS.len() + survival::SURVIVAL_SLOTS.len() + k] = GRAVITY_SLOTS[k];
        k += 1;
    }
    let mut m = 0;
    while m < LEAF_LOOT_SLOTS.len() {
        out[BASE_SLOTS.len() + survival::SURVIVAL_SLOTS.len() + GRAVITY_SLOTS.len() + m] =
            LEAF_LOOT_SLOTS[m];
        m += 1;
    }
    let mut n = 0;
    while n < FIRE_SLOTS.len() {
        out[BASE_SLOTS.len()
            + survival::SURVIVAL_SLOTS.len()
            + GRAVITY_SLOTS.len()
            + LEAF_LOOT_SLOTS.len()
            + n] = FIRE_SLOTS[n];
        n += 1;
    }
    let mut p = 0;
    while p < EXPLOSION_SLOTS.len() {
        out[BASE_SLOTS.len()
            + survival::SURVIVAL_SLOTS.len()
            + GRAVITY_SLOTS.len()
            + LEAF_LOOT_SLOTS.len()
            + FIRE_SLOTS.len()
            + p] = EXPLOSION_SLOTS[p];
        p += 1;
    }
    let mut q = 0;
    while q < LUMINOUS_SLOTS.len() {
        out[BASE_SLOTS.len()
            + survival::SURVIVAL_SLOTS.len()
            + GRAVITY_SLOTS.len()
            + LEAF_LOOT_SLOTS.len()
            + FIRE_SLOTS.len()
            + EXPLOSION_SLOTS.len()
            + q] = LUMINOUS_SLOTS[q];
        q += 1;
    }
    let equip_offset = BASE_SLOTS.len()
        + survival::SURVIVAL_SLOTS.len()
        + GRAVITY_SLOTS.len()
        + LEAF_LOOT_SLOTS.len()
        + FIRE_SLOTS.len()
        + EXPLOSION_SLOTS.len()
        + LUMINOUS_SLOTS.len();
    let mut r = 0;
    while r < equipment::EQUIPMENT_SLOTS.len() {
        out[equip_offset + r] = equipment::EQUIPMENT_SLOTS[r];
        r += 1;
    }
    out
}

const ALL_SLOTS: [SlotDef; TOTAL_SLOT_COUNT] = merge_slots();

pub(crate) const SLOTS: &[SlotDef] = &ALL_SLOTS;

pub(crate) fn slot_by_layer(layer: u16) -> Option<&'static SlotDef> {
    SLOTS.iter().find(|slot| slot.layer == layer)
}

pub(crate) fn mip_alpha_for_layer(layer: u16) -> MipAlphaMode {
    slot_by_layer(layer).map_or(MipAlphaMode::BoxAverage, |slot| slot.mip_alpha)
}
