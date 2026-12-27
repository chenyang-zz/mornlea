//! Shape- and material-aware broken-tool icon derivation on 16x16 RGBA8 tiles.
//!
//! Each tool family fractures according to its own silhouette geometry and material behavior
//! (wood splintering, stone chipping, metal shearing) in a tool-local coordinate frame:
//! - `s = x + (15 - y)` measures progress along the diagonal shaft from bottom-left to top-right.
//! - `d = (x + y - 15) - d_center` measures signed perpendicular offset across the tool head.

use std::collections::VecDeque;

use super::slots::{BreakMaterial, LEVEL0_BYTES, TILE_SIDE, ToolShape};

const SIDE: i32 = TILE_SIDE as i32;
const CARDINALS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

struct Tile([u8; LEVEL0_BYTES]);

impl Tile {
    fn get(&self, x: i32, y: i32) -> [u8; 4] {
        if !(0..SIDE).contains(&x) || !(0..SIDE).contains(&y) {
            return [0; 4];
        }
        let o = (y as usize * TILE_SIDE + x as usize) * 4;
        [self.0[o], self.0[o + 1], self.0[o + 2], self.0[o + 3]]
    }

    fn set(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if (0..SIDE).contains(&x) && (0..SIDE).contains(&y) {
            let o = (y as usize * TILE_SIDE + x as usize) * 4;
            self.0[o..o + 4].copy_from_slice(&rgba);
        }
    }

    fn scale(&mut self, x: i32, y: i32, num: u32) {
        let px = self.get(x, y);
        if px[3] > 0 {
            let s = |c: u8| ((u32::from(c) * num) / 100).min(255) as u8;
            self.set(x, y, [s(px[0]), s(px[1]), s(px[2]), px[3]]);
        }
    }

    fn opaque(&self) -> Vec<(i32, i32)> {
        let mut out = Vec::with_capacity(96);
        for y in 0..SIDE {
            for x in 0..SIDE {
                if self.get(x, y)[3] > 0 {
                    out.push((x, y));
                }
            }
        }
        out
    }

    fn clear_where(&mut self, coords: &[(i32, i32)], mut pred: impl FnMut(i32, i32) -> bool) {
        for &(x, y) in coords {
            if pred(x, y) {
                self.set(x, y, [0; 4]);
            }
        }
    }

    fn darken_where(
        &mut self,
        coords: &[(i32, i32)],
        num: u32,
        mut pred: impl FnMut(i32, i32) -> bool,
    ) {
        for &(x, y) in coords {
            if pred(x, y) {
                self.scale(x, y, num);
            }
        }
    }

    fn keep_connected_from_handle(&mut self) {
        let coords = self.opaque();
        let Some(&(sx, sy)) = coords.iter().max_by_key(|&&(x, y)| (y - x, -y, -x)) else {
            return;
        };
        let mut seen = [[false; TILE_SIDE]; TILE_SIDE];
        let mut queue = VecDeque::from([(sx, sy)]);
        seen[sy as usize][sx as usize] = true;

        while let Some((cx, cy)) = queue.pop_front() {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (cx + dx, cy + dy);
                    if (dx != 0 || dy != 0)
                        && (0..SIDE).contains(&nx)
                        && (0..SIDE).contains(&ny)
                        && !seen[ny as usize][nx as usize]
                        && self.get(nx, ny)[3] > 0
                    {
                        seen[ny as usize][nx as usize] = true;
                        queue.push_back((nx, ny));
                    }
                }
            }
        }
        for (x, y) in coords {
            if !seen[y as usize][x as usize] {
                self.set(x, y, [0; 4]);
            }
        }
        // Prune isolated diagonal-only 1px specks left behind by edge notches.
        for (x, y) in self.opaque() {
            if CARDINALS
                .iter()
                .all(|&(dx, dy)| self.get(x + dx, y + dy)[3] == 0)
            {
                self.set(x, y, [0; 4]);
            }
        }
    }

    /// Darkens pixels adjacent to removed fracture pixels so snapped edges read with depth
    /// while preserving the source icon's palette harmony.
    fn shade_fracture_edges(&mut self, orig: &Tile, single: u32, multi: u32) {
        let mut removed = [[false; TILE_SIDE]; TILE_SIDE];
        for (y, row) in removed.iter_mut().enumerate() {
            for (x, cell) in row.iter_mut().enumerate() {
                *cell = orig.get(x as i32, y as i32)[3] > 0 && self.get(x as i32, y as i32)[3] == 0;
            }
        }
        for y in 0..SIDE {
            for x in 0..SIDE {
                if self.get(x, y)[3] == 0 {
                    continue;
                }
                let adj = CARDINALS
                    .iter()
                    .filter(|&&(dx, dy)| {
                        let (nx, ny) = (x + dx, y + dy);
                        (0..SIDE).contains(&nx)
                            && (0..SIDE).contains(&ny)
                            && removed[ny as usize][nx as usize]
                    })
                    .count();
                if adj >= 2 {
                    self.scale(x, y, multi);
                } else if adj == 1 {
                    self.scale(x, y, single);
                }
            }
        }
    }

    fn finish_cut(&mut self, orig: &Tile, single: u32, multi: u32) {
        self.keep_connected_from_handle();
        self.shade_fracture_edges(orig, single, multi);
    }
}

