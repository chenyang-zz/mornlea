//! Single source of truth for texture-pack slot names, atlas layers, and alpha rules.

#[cfg(test)]
pub(crate) const BASE_LAYER_COUNT: usize = 179;
pub(crate) const TILE_SIDE: usize = 16;
pub(crate) const LEVEL0_BYTES: usize = TILE_SIDE * TILE_SIDE * 4;
pub(crate) const LAYER_BYTES: usize = (16 * 16 + 8 * 8 + 4 * 4 + 2 * 2 + 1) * 4;

/// Alpha rule matching the terrain render pass for each slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AlphaRule {
    /// Every texel must have alpha 255.
    Opaque,
    /// Every texel must have binary alpha (0 or 255).
    Cutout,
    /// Any alpha value is permitted (water, cracks, entities, item icons).
    Any,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SlotDef {
    pub(crate) name: &'static str,
    pub(crate) layer: u16,
    pub(crate) alpha: AlphaRule,
}

/// Silhouette family governing how a broken tool icon is derived from its intact icon.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ToolShape {
    Pickaxe,
    Hoe,
    Sword,
    Shovel,
    Shears,
    Bow,
}

/// Material fracture character governing edge jaggedness and splintering style.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BreakMaterial {
    Wood,
    Stone,
    Iron,
}

/// Deterministic broken-tool derivation mapping from an intact atlas layer to its broken layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BrokenToolSpec {
    pub(crate) intact_layer: u16,
    pub(crate) broken_layer: u16,
    pub(crate) shape: ToolShape,
    pub(crate) material: BreakMaterial,
}

