use domain::items::{ITEM_ID_MAX, ITEM_NONE};

use crate::bridge::{ATLAS_LAYER_BYTES, ATLAS_PIXELS_PATH};
use godot::classes::{FileAccess, Image, ImageTexture, Texture2D, image::Format};
use godot::prelude::*;

const TILE_SIDE: i32 = 16;
const TILE_BYTES: usize = 16 * 16 * 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HeldItemShape {
    Block,
    Tool,
    FlatItem,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HeldItemVisual {
    pub shape: HeldItemShape,
    pub color: [f32; 3],
    pub atlas_layer: usize,
}

const VISUALS: [Option<HeldItemVisual>; ITEM_ID_MAX as usize] = {
    use HeldItemShape::{Block, FlatItem, Tool};
    const fn v(
        shape: HeldItemShape,
        color: [f32; 3],
        atlas_layer: usize,
    ) -> Option<HeldItemVisual> {
        Some(HeldItemVisual {
            shape,
            color,
            atlas_layer,
        })
    }
    [
        None,                                 // 0: ITEM_NONE
        v(Block, [0.54, 0.54, 0.56], 0),      // 1: Stone
        v(Block, [0.53, 0.37, 0.24], 1),      // 2: Dirt
        v(Block, [0.40, 0.65, 0.30], 3),      // 3: Grass
        v(Block, [0.50, 0.50, 0.52], 5),      // 4: Stone Brick
        v(FlatItem, [0.18, 0.18, 0.20], 83),  // 5: Coal
        v(FlatItem, [0.76, 0.60, 0.48], 84),  // 6: Raw Iron
        v(FlatItem, [0.85, 0.86, 0.88], 85),  // 7: Iron Ingot
        v(Block, [0.46, 0.46, 0.48], 8),      // 8: Furnace
        v(Block, [0.84, 0.85, 0.87], 9),      // 9: Iron Block
        v(Tool, [0.56, 0.56, 0.58], 86),      // 10: Stone Pickaxe
        v(Tool, [0.84, 0.85, 0.88], 87),      // 11: Iron Pickaxe
        v(Tool, [0.42, 0.42, 0.44], 88),      // 12: Broken Stone Pickaxe
        v(Tool, [0.62, 0.63, 0.66], 89),      // 13: Broken Iron Pickaxe
        v(Block, [0.64, 0.45, 0.24], 10),     // 14: Chest
        v(Block, [0.98, 0.92, 0.62], 11),     // 15: Light Block
        v(Block, [0.48, 0.48, 0.50], 14),     // 16: Cobblestone
        v(Block, [0.62, 0.62, 0.64], 15),     // 17: Smooth Stone
        v(Block, [0.88, 0.83, 0.62], 16),     // 18: Sand
        v(Block, [0.56, 0.54, 0.54], 17),     // 19: Gravel
        v(Block, [0.46, 0.34, 0.21], 18),     // 20: Oak Log
        v(Block, [0.74, 0.58, 0.36], 20),     // 21: Oak Planks
        v(Block, [0.30, 0.58, 0.24], 12),     // 22: Leaves
        v(Block, [0.78, 0.90, 0.95], 13),     // 23: Glass
        v(Block, [0.66, 0.32, 0.24], 21),     // 24: Brick
        v(Block, [0.94, 0.94, 0.94], 22),     // 25: White Wool
        v(Block, [0.68, 0.35, 0.25], 23),     // 26: Roof Tile
        v(Block, [0.64, 0.67, 0.72], 24),     // 27: Clay
        v(Block, [0.95, 0.97, 0.99], 25),     // 28: Snow Block
        v(Block, [0.42, 0.52, 0.38], 27),     // 29: Mossy Cobblestone
        v(Tool, [0.56, 0.56, 0.58], 90),      // 30: Stone Hoe
        v(Tool, [0.84, 0.85, 0.88], 91),      // 31: Iron Hoe
        v(Tool, [0.42, 0.42, 0.44], 92),      // 32: Broken Stone Hoe
        v(Tool, [0.62, 0.63, 0.66], 93),      // 33: Broken Iron Hoe
        v(FlatItem, [0.46, 0.68, 0.28], 94),  // 34: Wheat Seeds
        v(FlatItem, [0.86, 0.75, 0.32], 95),  // 35: Wheat
        v(FlatItem, [0.78, 0.54, 0.26], 96),  // 36: Bread
        v(Tool, [0.58, 0.40, 0.22], 97),      // 37: Stick
        v(Block, [0.68, 0.48, 0.28], 57),     // 38: Workbench
        v(FlatItem, [0.92, 0.92, 0.88], 98),  // 39: Bone Meal
        v(FlatItem, [0.80, 0.64, 0.34], 99),  // 40: Potato
        v(FlatItem, [0.92, 0.50, 0.16], 100), // 41: Carrot
        v(FlatItem, [0.56, 0.64, 0.32], 101), // 42: Poisonous Potato
        v(FlatItem, [0.66, 0.48, 0.28], 102), // 43: Door
        v(Tool, [0.98, 0.78, 0.28], 103),     // 44: Torch
        v(FlatItem, [0.58, 0.32, 0.24], 104), // 45: Rotten Flesh
        v(FlatItem, [0.82, 0.24, 0.24], 105), // 46: Bed
        v(Tool, [0.70, 0.54, 0.32], 106),     // 47: Wooden Sword
        v(Tool, [0.56, 0.56, 0.58], 107),     // 48: Stone Sword
        v(Tool, [0.86, 0.87, 0.90], 108),     // 49: Iron Sword
        v(Tool, [0.52, 0.40, 0.24], 109),     // 50: Broken Wooden Sword
        v(Tool, [0.42, 0.42, 0.44], 110),     // 51: Broken Stone Sword
        v(Tool, [0.64, 0.65, 0.68], 111),     // 52: Broken Iron Sword
        v(FlatItem, [0.78, 0.30, 0.28], 81),  // 53: Raw Beef
        v(FlatItem, [0.52, 0.28, 0.18], 82),  // 54: Cooked Beef
        v(FlatItem, [0.76, 0.78, 0.82], 112), // 55: Empty Bucket
        v(FlatItem, [0.30, 0.56, 0.88], 113), // 56: Water Bucket
        v(FlatItem, [0.34, 0.62, 0.24], 164), // 57: Oak Sapling
        v(FlatItem, [0.82, 0.84, 0.88], 165), // 58: Iron Helmet
        v(FlatItem, [0.82, 0.84, 0.88], 166), // 59: Iron Chestplate
        v(FlatItem, [0.82, 0.84, 0.88], 167), // 60: Iron Leggings
        v(FlatItem, [0.82, 0.84, 0.88], 168), // 61: Iron Boots
        v(Tool, [0.64, 0.46, 0.26], 169),     // 62: Bow
        v(Tool, [0.72, 0.68, 0.58], 170),     // 63: Arrow
        v(Tool, [0.92, 0.90, 0.84], 171),     // 64: Bone
        v(Tool, [0.46, 0.34, 0.20], 172),     // 65: Broken Bow
    ]
};

pub(crate) fn item_visual(item_id: u16) -> Option<HeldItemVisual> {
    if item_id == ITEM_NONE {
        return None;
    }
    VISUALS.get(usize::from(item_id)).copied().flatten()
}

/// Extracts a 16x16 RGBA8 tile texture from the generated Pastelcraft atlas for one layer.
pub(crate) fn load_layer_texture(atlas_bytes: &[u8], layer: usize) -> Option<Gd<Texture2D>> {
    let offset = layer.checked_mul(ATLAS_LAYER_BYTES)?;
    let slice = atlas_bytes.get(offset..offset + TILE_BYTES)?;
    let mut packed = PackedByteArray::new();
    packed.resize(TILE_BYTES);
    packed.as_mut_slice().copy_from_slice(slice);
    let image = Image::create_from_data(TILE_SIDE, TILE_SIDE, false, Format::RGBA8, &packed)?;
    Some(ImageTexture::create_from_image(&image)?.upcast())
}

pub(crate) fn load_atlas_bytes() -> Option<Vec<u8>> {
    let bytes = FileAccess::get_file_as_bytes(ATLAS_PIXELS_PATH);
    let slice = bytes.as_slice();
    if slice.is_empty() || !slice.len().is_multiple_of(ATLAS_LAYER_BYTES) {
        return None;
    }
    Some(slice.to_vec())
}
