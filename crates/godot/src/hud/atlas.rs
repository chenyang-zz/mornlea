use std::cell::{Cell, RefCell};

use crate::bridge::ATLAS_LAYER_BYTES;
use crate::texture_pack;
use domain::items::ITEM_ID_MAX;
use godot::classes::{Image, ImageTexture, Texture2D, image::Format};
use godot::prelude::*;

mod equipment;
mod font;
mod meters;
mod survival;

pub(super) use font::{DIGIT_HEIGHT, DIGIT_WIDTH, LETTER_HEIGHT, letter};
pub(super) use meters::{
    AIR, ARMOR, FOOD, HARDCORE_HEART_FLASH, HARDCORE_HEARTS, HEART, HEART_FLASH, HEART_VARIANTS,
    HUNGER_FOOD,
};
pub(super) const DIGITS: usize = AIR + 3;
const TILES: usize = meters::END;
const TILE_BYTES: usize = 16 * 16 * 4;

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Flat(usize),
    Block(usize, usize),
}

const BASE_ITEMS: [(&str, Icon); 132] = {
    use Icon::*;
    [
        ("", Flat(0)),
        ("Stone", Block(0, 0)),
        ("Dirt", Block(1, 1)),
        ("Grass", Block(2, 3)),
        ("Stone Bricks", Block(5, 5)),
        ("Coal", Flat(83)),
        ("Raw Iron", Flat(84)),
        ("Iron Ingot", Flat(85)),
        ("Furnace", Block(0, 8)),
        ("Iron Block", Block(9, 9)),
        ("Stone Pickaxe", Flat(86)),
        ("Iron Pickaxe", Flat(87)),
        ("Broken Stone Pickaxe", Flat(88)),
        ("Broken Iron Pickaxe", Flat(89)),
        ("Chest", Block(10, 10)),
        ("Light Block", Block(11, 11)),
        ("Cobblestone", Block(14, 14)),
        ("Smooth Stone", Block(15, 15)),
        ("Sand", Block(16, 16)),
        ("Gravel", Block(17, 17)),
        ("Oak Log", Block(19, 18)),
        ("Oak Planks", Block(20, 20)),
        ("Leaves", Block(12, 12)),
        ("Glass", Block(13, 13)),
        ("Brick", Block(21, 21)),
        ("White Wool", Block(22, 22)),
        ("Roof Tile", Block(23, 23)),
        ("Clay", Block(24, 24)),
        ("Snow Block", Block(25, 26)),
        ("Mossy Cobblestone", Block(27, 27)),
        ("Stone Hoe", Flat(90)),
        ("Iron Hoe", Flat(91)),
        ("Broken Stone Hoe", Flat(92)),
        ("Broken Iron Hoe", Flat(93)),
        ("Wheat Seeds", Flat(94)),
        ("Wheat", Flat(95)),
        ("Bread", Flat(96)),
        ("Stick", Flat(97)),
        ("Workbench", Block(56, 57)),
        ("Bone Meal", Flat(98)),
        ("Potato", Flat(99)),
        ("Carrot", Flat(100)),
        ("Poisonous Potato", Flat(101)),
        ("Door", Flat(102)),
        ("Torch", Flat(103)),
        ("Rotten Flesh", Flat(104)),
        ("Bed", Flat(105)),
        ("Wooden Sword", Flat(106)),
        ("Stone Sword", Flat(107)),
        ("Iron Sword", Flat(108)),
        ("Broken Wooden Sword", Flat(109)),
        ("Broken Stone Sword", Flat(110)),
        ("Broken Iron Sword", Flat(111)),
        ("Raw Beef", Flat(81)),
        ("Cooked Beef", Flat(82)),
        ("Bucket", Flat(112)),
        ("Water Bucket", Flat(113)),
        ("Oak Sapling", Flat(164)),
        ("Iron Helmet", Flat(165)),
        ("Iron Chestplate", Flat(166)),
        ("Iron Leggings", Flat(167)),
        ("Iron Boots", Flat(168)),
        ("Bow", Flat(169)),
        ("Arrow", Flat(170)),
        ("Bone", Flat(171)),
        ("Broken Bow", Flat(172)),
        ("Stone Shovel", Flat(173)),
        ("Iron Shovel", Flat(174)),
        ("Broken Stone Shovel", Flat(175)),
        ("Broken Iron Shovel", Flat(176)),
        ("Shears", Flat(177)),
        ("Broken Shears", Flat(178)),
        ("Flint", Flat(179)),
        ("Feather", Flat(180)),
        ("Deepslate", Block(182, 183)),
        ("Cobbled Deepslate", Block(184, 184)),
        ("Raw Copper", Flat(197)),
        ("Copper Ingot", Flat(198)),
        ("Raw Gold", Flat(199)),
        ("Gold Ingot", Flat(200)),
        ("Redstone", Flat(201)),
        ("Lapis Lazuli", Flat(202)),
        ("Diamond", Flat(203)),
        ("Birch Log", Block(205, 204)),
        ("Spruce Log", Block(207, 206)),
        ("Jungle Log", Block(209, 208)),
        ("Acacia Log", Block(211, 210)),
        ("Birch Planks", Block(212, 212)),
        ("Spruce Planks", Block(213, 213)),
        ("Jungle Planks", Block(214, 214)),
        ("Acacia Planks", Block(215, 215)),
        ("Birch Leaves", Block(222, 222)),
        ("Spruce Leaves", Block(223, 223)),
        ("Jungle Leaves", Block(224, 224)),
        ("Acacia Leaves", Block(225, 225)),
        ("Birch Sapling", Flat(226)),
        ("Spruce Sapling", Flat(227)),
        ("Jungle Sapling", Flat(228)),
        ("Acacia Sapling", Flat(229)),
        ("Dandelion", Flat(230)),
        ("Poppy", Flat(231)),
        ("Blue Orchid", Flat(232)),
        ("Allium", Flat(233)),
        ("Azure Bluet", Flat(234)),
        ("Oxeye Daisy", Flat(235)),
        ("Cornflower", Flat(236)),
        ("Lily of the Valley", Flat(237)),
        ("Fern", Flat(238)),
        ("Sugar Cane", Flat(243)),
        ("Cactus", Block(216, 217)),
        ("Brown Mushroom", Flat(244)),
        ("Red Mushroom", Flat(245)),
        ("Pumpkin", Block(218, 219)),
        ("Melon", Block(220, 221)),
        ("Melon Slice", Flat(246)),
        ("Oak Stairs", Block(20, 20)),
        ("Cobblestone Stairs", Block(14, 14)),
        ("Oak Slab", Block(20, 20)),
        ("Cobblestone Slab", Block(14, 14)),
        ("Oak Fence", Block(20, 20)),
        ("Oak Fence Gate", Block(20, 20)),
        ("Oak Trapdoor", Flat(247)),
        ("Ladder", Flat(248)),
        ("Cobblestone Wall", Block(14, 14)),
        ("Glass Pane", Flat(13)),
        ("Iron Bars", Flat(249)),
        ("White Carpet", Block(22, 22)),
        ("Lava Bucket", Flat(256)),
        ("Obsidian", Block(250, 250)),
        ("Basalt", Block(252, 251)),
        ("Soul Soil", Block(253, 253)),
        ("Blue Ice", Block(254, 254)),
    ]
};

