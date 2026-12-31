mod tile;

use super::slots::{BreakMaterial, LEVEL0_BYTES, ToolShape};
use tile::{SIDE, Tile, ToolAxisMetrics, head_offset, median, shaft_progress};

pub(crate) fn broken_variant(
    intact: &[u8; LEVEL0_BYTES],
    shape: ToolShape,
    material: BreakMaterial,
) -> [u8; LEVEL0_BYTES] {
    let orig = Tile(*intact);
    let Some(metrics) = ToolAxisMetrics::from_tile(&orig) else {
        return [0u8; LEVEL0_BYTES];
    };
    let out = match shape {
        ToolShape::Pickaxe => break_pickaxe(&orig, &metrics, material),
        ToolShape::Hoe => break_hoe(&orig, &metrics, material),
        ToolShape::Sword => break_sword(&orig, &metrics, material),
        ToolShape::Shovel => break_shovel(&orig, &metrics, material),
        ToolShape::Axe => break_axe(&orig, &metrics, material),
        ToolShape::Shears => break_shears(&orig, &metrics),
        ToolShape::Bow => break_bow(&orig, &metrics),
    };
    out.0
}

fn break_pickaxe(orig: &Tile, m: &ToolAxisMetrics, material: BreakMaterial) -> Tile {
    let mut buf = Tile(orig.0);
    let (offset_min, offset_max) = m.head_offset_bounds();

    match material {
        BreakMaterial::Stone | BreakMaterial::Wood | BreakMaterial::Gold => {
            let right_cut = ((offset_max * 56) / 100).max(4);
            buf.clear_where(&m.coords, |x, y| {
                let offset = m.offset_from_handle(x, y);
                offset > right_cut
                    || (offset == right_cut && x >= 14)
                    || (offset <= offset_min + 1 && y <= 3)
            });
            buf.finish_cut(orig, 84, 76);
            buf.darken_offset_row(m, 78, -2, 3);
        }
        BreakMaterial::Iron | BreakMaterial::Diamond => {
            let left_cut = (offset_min * 55).div_euclid(100).min(-3);
            buf.clear_where(&m.coords, |x, y| {
                let offset = m.offset_from_handle(x, y);
                let left = offset < left_cut - 1
                    || (offset == left_cut - 1 && y <= 3)
                    || (offset == left_cut && y == 4);
                let right = (offset >= offset_max - 1 && y >= 9)
                    || (offset == offset_max - 2 && x >= 14 && y >= 9);
                left || right
            });
            buf.finish_cut(orig, 82, 74);
            buf.darken_offset_row(m, 78, 3, 6);
        }
    }
    buf
}

fn break_hoe(orig: &Tile, m: &ToolAxisMetrics, material: BreakMaterial) -> Tile {
    let mut buf = Tile(orig.0);
    let (offset_min, _) = m.head_offset_bounds();

    match material {
        BreakMaterial::Stone | BreakMaterial::Wood | BreakMaterial::Gold => {
            buf.clear_where(&m.coords, |x, y| {
                let offset = m.offset_from_handle(x, y);
                offset <= offset_min + 1
                    || (offset == offset_min + 2 && y >= 3)
                    || (y == 1 && offset <= offset_min + 2)
            });
            buf.finish_cut(orig, 84, 76);
            buf.darken_offset_row(m, 78, -3, 2);
        }
        BreakMaterial::Iron | BreakMaterial::Diamond => {
            buf.clear_where(&m.coords, |x, y| {
                let offset = m.offset_from_handle(x, y);
                offset <= offset_min + 1
                    || (offset == offset_min + 2 && y <= 2)
                    || (offset == offset_min + 3 && y == 1)
            });
            buf.finish_cut(orig, 82, 74);
            buf.darken_offset_row(m, 76, -2, 2);
        }
    }
    buf
}

struct SwordBreakProfile {
    column_offsets: [i32; 5],
    nick_col: i32,
    nick_delta: i32,
    crease_delta: i32,
    single_edge_shade: u32,
    multi_edge_shade: u32,
    crease_shade: u32,
}

const WOOD_SWORD_BREAK: SwordBreakProfile = SwordBreakProfile {
    column_offsets: [3, 2, -1, 1, -1],
    nick_col: -2,
    nick_delta: -3,
    crease_delta: -2,
    single_edge_shade: 85,
    multi_edge_shade: 77,
    crease_shade: 78,
};

const STONE_SWORD_BREAK: SwordBreakProfile = SwordBreakProfile {
    column_offsets: [1, 2, -1, 2, 0],
    nick_col: -2,
    nick_delta: -3,
    crease_delta: -2,
    single_edge_shade: 83,
    multi_edge_shade: 75,
    crease_shade: 76,
};

