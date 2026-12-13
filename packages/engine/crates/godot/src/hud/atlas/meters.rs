use super::{DIGITS, font};
use domain::items::ITEM_ID_MAX;

pub(in crate::hud) const HEART: usize = ITEM_ID_MAX as usize;
pub(in crate::hud) const FOOD: usize = HEART + 3;
pub(in crate::hud) const ARMOR: usize = FOOD + 3;
pub(in crate::hud) const AIR: usize = ARMOR + 3;
pub(in crate::hud) const HEART_VARIANTS: usize = DIGITS + font::TILES;
pub(in crate::hud) const HUNGER_FOOD: usize = HEART_VARIANTS + (HEART_PALETTES.len() - 1) * 3;
pub(in crate::hud) const HARDCORE_HEARTS: usize = HUNGER_FOOD + 3;
pub(in crate::hud) const HEART_FLASH: usize = HARDCORE_HEARTS + HEART_PALETTES.len() * 3;
pub(in crate::hud) const HARDCORE_HEART_FLASH: usize = HEART_FLASH + HEART_PALETTES.len() * 3;
pub(super) const END: usize = HARDCORE_HEART_FLASH + HEART_PALETTES.len() * 3;

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Heart,
    Food,
    Armor,
    Air,
}

const MASKS: [[&str; 9]; 4] = [
    [
        ".##...##.",
        "#oo###++#",
        "#o++++++#",
        "#+++++++#",
        ".#+++++#.",
        ".#+++++#.",
        "..#+++#..",
        "...#+#...",
        "....#....",
    ],
    [
        "....###..",
        "...#o++#.",
        "..#o++++#",
        "..#+++++#",
        "..#++++#.",
        ".#o####..",
        "#oo#.....",
        "#o#......",
        ".#.......",
    ],
    [
        ".##...##.",
        "#oo###oo#",
        "#+++++++#",
        "##+++++##",
        ".#+++++#.",
        ".#+++++#.",
        ".#+++++#.",
        ".#######.",
        ".........",
    ],
    [
        "...###...",
        "..#oo+#..",
        ".#oo+++#.",
        "#o++++++#",
        "#+++++++#",
        "#+++++++#",
        ".#+++++#.",
        "..#+++#..",
        "...###...",
    ],
];

const BURST: [&str; 9] = [
    "...##..#.",
    "..#oo#...",
    ".#o++...#",
    "#o++#....",
    "#++++#..#",
    "#+++++++#",
    ".#+++++#.",
    "..#+++#..",
    "...###...",
];

#[derive(Clone, Copy)]
struct Palette {
    outline: u32,
    light: u32,
    main: u32,
    shade: u32,
}

const fn palette(outline: u32, light: u32, main: u32, shade: u32) -> Palette {
    Palette {
        outline,
        light,
        main,
        shade,
    }
}

const HEART_PALETTES: [Palette; 6] = [
    palette(0x261522ff, 0xffb7a3ff, 0xf53f52ff, 0xa9193cff),
    palette(0x262b17ff, 0xeff4a7ff, 0x9ca938ff, 0x58692aff),
    palette(0x16131dff, 0xc5b5caff, 0x746e80ff, 0x373043ff),
    palette(0x172b3fff, 0xd8f7ffff, 0x56c2e9ff, 0x2576a6ff),
    palette(0x432725ff, 0xfff1a4ff, 0xfec14fff, 0xaa6725ff),
    palette(0x371e21ff, 0xffd5abff, 0xf09058ff, 0xa54e3aff),
];
const FOOD_PALETTE: Palette = palette(0x2d1e20ff, 0xffdaa2ff, 0xd88144ff, 0xa04d2aff);
const HUNGER_PALETTE: Palette = palette(0x252a19ff, 0xf1df9aff, 0xaea852ff, 0x686b35ff);
const ARMOR_PALETTE: Palette = palette(0x18202dff, 0xf8fdffff, 0xc1d4e5ff, 0x8190a8ff);
const AIR_PALETTE: Palette = palette(0x214661e6, 0xd3faffff, 0x4abdeeff, 0x2382baff);

pub(super) fn pixel(tile: usize, x: usize, y: usize) -> u32 {
    if x >= 9 || y >= 9 {
        return 0;
    }
    let (shape, colors, fill) = match tile {
        FOOD..ARMOR => (Shape::Food, FOOD_PALETTE, tile - FOOD),
        ARMOR..AIR => (Shape::Armor, ARMOR_PALETTE, tile - ARMOR),
        AIR..DIGITS => (Shape::Air, AIR_PALETTE, tile - AIR),
        HUNGER_FOOD..HARDCORE_HEARTS => (Shape::Food, HUNGER_PALETTE, tile - HUNGER_FOOD),
        _ => return heart(tile, x, y),
    };
    let mask = if shape == Shape::Air && fill == 1 {
        &BURST
    } else {
        &MASKS[shape as usize]
    };
    let lit = fill == 2
        || (fill == 1
            && match shape {
                Shape::Food => x >= 4,
                Shape::Air => true,
                _ => x <= 4,
            });
    meter(shape, colors, mask[y].as_bytes()[x], y, lit)
}

fn heart(tile: usize, x: usize, y: usize) -> u32 {
    let (index, hardcore, flash) = match tile {
        HEART..FOOD => (tile - HEART, false, false),
        HEART_VARIANTS..HUNGER_FOOD => (tile - HEART_VARIANTS + 3, false, false),
        HARDCORE_HEARTS..HEART_FLASH => (tile - HARDCORE_HEARTS, true, false),
        HEART_FLASH..HARDCORE_HEART_FLASH => (tile - HEART_FLASH, false, true),
        _ => (tile - HARDCORE_HEART_FLASH, true, true),
    };
    let colors = HEART_PALETTES[index / 3];
    let lit = index % 3 == 2 || (index % 3 == 1 && x <= 4);
    let cell = MASKS[Shape::Heart as usize][y].as_bytes()[x];
    let color = if hardcore && x.abs_diff(4) + y.abs_diff(4) <= 1 {
        if lit { colors.outline } else { 0x7d5968ff }
    } else {
        meter(Shape::Heart, colors, cell, y, lit)
    };
    if flash {
        brighten(color, if cell == b'#' { 116 } else { 62 })
    } else {
        color
    }
}

fn meter(shape: Shape, colors: Palette, cell: u8, y: usize, lit: bool) -> u32 {
    match (cell, lit) {
        (b'.', _) => 0,
        (b'#', _) => colors.outline,
        (b'o', true) => colors.light,
        (_, true) if y >= 5 => colors.shade,
        (_, true) => colors.main,
        (_, false) if shape == Shape::Air => 0x42668170,
        (b'o', false) if shape == Shape::Armor => 0x565e708f,
        (_, false) if shape == Shape::Armor => 0x36394fd9,
        (b'o', false) => 0x67535aff,
        (_, false) => 0x3e3139ff,
    }
}

fn brighten(color: u32, strength: u16) -> u32 {
    let [r, g, b, a] = color.to_be_bytes();
    let lift = |c: u8| c + ((255 - u16::from(c)) * strength / 255) as u8;
    u32::from_be_bytes([lift(r), lift(g), lift(b), a])
}
