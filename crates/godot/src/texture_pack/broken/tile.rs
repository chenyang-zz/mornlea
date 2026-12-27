use std::collections::VecDeque;

use super::super::slots::{LEVEL0_BYTES, TILE_SIDE};

pub(super) const SIDE: i32 = TILE_SIDE as i32;
const CARDINALS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

pub(super) struct Tile(pub(super) [u8; LEVEL0_BYTES]);

fn in_bounds(x: i32, y: i32) -> bool {
    (0..SIDE).contains(&x) && (0..SIDE).contains(&y)
}

impl Tile {
    pub(super) fn get(&self, x: i32, y: i32) -> [u8; 4] {
        if !in_bounds(x, y) {
            return [0; 4];
        }
        let o = (y as usize * TILE_SIDE + x as usize) * 4;
        [self.0[o], self.0[o + 1], self.0[o + 2], self.0[o + 3]]
    }

    pub(super) fn set(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if in_bounds(x, y) {
            let o = (y as usize * TILE_SIDE + x as usize) * 4;
            self.0[o..o + 4].copy_from_slice(&rgba);
        }
    }

    pub(super) fn scale(&mut self, x: i32, y: i32, num: u32) {
        let px = self.get(x, y);
        if px[3] > 0 {
            let s = |c: u8| ((u32::from(c) * num) / 100).min(255) as u8;
            self.set(x, y, [s(px[0]), s(px[1]), s(px[2]), px[3]]);
        }
    }

    pub(super) fn opaque(&self) -> Vec<(i32, i32)> {
        (0..SIDE)
            .flat_map(|y| (0..SIDE).map(move |x| (x, y)))
            .filter(|&(x, y)| self.get(x, y)[3] > 0)
            .collect()
    }

    pub(super) fn clear_where(
        &mut self,
        coords: &[(i32, i32)],
        mut pred: impl FnMut(i32, i32) -> bool,
    ) {
        for &(x, y) in coords {
            if pred(x, y) {
                self.set(x, y, [0; 4]);
            }
        }
    }

    pub(super) fn darken_where(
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

    pub(super) fn darken_offset_row(
        &mut self,
        m: &ToolAxisMetrics,
        num: u32,
        offset: i32,
        row: i32,
    ) {
        self.darken_where(&m.coords, num, |x, y| {
            m.offset_from_handle(x, y) == offset && y == row
        });
    }

    pub(super) fn keep_connected_from_handle(&mut self) {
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
                        && in_bounds(nx, ny)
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
    }

    pub(super) fn prune_isolated_diagonal_specks(&mut self) {
        for (x, y) in self.opaque() {
            if CARDINALS
                .iter()
                .all(|&(dx, dy)| self.get(x + dx, y + dy)[3] == 0)
            {
                self.set(x, y, [0; 4]);
            }
        }
    }

    pub(super) fn shade_fracture_edges(&mut self, orig: &Tile, single: u32, multi: u32) {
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
                        in_bounds(nx, ny) && removed[ny as usize][nx as usize]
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

    pub(super) fn finish_cut(&mut self, orig: &Tile, single: u32, multi: u32) {
        self.keep_connected_from_handle();
        self.prune_isolated_diagonal_specks();
        self.shade_fracture_edges(orig, single, multi);
    }
}

pub(super) struct ToolAxisMetrics {
    pub(super) coords: Vec<(i32, i32)>,
    pub(super) shaft_min: i32,
    pub(super) shaft_max: i32,
    pub(super) shaft_span: i32,
    handle_offset_center: i32,
}

impl ToolAxisMetrics {
    pub(super) fn from_tile(tile: &Tile) -> Option<Self> {
        let coords = tile.opaque();
        if coords.is_empty() {
            return None;
        }
        let (shaft_min, shaft_max) =
            coords
                .iter()
                .fold((i32::MAX, i32::MIN), |(lo, hi), &(x, y)| {
                    let progress = shaft_progress(x, y);
                    (lo.min(progress), hi.max(progress))
                });
        let shaft_span = (shaft_max - shaft_min).max(1);
        let cutoff = shaft_min + (shaft_span * 40) / 100;
        let handle_offset_center = median(
            coords
                .iter()
                .filter(|&&(x, y)| shaft_progress(x, y) <= cutoff)
                .map(|&(x, y)| head_offset(x, y))
                .collect(),
        );
        Some(Self {
            coords,
            shaft_min,
            shaft_max,
            shaft_span,
            handle_offset_center,
        })
    }

    pub(super) fn offset_from_handle(&self, x: i32, y: i32) -> i32 {
        head_offset(x, y) - self.handle_offset_center
    }

    pub(super) fn head_offset_bounds(&self) -> (i32, i32) {
        self.coords
            .iter()
            .fold((i32::MAX, i32::MIN), |(lo, hi), &(x, y)| {
                let offset = self.offset_from_handle(x, y);
                (lo.min(offset), hi.max(offset))
            })
    }
}

pub(super) fn shaft_progress(x: i32, y: i32) -> i32 {
    x + (15 - y)
}

pub(super) fn head_offset(x: i32, y: i32) -> i32 {
    x + y - 15
}

pub(super) fn median(mut values: Vec<i32>) -> i32 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    values[values.len() / 2]
}