struct Metrics {
    coords: Vec<(i32, i32)>,
    s_min: i32,
    s_max: i32,
    s_span: i32,
    d0: i32,
}

impl Metrics {
    fn from_tile(tile: &Tile) -> Option<Self> {
        let coords = tile.opaque();
        if coords.is_empty() {
            return None;
        }
        let (s_min, s_max) = coords
            .iter()
            .fold((i32::MAX, i32::MIN), |(lo, hi), &(x, y)| {
                let s = diag_s(x, y);
                (lo.min(s), hi.max(s))
            });
        let s_span = (s_max - s_min).max(1);
        let cutoff = s_min + (s_span * 40) / 100;
        let d0 = median(
            coords
                .iter()
                .filter(|&&(x, y)| diag_s(x, y) <= cutoff)
                .map(|&(x, y)| diag_d(x, y))
                .collect(),
        );
        Some(Self {
            coords,
            s_min,
            s_max,
            s_span,
            d0,
        })
    }

    fn d_bounds(&self) -> (i32, i32) {
        self.coords
            .iter()
            .fold((i32::MAX, i32::MIN), |(lo, hi), &(x, y)| {
                let d = diag_d(x, y) - self.d0;
                (lo.min(d), hi.max(d))
            })
    }
}

fn diag_s(x: i32, y: i32) -> i32 {
    x + (15 - y)
}

fn diag_d(x: i32, y: i32) -> i32 {
    x + y - 15
}

fn median(mut values: Vec<i32>) -> i32 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    values[values.len() / 2]
}

/// Derives a broken tool icon deterministically from an intact 16x16 RGBA8 tile using the
/// tool's silhouette family and material fracture profile.
pub(crate) fn broken_variant(
    intact: &[u8; LEVEL0_BYTES],
    shape: ToolShape,
    material: BreakMaterial,
) -> [u8; LEVEL0_BYTES] {
    let orig = Tile(*intact);
    let Some(m) = Metrics::from_tile(&orig) else {
        return [0u8; LEVEL0_BYTES];
    };
    let out = match shape {
        ToolShape::Pickaxe => break_pickaxe(&orig, &m, material),
        ToolShape::Hoe => break_hoe(&orig, &m, material),
        ToolShape::Sword => break_sword(&orig, &m, material),
        ToolShape::Shovel => break_shovel(&orig, &m, material),
        ToolShape::Shears => break_shears(&orig, &m),
        ToolShape::Bow => break_bow(&orig, &m),
    };
    out.0
}