const GRAVITY_ITEMS: [(&str, Icon); 5] = {
    use Icon::*;
    [
        ("Red Sand", Block(445, 445)),
        ("White Concrete Powder", Block(446, 446)),
        ("White Concrete", Block(447, 447)),
        ("Dragon Egg", Block(448, 448)),
        ("Pointed Dripstone", Flat(450)),
    ]
};

const LEAF_LOOT_ITEMS: [(&str, Icon); 1] = [("Apple", Icon::Flat(451))];

const FIRE_ITEMS: [(&str, Icon); 2] = [
    ("Flint and Steel", Icon::Flat(454)),
    ("Netherrack", Icon::Block(453, 453)),
];

const EXPLOSION_ITEMS: [(&str, Icon); 2] = [
    ("TNT", Icon::Block(456, 455)),
    ("Gunpowder", Icon::Flat(458)),
];

const LUMINOUS_ITEMS: [(&str, Icon); 10] = {
    use Icon::*;
    [
        ("Redstone Torch", Flat(459)),
        ("Sea Lantern", Block(461, 461)),
        ("Jack o'Lantern", Block(218, 462)),
        ("Soul Torch", Flat(463)),
        ("Soul Lantern", Block(464, 464)),
        ("Soul Campfire", Block(465, 268)),
        ("Redstone Lamp", Block(466, 466)),
        ("Shroomlight", Block(468, 468)),
        ("Magma Block", Block(469, 469)),
        ("Crying Obsidian", Block(470, 470)),
    ]
};

