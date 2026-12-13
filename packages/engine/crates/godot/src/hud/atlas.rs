//! Bake the HUD sheet once per canvas from Mornlea's registered material layers
//! and the original bitmap glyphs and meter silhouettes.

use crate::bridge::{ATLAS_LAYER_BYTES, ATLAS_PIXELS_PATH};
use domain::items::ITEM_ID_MAX;
use godot::classes::FileAccess;
use godot::prelude::*;

mod font;
mod meters;

pub(super) use font::{DIGIT_HEIGHT, DIGIT_WIDTH, LETTER_HEIGHT, letter};
pub(super) use meters::{
    AIR, ARMOR, FOOD, HARDCORE_HEART_FLASH, HARDCORE_HEARTS, HEART, HEART_FLASH, HEART_VARIANTS,
    HUNGER_FOOD,
};
pub(super) const DIGITS: usize = AIR + 3;
pub(super) const TILES: usize = meters::END;
pub(super) const TILE_BYTES: usize = 16 * 16 * 4;

pub(super) enum Icon {
    Flat(usize, Option<&'static str>),
    Block(usize, usize, Option<(&'static str, &'static str)>),
}

// Item id is the stable index. Layer numbers refer to the project's RGBA8
// material atlas. A block samples its top and side, a sprite uses mip zero.
pub(super) const ITEMS: [(&str, Icon); ITEM_ID_MAX as usize] = {
    use Icon::*;
    [
        ("", Flat(0, None)),
        ("Stone", Block(0, 0, Some(("stone", "stone")))),
        ("Dirt", Block(1, 1, Some(("dirt", "dirt")))),
        (
            "Grass",
            Block(2, 3, Some(("grass_block_top", "grass_block_side"))),
        ),
        (
            "Stone Bricks",
            Block(5, 5, Some(("stone_bricks", "stone_bricks"))),
        ),
        ("Coal", Flat(83, Some("item/coal"))),
        ("Raw Iron", Flat(84, Some("item/raw_iron"))),
        ("Iron Ingot", Flat(85, Some("item/iron_ingot"))),
        (
            "Furnace",
            Block(0, 8, Some(("furnace_top", "furnace_side"))),
        ),
        (
            "Iron Block",
            Block(9, 9, Some(("iron_block", "iron_block"))),
        ),
        ("Stone Pickaxe", Flat(86, Some("item/stone_pickaxe"))),
        ("Iron Pickaxe", Flat(87, Some("item/iron_pickaxe"))),
        ("Broken Stone Pickaxe", Flat(88, None)),
        ("Broken Iron Pickaxe", Flat(89, None)),
        ("Chest", Block(10, 10, None)),
        ("Light Block", Block(11, 11, None)),
        (
            "Cobblestone",
            Block(14, 14, Some(("cobblestone", "cobblestone"))),
        ),
        (
            "Smooth Stone",
            Block(15, 15, Some(("smooth_stone", "smooth_stone"))),
        ),
        ("Sand", Block(16, 16, Some(("sand", "sand")))),
        ("Gravel", Block(17, 17, Some(("gravel", "gravel")))),
        ("Oak Log", Block(19, 18, Some(("oak_log_top", "oak_log")))),
        (
            "Oak Planks",
            Block(20, 20, Some(("oak_planks", "oak_planks"))),
        ),
        ("Leaves", Block(12, 12, Some(("oak_leaves", "oak_leaves")))),
        ("Glass", Block(13, 13, Some(("glass", "glass")))),
        ("Brick", Block(21, 21, Some(("bricks", "bricks")))),
        (
            "White Wool",
            Block(22, 22, Some(("white_wool", "white_wool"))),
        ),
        ("Roof Tile", Block(23, 23, None)),
        ("Clay", Block(24, 24, Some(("clay", "clay")))),
        ("Snow Block", Block(25, 26, Some(("snow", "snow")))),
        (
            "Mossy Cobblestone",
            Block(27, 27, Some(("mossy_cobblestone", "mossy_cobblestone"))),
        ),
        ("Stone Hoe", Flat(90, Some("item/stone_hoe"))),
        ("Iron Hoe", Flat(91, Some("item/iron_hoe"))),
        ("Broken Stone Hoe", Flat(92, None)),
        ("Broken Iron Hoe", Flat(93, None)),
        ("Wheat Seeds", Flat(94, Some("item/wheat_seeds"))),
        ("Wheat", Flat(95, Some("item/wheat"))),
        ("Bread", Flat(96, Some("item/bread"))),
        ("Stick", Flat(97, Some("item/stick"))),
        (
            "Workbench",
            Block(56, 57, Some(("crafting_table_top", "crafting_table_side"))),
        ),
        ("Bone Meal", Flat(98, Some("item/bone_meal"))),
        ("Potato", Flat(99, Some("item/potato"))),
        ("Carrot", Flat(100, Some("item/carrot"))),
        ("Poisonous Potato", Flat(101, Some("item/poisonous_potato"))),
        ("Door", Flat(102, Some("item/oak_door"))),
        ("Torch", Flat(103, Some("block/torch"))),
        ("Rotten Flesh", Flat(104, Some("item/rotten_flesh"))),
        ("Bed", Flat(105, None)),
        ("Wooden Sword", Flat(106, Some("item/wooden_sword"))),
        ("Stone Sword", Flat(107, Some("item/stone_sword"))),
        ("Iron Sword", Flat(108, Some("item/iron_sword"))),
        ("Broken Wooden Sword", Flat(109, None)),
        ("Broken Stone Sword", Flat(110, None)),
        ("Broken Iron Sword", Flat(111, None)),
        ("Raw Beef", Flat(81, Some("item/beef"))),
        ("Cooked Beef", Flat(82, Some("item/cooked_beef"))),
        ("Bucket", Flat(112, Some("item/bucket"))),
        ("Water Bucket", Flat(113, Some("item/water_bucket"))),
        ("Oak Sapling", Flat(164, Some("block/oak_sapling"))),
        ("Iron Helmet", Flat(165, Some("item/iron_helmet"))),
        ("Iron Chestplate", Flat(166, Some("item/iron_chestplate"))),
        ("Iron Leggings", Flat(167, Some("item/iron_leggings"))),
        ("Iron Boots", Flat(168, Some("item/iron_boots"))),
        ("Bow", Flat(169, Some("item/bow"))),
        ("Arrow", Flat(170, Some("item/arrow"))),
        ("Bone", Flat(171, Some("item/bone"))),
        ("Broken Bow", Flat(172, None)),
    ]
};

pub(super) fn item_name(id: u16) -> &'static str {
    ITEMS[id as usize].0
}

