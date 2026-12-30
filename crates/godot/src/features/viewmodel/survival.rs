use domain::blocks::DyeColor;
use domain::items::{
    ITEM_ANVIL, ITEM_BARREL, ITEM_BOOK, ITEM_BOOKSHELF, ITEM_CAMPFIRE, ITEM_CHIPPED_ANVIL,
    ITEM_COAL_BLOCK, ITEM_COMPOSTER, ITEM_COPPER_BLOCK, ITEM_CRYING_OBSIDIAN, ITEM_DAMAGED_ANVIL,
    ITEM_DIAMOND_BLOCK, ITEM_ENCHANTING_TABLE, ITEM_GLOWSTONE, ITEM_GLOWSTONE_DUST,
    ITEM_GOLD_BLOCK, ITEM_IRON_NUGGET, ITEM_JACK_O_LANTERN, ITEM_LANTERN, ITEM_LAPIS_BLOCK,
    ITEM_LEATHER, ITEM_MAGMA_BLOCK, ITEM_OAK_SIGN, ITEM_PAPER, ITEM_REDSTONE_BLOCK,
    ITEM_REDSTONE_LAMP, ITEM_REDSTONE_TORCH, ITEM_SANDSTONE, ITEM_SEA_LANTERN, ITEM_SHROOMLIGHT,
    ITEM_SOUL_CAMPFIRE, ITEM_SOUL_LANTERN, ITEM_SOUL_TORCH,
};

use super::visuals::{HeldItemShape, HeldItemVisual, visual};

const fn rgb_f32(rgb: u32) -> [f32; 3] {
    [
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
    ]
}

pub(super) const fn survival_item_visual(item_id: u16) -> Option<HeldItemVisual> {
    use HeldItemShape::{Block, FlatItem, Tool};

    if let Some(color) = DyeColor::from_wool_item(item_id)
        && !matches!(color, DyeColor::White)
    {
        return visual(Block, rgb_f32(color.rgb()), 287 + (color as usize - 1));
    }
    if let Some(color) = DyeColor::from_bed_item(item_id)
        && !matches!(color, DyeColor::White)
    {
        return visual(FlatItem, rgb_f32(color.rgb()), 422 + (color as usize - 1));
    }

    match item_id {
        ITEM_SANDSTONE => visual(Block, [0.86, 0.80, 0.60], 258),
        ITEM_COAL_BLOCK => visual(Block, [0.16, 0.16, 0.18], 260),
        ITEM_COPPER_BLOCK => visual(Block, [0.78, 0.45, 0.32], 261),
        ITEM_GOLD_BLOCK => visual(Block, [0.96, 0.82, 0.30], 262),
        ITEM_REDSTONE_BLOCK => visual(Block, [0.82, 0.18, 0.16], 263),
        ITEM_LAPIS_BLOCK => visual(Block, [0.20, 0.36, 0.78], 264),
        ITEM_DIAMOND_BLOCK => visual(Block, [0.38, 0.86, 0.90], 265),
        ITEM_IRON_NUGGET => visual(FlatItem, [0.82, 0.84, 0.87], 437),
        ITEM_LANTERN => visual(FlatItem, [0.92, 0.74, 0.36], 438),
        ITEM_CAMPFIRE => visual(FlatItem, [0.88, 0.50, 0.20], 439),
        ITEM_GLOWSTONE => visual(Block, [0.94, 0.82, 0.46], 266),
        ITEM_GLOWSTONE_DUST => visual(FlatItem, [0.96, 0.86, 0.44], 440),
        ITEM_ANVIL => visual(Block, [0.34, 0.35, 0.38], 270),
        ITEM_CHIPPED_ANVIL => visual(Block, [0.32, 0.33, 0.36], 272),
        ITEM_DAMAGED_ANVIL => visual(Block, [0.30, 0.31, 0.34], 273),
        ITEM_ENCHANTING_TABLE => visual(Block, [0.42, 0.18, 0.28], 274),
        ITEM_BOOKSHELF => visual(Block, [0.66, 0.50, 0.32], 277),
        ITEM_PAPER => visual(FlatItem, [0.94, 0.93, 0.89], 441),
        ITEM_LEATHER => visual(FlatItem, [0.62, 0.38, 0.22], 442),
        ITEM_BOOK => visual(FlatItem, [0.54, 0.32, 0.20], 443),
        ITEM_BARREL => visual(Block, [0.62, 0.46, 0.28], 280),
        ITEM_COMPOSTER => visual(Block, [0.58, 0.42, 0.24], 282),
        ITEM_OAK_SIGN => visual(FlatItem, [0.72, 0.56, 0.34], 444),
        ITEM_REDSTONE_TORCH => visual(Tool, [0.88, 0.22, 0.18], 459),
        ITEM_SEA_LANTERN => visual(Block, [0.66, 0.85, 0.82], 461),
        ITEM_JACK_O_LANTERN => visual(Block, [0.92, 0.56, 0.18], 462),
        ITEM_SOUL_TORCH => visual(Tool, [0.24, 0.84, 0.92], 463),
        ITEM_SOUL_LANTERN => visual(Block, [0.26, 0.72, 0.84], 464),
        ITEM_SOUL_CAMPFIRE => visual(Block, [0.34, 0.62, 0.66], 465),
        ITEM_REDSTONE_LAMP => visual(Block, [0.46, 0.26, 0.20], 466),
        ITEM_SHROOMLIGHT => visual(Block, [0.92, 0.58, 0.22], 468),
        ITEM_MAGMA_BLOCK => visual(Block, [0.62, 0.26, 0.14], 469),
        ITEM_CRYING_OBSIDIAN => visual(Block, [0.32, 0.14, 0.52], 470),
        _ => None,
    }
}