const fn concat_items() -> [(&'static str, Icon); ITEM_ID_MAX as usize] {
    assert!(
        BASE_ITEMS.len()
            + survival::SURVIVAL_ITEMS.len()
            + GRAVITY_ITEMS.len()
            + LEAF_LOOT_ITEMS.len()
            + FIRE_ITEMS.len()
            + EXPLOSION_ITEMS.len()
            + LUMINOUS_ITEMS.len()
            + equipment::EQUIPMENT_ITEMS.len()
            == ITEM_ID_MAX as usize
    );
    let mut out = [("", Icon::Flat(0)); ITEM_ID_MAX as usize];
    let mut i = 0;
    while i < BASE_ITEMS.len() {
        out[i] = BASE_ITEMS[i];
        i += 1;
    }
    let mut j = 0;
    while j < survival::SURVIVAL_ITEMS.len() {
        out[BASE_ITEMS.len() + j] = survival::SURVIVAL_ITEMS[j];
        j += 1;
    }
    let mut k = 0;
    while k < GRAVITY_ITEMS.len() {
        out[BASE_ITEMS.len() + survival::SURVIVAL_ITEMS.len() + k] = GRAVITY_ITEMS[k];
        k += 1;
    }
    let mut m = 0;
    while m < LEAF_LOOT_ITEMS.len() {
        out[BASE_ITEMS.len() + survival::SURVIVAL_ITEMS.len() + GRAVITY_ITEMS.len() + m] =
            LEAF_LOOT_ITEMS[m];
        m += 1;
    }
    let mut n = 0;
    while n < FIRE_ITEMS.len() {
        out[BASE_ITEMS.len()
            + survival::SURVIVAL_ITEMS.len()
            + GRAVITY_ITEMS.len()
            + LEAF_LOOT_ITEMS.len()
            + n] = FIRE_ITEMS[n];
        n += 1;
    }
    let mut p = 0;
    while p < EXPLOSION_ITEMS.len() {
        out[BASE_ITEMS.len()
            + survival::SURVIVAL_ITEMS.len()
            + GRAVITY_ITEMS.len()
            + LEAF_LOOT_ITEMS.len()
            + FIRE_ITEMS.len()
            + p] = EXPLOSION_ITEMS[p];
        p += 1;
    }
    let mut q = 0;
    while q < LUMINOUS_ITEMS.len() {
        out[BASE_ITEMS.len()
            + survival::SURVIVAL_ITEMS.len()
            + GRAVITY_ITEMS.len()
            + LEAF_LOOT_ITEMS.len()
            + FIRE_ITEMS.len()
            + EXPLOSION_ITEMS.len()
            + q] = LUMINOUS_ITEMS[q];
        q += 1;
    }
    let equip_offset = BASE_ITEMS.len()
        + survival::SURVIVAL_ITEMS.len()
        + GRAVITY_ITEMS.len()
        + LEAF_LOOT_ITEMS.len()
        + FIRE_ITEMS.len()
        + EXPLOSION_ITEMS.len()
        + LUMINOUS_ITEMS.len();
    let mut r = 0;
    while r < equipment::EQUIPMENT_ITEMS.len() {
        out[equip_offset + r] = equipment::EQUIPMENT_ITEMS[r];
        r += 1;
    }
    out
}

const ITEMS: [(&str, Icon); ITEM_ID_MAX as usize] = concat_items();

pub(crate) fn item_name(id: u16) -> &'static str {
    ITEMS.get(id as usize).map_or("", |(name, _)| *name)
}