fn break_pickaxe(orig: &Tile, m: &Metrics, material: BreakMaterial) -> Tile {
    let mut buf = Tile(orig.0);
    let (d_min, d_max) = m.d_bounds();

    match material {
        BreakMaterial::Stone | BreakMaterial::Wood => {
            // Keep shaft, collar, and sturdy upper-left prong (tip chipped); snap lower-right
            // prong halfway to leave a rugged jagged stone stub.
            let right_cut = ((d_max * 56) / 100).max(4);
            buf.clear_where(&m.coords, |x, y| {
                let d = diag_d(x, y) - m.d0;
                d > right_cut || (d == right_cut && x >= 14) || (d <= d_min + 1 && y <= 3)
            });
            buf.finish_cut(orig, 84, 76);
            buf.darken_where(&m.coords, 78, |x, y| diag_d(x, y) - m.d0 == -2 && y == 3);
        }
        BreakMaterial::Iron => {
            // Keep shaft, collar, and sturdy lower-right prong (tip snapped cleanly); snap
            // upper-left prong halfway to leave a jagged metallic stub.
            let left_cut = (d_min * 55).div_euclid(100).min(-3);
            buf.clear_where(&m.coords, |x, y| {
                let d = diag_d(x, y) - m.d0;
                let left =
                    d < left_cut - 1 || (d == left_cut - 1 && y <= 3) || (d == left_cut && y == 4);
                let right = (d >= d_max - 1 && y >= 9) || (d == d_max - 2 && x >= 14 && y >= 9);
                left || right
            });
            buf.finish_cut(orig, 82, 74);
            buf.darken_where(&m.coords, 78, |x, y| diag_d(x, y) - m.d0 == 3 && y == 6);
        }
    }
    buf
}

fn break_hoe(orig: &Tile, m: &Metrics, material: BreakMaterial) -> Tile {
    let mut buf = Tile(orig.0);
    let (d_min, _) = m.d_bounds();

    match material {
        BreakMaterial::Stone | BreakMaterial::Wood => {
            // Snap outer blade tip and lower cutting corner while keeping a solid leftward stub.
            buf.clear_where(&m.coords, |x, y| {
                let d = diag_d(x, y) - m.d0;
                d <= d_min + 1 || (d == d_min + 2 && y >= 3) || (y == 1 && d <= d_min + 2)
            });
            buf.finish_cut(orig, 84, 76);
            buf.darken_where(&m.coords, 78, |x, y| diag_d(x, y) - m.d0 == -3 && y == 2);
        }
        BreakMaterial::Iron => {
            // Shear the upper-outer blade corner diagonally, leaving a crisp jagged lower hook.
            buf.clear_where(&m.coords, |x, y| {
                let d = diag_d(x, y) - m.d0;
                d <= d_min + 1 || (d == d_min + 2 && y <= 2) || (d == d_min + 3 && y == 1)
            });
            buf.finish_cut(orig, 82, 74);
            buf.darken_where(&m.coords, 76, |x, y| diag_d(x, y) - m.d0 == -2 && y == 2);
        }
    }
    buf
}

fn break_sword(orig: &Tile, m: &Metrics, material: BreakMaterial) -> Tile {
    let mut buf = Tile(orig.0);
    let base_cut = m.s_min + (m.s_span * 68) / 100;

    // Concave/asymmetric per-column break profiles so broken swords never look like pointed daggers.
    let (offsets, nick, crease_s, s1, s2, crease_shade) = match material {
        BreakMaterial::Wood => (
            [3, 2, -1, 1, -1],
            (-2, base_cut - 3),
            base_cut - 2,
            85,
            77,
            78,
        ),
        BreakMaterial::Stone => (
            [1, 2, -1, 2, 0],
            (-2, base_cut - 3),
            base_cut - 2,
            83,
            75,
            76,
        ),
        BreakMaterial::Iron => (
            [2, 3, 0, 1, -2],
            (2, base_cut - 4),
            base_cut - 1,
            83,
            75,
            76,
        ),
    };

    buf.clear_where(&m.coords, |x, y| {
        let s = diag_s(x, y);
        let d = diag_d(x, y) - m.d0;
        s > base_cut + offsets[(d.clamp(-2, 2) + 2) as usize] || (d, s) == nick
    });
    buf.finish_cut(orig, s1, s2);
    buf.darken_where(&m.coords, crease_shade, |x, y| {
        diag_d(x, y) - m.d0 == 0 && diag_s(x, y) == crease_s
    });
    buf
}

fn break_shovel(orig: &Tile, m: &Metrics, material: BreakMaterial) -> Tile {
    let mut buf = Tile(orig.0);
    let spade_cut = m.s_max - ((m.s_span * 15) / 100).max(3);
    let offsets = match material {
        BreakMaterial::Stone | BreakMaterial::Wood => [1, 1, 0, -1, -1, 0, -1],
        BreakMaterial::Iron => [1, 1, -1, -2, -1, 0, 0],
    };

    buf.clear_where(&m.coords, |x, y| {
        let d = diag_d(x, y) - m.d0;
        diag_s(x, y) > spade_cut + offsets[(d.clamp(-3, 3) + 3) as usize]
    });
    buf.finish_cut(orig, 84, 76);
    buf.darken_where(&m.coords, 76, |x, y| {
        let s = diag_s(x, y);
        diag_d(x, y) - m.d0 == 0 && (s == spade_cut - 2 || s == spade_cut - 3)
    });
    buf
}