const IRON_SWORD_BREAK: SwordBreakProfile = SwordBreakProfile {
    column_offsets: [2, 3, 0, 1, -2],
    nick_col: 2,
    nick_delta: -4,
    crease_delta: -1,
    single_edge_shade: 83,
    multi_edge_shade: 75,
    crease_shade: 76,
};

fn break_sword(orig: &Tile, m: &ToolAxisMetrics, material: BreakMaterial) -> Tile {
    let mut buf = Tile(orig.0);
    let base_cut = m.shaft_min + (m.shaft_span * 68) / 100;
    let profile = match material {
        BreakMaterial::Wood | BreakMaterial::Gold => &WOOD_SWORD_BREAK,
        BreakMaterial::Stone => &STONE_SWORD_BREAK,
        BreakMaterial::Iron | BreakMaterial::Diamond => &IRON_SWORD_BREAK,
    };

    buf.clear_where(&m.coords, |x, y| {
        let progress = shaft_progress(x, y);
        let offset = m.offset_from_handle(x, y);
        let col = (offset.clamp(-2, 2) + 2) as usize;
        let is_nick = offset == profile.nick_col && progress == base_cut + profile.nick_delta;
        progress > base_cut + profile.column_offsets[col] || is_nick
    });
    buf.finish_cut(orig, profile.single_edge_shade, profile.multi_edge_shade);
    buf.darken_where(&m.coords, profile.crease_shade, |x, y| {
        m.offset_from_handle(x, y) == 0 && shaft_progress(x, y) == base_cut + profile.crease_delta
    });
    buf
}

fn break_shovel(orig: &Tile, m: &ToolAxisMetrics, material: BreakMaterial) -> Tile {
    let mut buf = Tile(orig.0);
    let spade_cut = m.shaft_max - ((m.shaft_span * 15) / 100).max(3);
    let column_offsets = match material {
        BreakMaterial::Stone | BreakMaterial::Wood | BreakMaterial::Gold => {
            [1, 1, 0, -1, -1, 0, -1]
        }
        BreakMaterial::Iron | BreakMaterial::Diamond => [1, 1, -1, -2, -1, 0, 0],
    };

    buf.clear_where(&m.coords, |x, y| {
        let col = (m.offset_from_handle(x, y).clamp(-3, 3) + 3) as usize;
        shaft_progress(x, y) > spade_cut + column_offsets[col]
    });
    buf.finish_cut(orig, 84, 76);
    buf.darken_where(&m.coords, 76, |x, y| {
        let progress = shaft_progress(x, y);
        m.offset_from_handle(x, y) == 0 && (progress == spade_cut - 2 || progress == spade_cut - 3)
    });
    buf
}

fn break_axe(orig: &Tile, m: &ToolAxisMetrics, material: BreakMaterial) -> Tile {
    let mut buf = Tile(orig.0);
    let (offset_min, offset_max) = m.head_offset_bounds();
    let head_cut = m.shaft_min + (m.shaft_span * 64) / 100;
    match material {
        BreakMaterial::Wood | BreakMaterial::Stone | BreakMaterial::Gold => {
            buf.clear_where(&m.coords, |x, y| {
                let offset = m.offset_from_handle(x, y);
                let progress = shaft_progress(x, y);
                offset <= offset_min + 1 || (progress > head_cut + 2 && offset < 0)
            });
            buf.finish_cut(orig, 84, 76);
            buf.darken_offset_row(m, 78, -2, 2);
        }
        BreakMaterial::Iron | BreakMaterial::Diamond => {
            let notch = ((offset_max * 60) / 100).max(2);
            buf.clear_where(&m.coords, |x, y| {
                let offset = m.offset_from_handle(x, y);
                let progress = shaft_progress(x, y);
                offset <= offset_min + 1
                    || (offset >= notch && progress > head_cut)
                    || (progress > head_cut + 1 && offset < -1)
            });
            buf.finish_cut(orig, 82, 74);
            buf.darken_offset_row(m, 76, -1, 3);
        }
    }
    buf
}

fn break_shears(orig: &Tile, m: &ToolAxisMetrics) -> Tile {
    let mut buf = Tile(orig.0);
    let offset_mid = median(m.coords.iter().map(|&(x, y)| head_offset(x, y)).collect());
    let lower_cut = m.shaft_min + (m.shaft_span * 58) / 100;
    let upper_cut = m.shaft_max - 1;

    buf.clear_where(&m.coords, |x, y| {
        let progress = shaft_progress(x, y);
        let offset = head_offset(x, y) - offset_mid;
        if offset >= 1 {
            progress > lower_cut + i32::from(offset >= 3)
        } else {
            offset == 0 && (progress > upper_cut || progress == upper_cut - 2)
        }
    });
    buf.finish_cut(orig, 82, 74);
    buf
}