fn block_pixel(x: usize, y: usize, top: usize, side: usize) -> Option<(usize, usize, usize, u16)> {
    let edge = x.min(15 - x);
    let slope = edge / 2;
    if !(3 - slope..=11 + slope).contains(&y) {
        return None;
    }
    if y <= 4 + slope {
        let depth = 2 * y as i32 - 8;
        let x = x as i32;
        let texel = |a: i32| a.clamp(0, 15) as usize;
        Some((top, texel(depth + x), texel(depth + 15 - x), 255))
    } else {
        Some((
            side,
            (x % 8) * 2 + 1,
            (y - 5 - slope) * 2 + 1,
            if x < 8 { 218 } else { 158 },
        ))
    }
}

fn icons(source: &[u8], dest: &mut [u8]) -> Option<()> {
    for (tile, (_, icon)) in dest.chunks_exact_mut(TILE_BYTES).zip(ITEMS).skip(1) {
        match icon {
            Icon::Flat(layer) => {
                let offset = layer * ATLAS_LAYER_BYTES;
                tile.copy_from_slice(source.get(offset..offset + TILE_BYTES)?);
            }
            Icon::Block(top, side) => {
                for (i, pixel) in tile.chunks_exact_mut(4).enumerate() {
                    if let Some((layer, u, v, shade)) = block_pixel(i % 16, i / 16, top, side) {
                        let offset = layer * ATLAS_LAYER_BYTES + (u + 16 * v) * 4;
                        let texel = source.get(offset..offset + 4)?;
                        for c in 0..3 {
                            pixel[c] = (u16::from(texel[c]) * shade / 255) as u8;
                        }
                        pixel[3] = texel[3];
                    }
                }
            }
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

pub(crate) struct Sheet {
    texture: RefCell<Gd<ImageTexture>>,
    generation: Cell<u64>,
}

impl Sheet {
    pub(crate) fn load() -> Option<Self> {
        let source = texture_pack::active_pixels()?;
        let generation = texture_pack::generation();
        let image = bake_image(&source)?;
        let texture = ImageTexture::create_from_image(&image)?;
        Some(Self {
            texture: RefCell::new(texture),
            generation: Cell::new(generation),
        })
    }

    pub(crate) fn texture(&self) -> Gd<Texture2D> {
        self.texture.borrow().clone().upcast()
    }

    pub(crate) fn tile_count(&self) -> i32 {
        (self.texture.borrow().get_height() / 16).max(1)
    }

    pub(crate) fn refresh(&self) -> bool {
        let next_gen = texture_pack::generation();
        if self.generation.get() == next_gen {
            return false;
        }
        let Some(source) = texture_pack::active_pixels() else {
            return false;
        };
        let Some(image) = bake_image(&source) else {
            return false;
        };
        self.texture.borrow_mut().update(&image);
        self.generation.set(next_gen);
        true
    }
}

fn bake_image(source: &[u8]) -> Option<Gd<Image>> {
    let mut pixels = PackedByteArray::new();
    pixels.resize(TILES * TILE_BYTES);
    bake(source, pixels.as_mut_slice())?;
    Image::create_from_data(16, (TILES * 16) as i32, false, Format::RGBA8, &pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registered_items_have_visible_icons_and_mip_offsets_are_bounded() {
        let src = include_bytes!("../../../../godot/assets/generated/atlas.rgba8");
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