fn block_pixel(x: usize, y: usize) -> Option<(bool, usize, usize, u16)> {
    let edge = x.min(15 - x);
    let slope = edge / 2;
    if !(3 - slope..=11 + slope).contains(&y) {
        return None;
    }
    if y <= 4 + slope {
        let depth = 2 * y as i32 - 8;
        let x = x as i32;
        let texel = |a: i32| a.clamp(0, 15) as usize;
        Some((true, texel(depth + x), texel(depth + 15 - x), 255))
    } else {
        Some((
            false,
            (x % 8) * 2 + 1,
            (y - 5 - slope) * 2 + 1,
            if x < 8 { 218 } else { 158 },
        ))
    }
}

pub(super) fn block(tile: &mut [u8], top: &[u8], side: &[u8]) {
    for (i, pixel) in tile.chunks_exact_mut(4).enumerate() {
        if let Some((upper, u, v, shade)) = block_pixel(i % 16, i / 16) {
            let offset = (u + 16 * v) * 4;
            let source = if upper { top } else { side };
            for c in 0..3 {
                pixel[c] = (u16::from(source[offset + c]) * shade / 255) as u8;
            }
            pixel[3] = source[offset + 3];
        }
    }
}

fn icons(source: &[u8], dest: &mut [u8]) -> Option<()> {
    let layer = |id: usize| {
        let start = id * ATLAS_LAYER_BYTES;
        source.get(start..start + TILE_BYTES)
    };
    for (tile, (_, icon)) in dest.chunks_exact_mut(TILE_BYTES).zip(ITEMS).skip(1) {
        match icon {
            Icon::Flat(id, _) => tile.copy_from_slice(layer(id)?),
            Icon::Block(top, side, _) => block(tile, layer(top)?, layer(side)?),
        }
    }
    Some(())
}

