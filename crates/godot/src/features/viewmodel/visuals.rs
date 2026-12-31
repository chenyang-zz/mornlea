use domain::items::{
    ITEM_ACACIA_LEAVES, ITEM_ACACIA_LOG, ITEM_ACACIA_PLANKS, ITEM_ACACIA_SAPLING, ITEM_ALLIUM,
    ITEM_APPLE, ITEM_ARROW, ITEM_AZURE_BLUET, ITEM_BASALT, ITEM_BED, ITEM_BIRCH_LEAVES,
    ITEM_BIRCH_LOG, ITEM_BIRCH_PLANKS, ITEM_BIRCH_SAPLING, ITEM_BLUE_ICE, ITEM_BLUE_ORCHID,
    ITEM_BONE, ITEM_BONE_MEAL, ITEM_BOW, ITEM_BREAD, ITEM_BRICK, ITEM_BROKEN_BOW,
    ITEM_BROKEN_IRON_HOE, ITEM_BROKEN_IRON_PICKAXE, ITEM_BROKEN_IRON_SHOVEL,
    ITEM_BROKEN_IRON_SWORD, ITEM_BROKEN_SHEARS, ITEM_BROKEN_STONE_HOE, ITEM_BROKEN_STONE_PICKAXE,
    ITEM_BROKEN_STONE_SHOVEL, ITEM_BROKEN_STONE_SWORD, ITEM_BROKEN_WOODEN_SWORD,
    ITEM_BROWN_MUSHROOM, ITEM_CACTUS, ITEM_CARROT, ITEM_CHEST, ITEM_CLAY, ITEM_COAL,
    ITEM_COBBLED_DEEPSLATE, ITEM_COBBLESTONE, ITEM_COBBLESTONE_SLAB, ITEM_COBBLESTONE_STAIRS,
    ITEM_COBBLESTONE_WALL, ITEM_COOKED_BEEF, ITEM_COPPER_INGOT, ITEM_CORNFLOWER, ITEM_DANDELION,
    ITEM_DEEPSLATE, ITEM_DIAMOND, ITEM_DIRT, ITEM_DOOR, ITEM_DRAGON_EGG, ITEM_EMPTY_BUCKET,
    ITEM_FEATHER, ITEM_FERN, ITEM_FLINT, ITEM_FLINT_AND_STEEL, ITEM_FURNACE, ITEM_GLASS,
    ITEM_GLASS_PANE, ITEM_GOLD_INGOT, ITEM_GRASS, ITEM_GRAVEL, ITEM_GUNPOWDER, ITEM_IRON_BARS,
    ITEM_IRON_BLOCK, ITEM_IRON_BOOTS, ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET, ITEM_IRON_HOE,
    ITEM_IRON_INGOT, ITEM_IRON_LEGGINGS, ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL, ITEM_IRON_SWORD,
    ITEM_JUNGLE_LEAVES, ITEM_JUNGLE_LOG, ITEM_JUNGLE_PLANKS, ITEM_JUNGLE_SAPLING, ITEM_LADDER,
    ITEM_LAPIS_LAZULI, ITEM_LAVA_BUCKET, ITEM_LEAVES, ITEM_LIGHT_BLOCK, ITEM_LILY_OF_THE_VALLEY,
    ITEM_MELON, ITEM_MELON_SLICE, ITEM_MOSSY_COBBLESTONE, ITEM_NETHERRACK, ITEM_OAK_FENCE,
    ITEM_OAK_FENCE_GATE, ITEM_OAK_LOG, ITEM_OAK_PLANKS, ITEM_OAK_SLAB, ITEM_OAK_STAIRS,
    ITEM_OAK_TRAPDOOR, ITEM_OBSIDIAN, ITEM_OXEYE_DAISY, ITEM_POINTED_DRIPSTONE,
    ITEM_POISONOUS_POTATO, ITEM_POPPY, ITEM_POTATO, ITEM_PUMPKIN, ITEM_RAW_BEEF, ITEM_RAW_COPPER,
    ITEM_RAW_GOLD, ITEM_RAW_IRON, ITEM_RED_MUSHROOM, ITEM_RED_SAND, ITEM_REDSTONE, ITEM_ROOF_TILE,
    ITEM_ROTTEN_FLESH, ITEM_SAND, ITEM_SAPLING, ITEM_SHEARS, ITEM_SMOOTH_STONE, ITEM_SNOW_BLOCK,
    ITEM_SOUL_SOIL, ITEM_SPRUCE_LEAVES, ITEM_SPRUCE_LOG, ITEM_SPRUCE_PLANKS, ITEM_SPRUCE_SAPLING,
    ITEM_STICK, ITEM_STONE, ITEM_STONE_BRICK, ITEM_STONE_HOE, ITEM_STONE_PICKAXE,
    ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_SUGAR_CANE, ITEM_TNT, ITEM_TORCH, ITEM_WATER_BUCKET,
    ITEM_WHEAT, ITEM_WHEAT_SEEDS, ITEM_WHITE_CARPET, ITEM_WHITE_CONCRETE,
    ITEM_WHITE_CONCRETE_POWDER, ITEM_WHITE_WOOL, ITEM_WOODEN_SWORD, ITEM_WORKBENCH,
};