fn break_shears(orig: &Tile, m: &Metrics) -> Tile {
    let mut buf = Tile(orig.0);
    let d_mid = median(m.coords.iter().map(|&(x, y)| diag_d(x, y)).collect());
    let lower_cut = m.s_min + (m.s_span * 58) / 100;
    let upper_cut = m.s_max - 1;

    buf.clear_where(&m.coords, |x, y| {
        let s = diag_s(x, y);
        let d = diag_d(x, y) - d_mid;
        if d >= 1 {
            // Snap lower jaw short with a monotone stepped break (no dangling slivers).
            s > lower_cut + i32::from(d >= 3)
        } else {
            // Chip the upper blade tip and bite a crisp notch out of its inner cutting edge.
            d == 0 && (s > upper_cut || s == upper_cut - 2)
        }
    });
    buf.finish_cut(orig, 82, 74);
    buf
}

fn break_bow(orig: &Tile, m: &Metrics) -> Tile {
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (SIDE, -1, SIDE, -1);
    for &(x, y) in &m.coords {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    if (max_x - min_x + 1) * 2 <= (max_y - min_y + 1) {
        break_vertical_bow(orig, &m.coords, min_x, min_y, max_y - min_y + 1)
    } else {
        break_diagonal_bow(orig, m)
    }
}

fn break_vertical_bow(orig: &Tile, coords: &[(i32, i32)], min_x: i32, min_y: i32, bh: i32) -> Tile {
    let split_y = min_y + (bh * 40) / 100;
    let mut out = Tile([0u8; LEVEL0_BYTES]);

    let mut palette: Vec<[u8; 4]> = coords.iter().map(|&(x, y)| orig.get(x, y)).collect();
    palette.sort_unstable_by_key(|c| u16::from(c[0]) + u16::from(c[1]) + u16::from(c[2]));
    palette.dedup();
    let lightest = *palette.last().unwrap_or(&[232, 224, 200, 255]);
    let splinter = *palette
        .get(palette.len().saturating_sub(2))
        .unwrap_or(&lightest);

    // Lower intact stave plus a jagged inner-wood splinter at the snap line; upper limb droops right.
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

    // Highlight splinter pixel on the snapped underside of the drooping upper limb.
    if let Some(x) = (0..SIDE).find(|&x| out.get(x, split_y - 1)[3] > 0) {
        out.set(x, split_y - 1, splinter);
    }

    // Slack curved snapped bowstring hanging from the crooked upper nock.
    let tip = (0..split_y)
        .flat_map(|y| (0..SIDE).map(move |x| (x, y)))
        .filter(|&(x, y)| out.get(x, y)[3] > 0)
        .max_by_key(|&(x, y)| (x, -y));
    if let Some((ux, uy)) = tip {
        for (sx, sy) in [(ux, uy + 1), (ux, uy + 2), ((ux - 1).max(0), uy + 3)] {
            if out.get(sx, sy)[3] == 0 {
                out.set(sx, sy, lightest);
            }
        }
    }
    out
}

fn break_diagonal_bow(orig: &Tile, m: &Metrics) -> Tile {
    let d_mid = median(m.coords.iter().map(|&(x, y)| diag_d(x, y)).collect());
    let split_s = m.s_min + (m.s_span * 60) / 100;
    let mid_s = m.s_min + m.s_span / 2;
    let mut out = Tile([0u8; LEVEL0_BYTES]);

    for &(x, y) in &m.coords {
        let s = diag_s(x, y);
        let d = diag_d(x, y) - d_mid;
        let px = orig.get(x, y);
        // Carve snap gaps across both the upper wooden limb and the center of the bowstring.
        if ((s - split_s).abs() <= 1 && d <= 1) || ((s - mid_s).abs() <= 1 && d >= 2) {
            continue;
        }
        if s > split_s + 1 {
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