fn bake(source: &[u8], dest: &mut [u8]) -> Option<()> {
    if !source.len().is_multiple_of(ATLAS_LAYER_BYTES) || dest.len() != TILES * TILE_BYTES {
        return None;
    }
    icons(source, &mut dest[..HEART * TILE_BYTES])?;
    for (i, pixel) in dest[HEART * TILE_BYTES..].chunks_exact_mut(4).enumerate() {
        let tile = HEART + i / 256;
        let (x, y) = (i % 16, i / 16 % 16);
        let rgba = if (DIGITS..HEART_VARIANTS).contains(&tile) {
            font::pixel(tile - DIGITS, x, y)
        } else {
            meters::pixel(tile, x, y)
        };
        pixel.copy_from_slice(&rgba.to_be_bytes());
    }
    Some(())
}

pub(super) fn pixels() -> Option<PackedByteArray> {
    let source = FileAccess::get_file_as_bytes(ATLAS_PIXELS_PATH);
    let mut pixels = PackedByteArray::new();
    pixels.resize(TILES * TILE_BYTES);
    bake(source.as_slice(), pixels.as_mut_slice())?;
    Some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registered_items_have_visible_icons_and_mip_offsets_are_bounded() {
        let src =
            include_bytes!("../../../../../../apps/mornlea-godot/assets/generated/atlas.rgba8");
        let mut pixels = vec![0; TILE_BYTES * TILES];
        assert!(bake(&src[..src.len() - ATLAS_LAYER_BYTES], &mut pixels).is_none());
        bake(src, &mut pixels).unwrap();
        assert!(pixels[..TILE_BYTES].iter().all(|n| *n == 0));
        for (i, tile) in pixels.chunks_exact(TILE_BYTES).enumerate().skip(1) {
            assert!(tile.chunks_exact(4).any(|p| p[3] != 0), "tile {i} is empty");
        }
    }

    #[test]
    fn item_names_fit_the_bitmap_alphabet() {
        let fallback = letter('?');
        assert_eq!(letter('雪'), fallback);
        for (name, _) in ITEMS {
            for ch in name.chars() {
                let (tile, width) = letter(ch);
                assert!(width > 0);
                if ch == ' ' {
                    assert!(tile.is_none());
                } else {
                    assert!(
                        tile.is_some() && (tile, width) != fallback,
                        "{ch} in {name}"
                    );
                }
            }
        }
    }

    #[test]
    fn heart_variants_keep_their_half_fill_and_flash_outline() {
        for variant in 0..6 {
            let base = if variant == 0 {
                HEART
            } else {
                HEART_VARIANTS + (variant - 1) * 3
            };
            let hardcore = HARDCORE_HEARTS + variant * 3;
            for group in [base, hardcore] {
                let color = |fill, x| meters::pixel(group + fill, x, 3);
                assert_eq!(color(1, 2), color(2, 2));
                assert_ne!(color(1, 2), color(0, 2));
                assert_eq!(color(1, 6), color(0, 6));
            }
            for (group, flash) in [(base, HEART_FLASH), (hardcore, HARDCORE_HEART_FLASH)] {
                let outline = meters::pixel(group, 1, 0).to_be_bytes();
                let flash = meters::pixel(flash + variant * 3, 1, 0).to_be_bytes();
                assert!(flash[0] > outline[0] && flash[1] > outline[1]);
                assert_eq!(flash[3], outline[3]);
            }
        }
    }
}