fn break_bow(orig: &Tile, m: &ToolAxisMetrics) -> Tile {
    let (min_x, max_x, min_y, max_y) = m
        .coords
        .iter()
        .fold((SIDE, -1, SIDE, -1), |(x0, x1, y0, y1), &(x, y)| {
            (x0.min(x), x1.max(x), y0.min(y), y1.max(y))
        });
    if (max_x - min_x + 1) * 2 <= (max_y - min_y + 1) {
        break_vertical_bow(orig, &m.coords, min_x, min_y, max_y - min_y + 1)
    } else {
        break_diagonal_bow(orig, m)
    }
}

fn bow_highlight_colors(orig: &Tile, coords: &[(i32, i32)]) -> ([u8; 4], [u8; 4]) {
    let mut palette: Vec<[u8; 4]> = coords.iter().map(|&(x, y)| orig.get(x, y)).collect();
    palette.sort_unstable_by_key(|c| u16::from(c[0]) + u16::from(c[1]) + u16::from(c[2]));
    palette.dedup();
    let lightest = *palette.last().unwrap_or(&[232, 224, 200, 255]);
    let splinter = *palette
        .get(palette.len().saturating_sub(2))
        .unwrap_or(&lightest);
    (lightest, splinter)
}

fn split_and_droop_stave(
    orig: &Tile,
    coords: &[(i32, i32)],
    min_x: i32,
    split_y: i32,
    splinter: [u8; 4],
) -> Tile {
    let mut out = Tile([0u8; LEVEL0_BYTES]);
    for &(x, y) in coords {
        let px = orig.get(x, y);
        if y > split_y {
            out.set(x, y, px);
        } else if y == split_y && x <= min_x + 1 {
            out.set(x, y, splinter);
        } else if y < split_y - 1 {
            out.set(x + 2 + ((split_y - 1 - y) / 2), y + 1, px);
        }
    }
    out
}

fn highlight_upper_splinter(out: &mut Tile, split_y: i32, splinter: [u8; 4]) {
    if let Some(x) = (0..SIDE).find(|&x| out.get(x, split_y - 1)[3] > 0) {
        out.set(x, split_y - 1, splinter);
    }
}

fn hang_snapped_string(out: &mut Tile, split_y: i32, string_color: [u8; 4]) {
    let tip = (0..split_y)
        .flat_map(|y| (0..SIDE).map(move |x| (x, y)))
        .filter(|&(x, y)| out.get(x, y)[3] > 0)
        .max_by_key(|&(x, y)| (x, -y));
    if let Some((ux, uy)) = tip {
        for (sx, sy) in [(ux, uy + 1), (ux, uy + 2), ((ux - 1).max(0), uy + 3)] {
            if out.get(sx, sy)[3] == 0 {
                out.set(sx, sy, string_color);
            }
        }
    }
}

fn break_vertical_bow(orig: &Tile, coords: &[(i32, i32)], min_x: i32, min_y: i32, bh: i32) -> Tile {
    let split_y = min_y + (bh * 40) / 100;
    let (string_color, splinter) = bow_highlight_colors(orig, coords);
    let mut out = split_and_droop_stave(orig, coords, min_x, split_y, splinter);
    highlight_upper_splinter(&mut out, split_y, splinter);
    hang_snapped_string(&mut out, split_y, string_color);
    out
}

fn break_diagonal_bow(orig: &Tile, m: &ToolAxisMetrics) -> Tile {
    let offset_mid = median(m.coords.iter().map(|&(x, y)| head_offset(x, y)).collect());
    let split_progress = m.shaft_min + (m.shaft_span * 60) / 100;
    let mid_progress = m.shaft_min + m.shaft_span / 2;
    let mut out = Tile([0u8; LEVEL0_BYTES]);

    for &(x, y) in &m.coords {
        let progress = shaft_progress(x, y);
        let offset = head_offset(x, y) - offset_mid;
        let px = orig.get(x, y);
        if ((progress - split_progress).abs() <= 1 && offset <= 1)
            || ((progress - mid_progress).abs() <= 1 && offset >= 2)
        {
            continue;
        }
        if progress > split_progress + 1 {
            let (nx, ny) = ((x - 1).max(0), (y + 2).min(SIDE - 1));
            if out.get(nx, ny)[3] == 0 {
                out.set(nx, ny, px);
            }
        } else {
            out.set(x, y, px);
        }
    }
    out.shade_fracture_edges(orig, 82, 74);
    out
}