use crate::bridge::ATLAS_LAYER_BYTES;
use crate::texture_pack;
use godot::classes::{Image, ImageTexture, Texture2D, image::Format};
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

pub(super) const fn visual(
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

pub(crate) const fn item_visual(item_id: u16) -> Option<HeldItemVisual> {
    use HeldItemShape::{Block, FlatItem, Tool};
    match item_id {
        ITEM_STONE => visual(Block, [0.54, 0.54, 0.56], 0),
        ITEM_DIRT => visual(Block, [0.53, 0.37, 0.24], 1),
        ITEM_GRASS => visual(Block, [0.40, 0.65, 0.30], 3),
        ITEM_STONE_BRICK => visual(Block, [0.50, 0.50, 0.52], 5),
        ITEM_COAL => visual(FlatItem, [0.18, 0.18, 0.20], 83),
        ITEM_RAW_IRON => visual(FlatItem, [0.76, 0.60, 0.48], 84),
        ITEM_IRON_INGOT => visual(FlatItem, [0.85, 0.86, 0.88], 85),
        ITEM_FURNACE => visual(Block, [0.46, 0.46, 0.48], 8),
        ITEM_IRON_BLOCK => visual(Block, [0.84, 0.85, 0.87], 9),
        ITEM_STONE_PICKAXE => visual(Tool, [0.56, 0.56, 0.58], 86),
        ITEM_IRON_PICKAXE => visual(Tool, [0.84, 0.85, 0.88], 87),
        ITEM_BROKEN_STONE_PICKAXE => visual(Tool, [0.42, 0.42, 0.44], 88),
        ITEM_BROKEN_IRON_PICKAXE => visual(Tool, [0.62, 0.63, 0.66], 89),
        ITEM_CHEST => visual(Block, [0.64, 0.45, 0.24], 10),
        ITEM_LIGHT_BLOCK => visual(Block, [0.98, 0.92, 0.62], 11),
        ITEM_COBBLESTONE => visual(Block, [0.48, 0.48, 0.50], 14),
        ITEM_SMOOTH_STONE => visual(Block, [0.62, 0.62, 0.64], 15),
        ITEM_SAND => visual(Block, [0.88, 0.83, 0.62], 16),
        ITEM_GRAVEL => visual(Block, [0.56, 0.54, 0.54], 17),
        ITEM_OAK_LOG => visual(Block, [0.46, 0.34, 0.21], 18),
        ITEM_OAK_PLANKS => visual(Block, [0.74, 0.58, 0.36], 20),
        ITEM_LEAVES => visual(Block, [0.30, 0.58, 0.24], 12),
        ITEM_GLASS => visual(Block, [0.78, 0.90, 0.95], 13),
        ITEM_BRICK => visual(Block, [0.66, 0.32, 0.24], 21),
        ITEM_WHITE_WOOL => visual(Block, [0.94, 0.94, 0.94], 22),
        ITEM_ROOF_TILE => visual(Block, [0.68, 0.35, 0.25], 23),
        ITEM_CLAY => visual(Block, [0.64, 0.67, 0.72], 24),
        ITEM_SNOW_BLOCK => visual(Block, [0.95, 0.97, 0.99], 25),
        ITEM_MOSSY_COBBLESTONE => visual(Block, [0.42, 0.52, 0.38], 27),
        ITEM_STONE_HOE => visual(Tool, [0.56, 0.56, 0.58], 90),
        ITEM_IRON_HOE => visual(Tool, [0.84, 0.85, 0.88], 91),
        ITEM_BROKEN_STONE_HOE => visual(Tool, [0.42, 0.42, 0.44], 92),
        ITEM_BROKEN_IRON_HOE => visual(Tool, [0.62, 0.63, 0.66], 93),
        ITEM_WHEAT_SEEDS => visual(FlatItem, [0.46, 0.68, 0.28], 94),
        ITEM_WHEAT => visual(FlatItem, [0.86, 0.75, 0.32], 95),
        ITEM_BREAD => visual(FlatItem, [0.78, 0.54, 0.26], 96),
        ITEM_STICK => visual(Tool, [0.58, 0.40, 0.22], 97),
        ITEM_WORKBENCH => visual(Block, [0.68, 0.48, 0.28], 57),
        ITEM_BONE_MEAL => visual(FlatItem, [0.92, 0.92, 0.88], 98),
        ITEM_POTATO => visual(FlatItem, [0.80, 0.64, 0.34], 99),
        ITEM_CARROT => visual(FlatItem, [0.92, 0.50, 0.16], 100),
        ITEM_POISONOUS_POTATO => visual(FlatItem, [0.56, 0.64, 0.32], 101),
        ITEM_DOOR => visual(FlatItem, [0.66, 0.48, 0.28], 102),
        ITEM_TORCH => visual(Tool, [0.98, 0.78, 0.28], 103),
        ITEM_ROTTEN_FLESH => visual(FlatItem, [0.58, 0.32, 0.24], 104),
        ITEM_BED => visual(FlatItem, [0.82, 0.24, 0.24], 105),
        ITEM_WOODEN_SWORD => visual(Tool, [0.70, 0.54, 0.32], 106),
        ITEM_STONE_SWORD => visual(Tool, [0.56, 0.56, 0.58], 107),
        ITEM_IRON_SWORD => visual(Tool, [0.86, 0.87, 0.90], 108),
        ITEM_BROKEN_WOODEN_SWORD => visual(Tool, [0.52, 0.40, 0.24], 109),
        ITEM_BROKEN_STONE_SWORD => visual(Tool, [0.42, 0.42, 0.44], 110),
        ITEM_BROKEN_IRON_SWORD => visual(Tool, [0.64, 0.65, 0.68], 111),
        ITEM_RAW_BEEF => visual(FlatItem, [0.78, 0.30, 0.28], 81),
        ITEM_COOKED_BEEF => visual(FlatItem, [0.52, 0.28, 0.18], 82),
        ITEM_EMPTY_BUCKET => visual(FlatItem, [0.76, 0.78, 0.82], 112),
        ITEM_WATER_BUCKET => visual(FlatItem, [0.30, 0.56, 0.88], 113),
        ITEM_SAPLING => visual(FlatItem, [0.34, 0.62, 0.24], 164),
        ITEM_IRON_HELMET => visual(FlatItem, [0.82, 0.84, 0.88], 165),
        ITEM_IRON_CHESTPLATE => visual(FlatItem, [0.82, 0.84, 0.88], 166),
        ITEM_IRON_LEGGINGS => visual(FlatItem, [0.82, 0.84, 0.88], 167),
        ITEM_IRON_BOOTS => visual(FlatItem, [0.82, 0.84, 0.88], 168),
        ITEM_BOW => visual(Tool, [0.64, 0.46, 0.26], 169),
        ITEM_ARROW => visual(Tool, [0.72, 0.68, 0.58], 170),
        ITEM_BONE => visual(Tool, [0.92, 0.90, 0.84], 171),
        ITEM_BROKEN_BOW => visual(Tool, [0.46, 0.34, 0.20], 172),
        ITEM_STONE_SHOVEL => visual(Tool, [0.60, 0.58, 0.54], 173),
        ITEM_IRON_SHOVEL => visual(Tool, [0.80, 0.86, 0.90], 174),
        ITEM_BROKEN_STONE_SHOVEL => visual(Tool, [0.46, 0.44, 0.40], 175),
        ITEM_BROKEN_IRON_SHOVEL => visual(Tool, [0.58, 0.64, 0.68], 176),
        ITEM_SHEARS => visual(Tool, [0.72, 0.76, 0.84], 177),
        ITEM_BROKEN_SHEARS => visual(Tool, [0.52, 0.54, 0.60], 178),
        ITEM_FLINT => visual(FlatItem, [0.34, 0.36, 0.42], 179),
        ITEM_FEATHER => visual(FlatItem, [0.95, 0.93, 0.89], 180),
        ITEM_DEEPSLATE => visual(Block, [0.30, 0.31, 0.35], 183),
        ITEM_COBBLED_DEEPSLATE => visual(Block, [0.27, 0.28, 0.32], 184),
        ITEM_RAW_COPPER => visual(FlatItem, [0.78, 0.48, 0.34], 197),
        ITEM_COPPER_INGOT => visual(FlatItem, [0.84, 0.50, 0.36], 198),
        ITEM_RAW_GOLD => visual(FlatItem, [0.94, 0.78, 0.30], 199),
        ITEM_GOLD_INGOT => visual(FlatItem, [0.96, 0.82, 0.34], 200),
        ITEM_REDSTONE => visual(FlatItem, [0.84, 0.20, 0.20], 201),
        ITEM_LAPIS_LAZULI => visual(FlatItem, [0.24, 0.40, 0.84], 202),
        ITEM_DIAMOND => visual(FlatItem, [0.38, 0.88, 0.92], 203),
        ITEM_BIRCH_LOG => visual(Block, [0.84, 0.82, 0.78], 204),
        ITEM_SPRUCE_LOG => visual(Block, [0.34, 0.22, 0.14], 206),
        ITEM_JUNGLE_LOG => visual(Block, [0.42, 0.37, 0.23], 208),
        ITEM_ACACIA_LOG => visual(Block, [0.46, 0.44, 0.41], 210),
        ITEM_BIRCH_PLANKS => visual(Block, [0.85, 0.75, 0.54], 212),
        ITEM_SPRUCE_PLANKS => visual(Block, [0.39, 0.25, 0.15], 213),
        ITEM_JUNGLE_PLANKS => visual(Block, [0.68, 0.46, 0.34], 214),
        ITEM_ACACIA_PLANKS => visual(Block, [0.69, 0.35, 0.17], 215),
        ITEM_BIRCH_LEAVES => visual(Block, [0.51, 0.71, 0.25], 222),
        ITEM_SPRUCE_LEAVES => visual(Block, [0.21, 0.39, 0.30], 223),
        ITEM_JUNGLE_LEAVES => visual(Block, [0.30, 0.62, 0.20], 224),
        ITEM_ACACIA_LEAVES => visual(Block, [0.48, 0.57, 0.21], 225),
        ITEM_BIRCH_SAPLING => visual(FlatItem, [0.59, 0.73, 0.38], 226),
        ITEM_SPRUCE_SAPLING => visual(FlatItem, [0.23, 0.39, 0.30], 227),
        ITEM_JUNGLE_SAPLING => visual(FlatItem, [0.32, 0.55, 0.20], 228),
        ITEM_ACACIA_SAPLING => visual(FlatItem, [0.47, 0.52, 0.26], 229),
        ITEM_DANDELION => visual(FlatItem, [0.92, 0.82, 0.20], 230),
        ITEM_POPPY => visual(FlatItem, [0.84, 0.24, 0.20], 231),
        ITEM_BLUE_ORCHID => visual(FlatItem, [0.30, 0.72, 0.84], 232),
        ITEM_ALLIUM => visual(FlatItem, [0.74, 0.48, 0.82], 233),
        ITEM_AZURE_BLUET => visual(FlatItem, [0.84, 0.88, 0.86], 234),
        ITEM_OXEYE_DAISY => visual(FlatItem, [0.90, 0.90, 0.76], 235),
        ITEM_CORNFLOWER => visual(FlatItem, [0.28, 0.48, 0.82], 236),
        ITEM_LILY_OF_THE_VALLEY => visual(FlatItem, [0.88, 0.92, 0.88], 237),
        ITEM_FERN => visual(FlatItem, [0.28, 0.59, 0.19], 238),
        ITEM_SUGAR_CANE => visual(FlatItem, [0.50, 0.71, 0.28], 243),
        ITEM_CACTUS => visual(Block, [0.31, 0.56, 0.27], 217),
        ITEM_BROWN_MUSHROOM => visual(FlatItem, [0.65, 0.50, 0.37], 244),
        ITEM_RED_MUSHROOM => visual(FlatItem, [0.82, 0.30, 0.26], 245),
        ITEM_PUMPKIN => visual(Block, [0.85, 0.47, 0.15], 219),
        ITEM_MELON => visual(Block, [0.44, 0.63, 0.21], 221),
        ITEM_MELON_SLICE => visual(FlatItem, [0.82, 0.32, 0.28], 246),
        ITEM_OAK_STAIRS => visual(Block, [0.74, 0.58, 0.36], 20),
        ITEM_COBBLESTONE_STAIRS => visual(Block, [0.48, 0.48, 0.50], 14),
        ITEM_OAK_SLAB => visual(Block, [0.74, 0.58, 0.36], 20),
        ITEM_COBBLESTONE_SLAB => visual(Block, [0.48, 0.48, 0.50], 14),
        ITEM_OAK_FENCE => visual(Block, [0.74, 0.58, 0.36], 20),
        ITEM_OAK_FENCE_GATE => visual(Block, [0.74, 0.58, 0.36], 20),
        ITEM_OAK_TRAPDOOR => visual(FlatItem, [0.68, 0.52, 0.32], 247),
        ITEM_LADDER => visual(FlatItem, [0.62, 0.46, 0.26], 248),
        ITEM_COBBLESTONE_WALL => visual(Block, [0.48, 0.48, 0.50], 14),
        ITEM_GLASS_PANE => visual(FlatItem, [0.78, 0.90, 0.95], 13),
        ITEM_IRON_BARS => visual(FlatItem, [0.52, 0.55, 0.60], 249),
        ITEM_WHITE_CARPET => visual(Block, [0.94, 0.94, 0.94], 22),
        ITEM_LAVA_BUCKET => visual(FlatItem, [0.94, 0.44, 0.12], 256),
        ITEM_OBSIDIAN => visual(Block, [0.14, 0.10, 0.22], 250),
        ITEM_BASALT => visual(Block, [0.32, 0.33, 0.36], 251),
        ITEM_SOUL_SOIL => visual(Block, [0.36, 0.28, 0.23], 253),
        ITEM_BLUE_ICE => visual(Block, [0.46, 0.72, 0.96], 254),
        ITEM_RED_SAND => visual(Block, [0.79, 0.42, 0.20], 445),
        ITEM_WHITE_CONCRETE_POWDER => visual(Block, [0.89, 0.90, 0.91], 446),
        ITEM_WHITE_CONCRETE => visual(Block, [0.83, 0.85, 0.86], 447),
        ITEM_DRAGON_EGG => visual(Block, [0.16, 0.10, 0.22], 448),
        ITEM_POINTED_DRIPSTONE => visual(FlatItem, [0.54, 0.44, 0.35], 450),
        ITEM_APPLE => visual(FlatItem, [0.84, 0.16, 0.16], 451),
        ITEM_FLINT_AND_STEEL => visual(Tool, [0.64, 0.66, 0.72], 454),
        ITEM_NETHERRACK => visual(Block, [0.46, 0.21, 0.21], 453),
        ITEM_TNT => visual(Block, [0.84, 0.22, 0.18], 455),
        ITEM_GUNPOWDER => visual(FlatItem, [0.44, 0.44, 0.46], 458),
        _ => match super::equipment::equipment_item_visual(item_id) {
            Some(v) => Some(v),
            None => super::survival::survival_item_visual(item_id),
        },
    }
}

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
    let bytes = texture_pack::active_pixels()?;
    if bytes.is_empty() || !bytes.len().is_multiple_of(ATLAS_LAYER_BYTES) {
        return None;
    }
    Some(bytes.to_vec())
}