const fn broken_spec(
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

/// Deterministic broken-tool derivations paired with tool shape and material fracture style.
pub(crate) const BROKEN_TOOL_PAIRS: &[BrokenToolSpec] = &[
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

const fn slot(name: &'static str, layer: u16, alpha: AlphaRule) -> SlotDef {
    SlotDef { name, layer, alpha }
}

use AlphaRule::{Any, Cutout, Opaque};

/// All pack-overridable atlas slots. Layers 114..161 (internal avatar faces) are excluded.
pub(crate) const SLOTS: &[SlotDef] = &[
    // Terrain blocks (0..30)
    slot("stone", 0, Opaque),
    slot("dirt", 1, Opaque),
    slot("grass_top", 2, Opaque),
    slot("grass_side", 3, Opaque),
    slot("bedrock", 4, Opaque),
    slot("stone_brick", 5, Opaque),
    slot("coal_ore", 6, Opaque),
    slot("iron_ore", 7, Opaque),
    slot("furnace", 8, Opaque),
    slot("iron_block", 9, Opaque),
    slot("chest", 10, Opaque),
    slot("light_block", 11, Opaque),
    slot("leaves", 12, Cutout),
    slot("glass", 13, Cutout),
    slot("cobblestone", 14, Opaque),
    slot("smooth_stone", 15, Opaque),
    slot("sand", 16, Opaque),
    slot("gravel", 17, Opaque),
    slot("oak_log_side", 18, Opaque),
    slot("oak_log_top", 19, Opaque),
    slot("oak_planks", 20, Opaque),
    slot("brick", 21, Opaque),
    slot("white_wool", 22, Opaque),
    slot("roof_tile", 23, Opaque),
    slot("clay", 24, Opaque),
    slot("snow_top", 25, Opaque),
    slot("snow_side", 26, Opaque),
    slot("mossy_cobblestone", 27, Opaque),
    slot("water", 28, Any),
    slot("farmland_dry", 29, Opaque),
    slot("farmland_wet", 30, Opaque),
    // Crops (31..54)
    slot("wheat_0", 31, Cutout),
    slot("wheat_1", 32, Cutout),
    slot("wheat_2", 33, Cutout),
    slot("wheat_3", 34, Cutout),
    slot("wheat_4", 35, Cutout),
    slot("wheat_5", 36, Cutout),
    slot("wheat_6", 37, Cutout),
    slot("wheat_7", 38, Cutout),
    slot("potato_0", 39, Cutout),
    slot("potato_1", 40, Cutout),
    slot("potato_2", 41, Cutout),
    slot("potato_3", 42, Cutout),
    slot("potato_4", 43, Cutout),
    slot("potato_5", 44, Cutout),
    slot("potato_6", 45, Cutout),
    slot("potato_7", 46, Cutout),
    slot("carrot_0", 47, Cutout),
    slot("carrot_1", 48, Cutout),
    slot("carrot_2", 49, Cutout),
    slot("carrot_3", 50, Cutout),
    slot("carrot_4", 51, Cutout),
    slot("carrot_5", 52, Cutout),
    slot("carrot_6", 53, Cutout),
    slot("carrot_7", 54, Cutout),
    // Functional blocks, bed, flora (55..68)
    slot("door", 55, Opaque),
    slot("workbench_top", 56, Opaque),
    slot("workbench_side", 57, Opaque),
    slot("workbench_bottom", 58, Opaque),
    slot("torch", 59, Cutout),
    slot("bed_foot_south", 60, Opaque),
    slot("bed_foot_west", 61, Opaque),
    slot("bed_foot_north", 62, Opaque),
    slot("bed_foot_east", 63, Opaque),
    slot("bed_head_south", 64, Opaque),
    slot("bed_head_west", 65, Opaque),
    slot("bed_head_north", 66, Opaque),
    slot("bed_head_east", 67, Opaque),
    slot("short_grass", 68, Cutout),
    // Mining cracks (69..78)
    slot("crack_0", 69, Any),
    slot("crack_1", 70, Any),
    slot("crack_2", 71, Any),
    slot("crack_3", 72, Any),
    slot("crack_4", 73, Any),
    slot("crack_5", 74, Any),
    slot("crack_6", 75, Any),
    slot("crack_7", 76, Any),
    slot("crack_8", 77, Any),
    slot("crack_9", 78, Any),
    // Cow and beef (79..82)
    slot("cow_hide", 79, Any),
    slot("cow_head", 80, Any),
    slot("raw_beef", 81, Any),
    slot("cooked_beef", 82, Any),
    // Item icons (83..113)
    slot("coal", 83, Any),
    slot("raw_iron", 84, Any),
    slot("iron_ingot", 85, Any),
    slot("stone_pickaxe", 86, Any),
    slot("iron_pickaxe", 87, Any),
    slot("broken_stone_pickaxe", 88, Any),
    slot("broken_iron_pickaxe", 89, Any),
    slot("stone_hoe", 90, Any),
    slot("iron_hoe", 91, Any),
    slot("broken_stone_hoe", 92, Any),
    slot("broken_iron_hoe", 93, Any),
    slot("wheat_seeds", 94, Any),
    slot("wheat", 95, Any),
    slot("bread", 96, Any),
    slot("stick", 97, Any),
    slot("bone_meal", 98, Any),
    slot("potato", 99, Any),
    slot("carrot", 100, Any),
    slot("poisonous_potato", 101, Any),
    slot("door_item", 102, Any),
    slot("torch_item", 103, Any),
    slot("rotten_flesh", 104, Any),
    slot("bed", 105, Any),
    slot("wooden_sword", 106, Any),
    slot("stone_sword", 107, Any),
    slot("iron_sword", 108, Any),
    slot("broken_wooden_sword", 109, Any),
    slot("broken_stone_sword", 110, Any),
    slot("broken_iron_sword", 111, Any),
    slot("bucket", 112, Any),
    slot("water_bucket", 113, Any),
    // Snow layers, sapling, armor, ranged (162..172)
    slot("snow_layer_top", 162, Opaque),
    slot("snow_layer_side", 163, Opaque),
    slot("sapling", 164, Cutout),
    slot("iron_helmet", 165, Any),
    slot("iron_chestplate", 166, Any),
    slot("iron_leggings", 167, Any),
    slot("iron_boots", 168, Any),
    slot("bow", 169, Any),
    slot("arrow", 170, Any),
    slot("bone", 171, Any),
    slot("broken_bow", 172, Any),
    // Shovels and shears (173..178)
    slot("stone_shovel", 173, Any),
    slot("iron_shovel", 174, Any),
    slot("broken_stone_shovel", 175, Any),
    slot("broken_iron_shovel", 176, Any),
    slot("shears", 177, Any),
    slot("broken_shears", 178, Any),
];

pub(crate) fn slot_by_layer(layer: u16) -> Option<&'static SlotDef> {
    SLOTS.iter().find(|slot| slot.layer == layer)
}

/// Returns whether a layer preserves max alpha during mip downsampling, matching the original
/// atlas generator so thin cutout, crack, and item-icon silhouettes stay visible at lower mips.
pub(crate) const fn uses_cutout_mip(layer: u16) -> bool {
    matches!(
        layer,
        12 | 13
            | 31..=54
            | 59
            | 68
            | 69..=78
            | 81..=113
            | 164..=178
    )
}
