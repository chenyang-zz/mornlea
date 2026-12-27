//! 3D Perlin noise caves on a 4x4x4 trilinear lattice: cheese caverns with stone
//! pillars, dual-field spaghetti tunnels with inland surface entrances, and noodle tunnels.

use super::super::{OVERWORLD_WATER_TOP, SECTION_SIZE, WORLD_MIN_Y, WorldgenParams, noise};

pub(super) const CELL: i32 = 4;
const CELL_INV: f64 = 1.0 / (CELL as f64);
const CORNER_XZ: usize = (SECTION_SIZE / CELL + 1) as usize;

const CHEESE_MAX_Y: i32 = 44;
const CHEESE_CORNER_MAX_Y: f64 = 48.0;
const CHEESE_THRESHOLD: f64 = 0.27;

const SPAGHETTI_MAX_Y: i32 = 160;
const SPAGHETTI_CORNER_MAX_Y: f64 = 164.0;
const SPAGHETTI_BASE_R: f64 = 0.078;
const SPAGHETTI_ENTRANCE_FLARE: f64 = 1.12;
const SPAGHETTI_BOUND_R: f64 = SPAGHETTI_BASE_R * SPAGHETTI_ENTRANCE_FLARE + 1e-6;

const NOODLE_MAX_Y: i32 = 48;
const NOODLE_CORNER_MAX_Y: f64 = 52.0;
const NOODLE_BASE_R: f64 = 0.068;
const NOODLE_BOUND_R: f64 = NOODLE_BASE_R + 1e-6;

const ENTRANCE_MIN_SURFACE_Y: i32 = OVERWORLD_WATER_TOP + 4;
const ENTRANCE_NOISE_THRESHOLD: f64 = 0.25;

#[derive(Clone, Copy, Default)]
pub(super) struct NoiseCorner {
    pub cheese: f64,
    pub s1: f64,
    pub s2: f64,
    pub n1: f64,
    pub n2: f64,
}

#[derive(Clone, Copy)]
pub(super) struct ColumnNoiseInfo {
    pub pillar_pen: f64,
    pub entrance: bool,
}

pub(super) fn column_noise_info(
    params: &WorldgenParams,
    x: i32,
    z: i32,
    surface_y: i32,
) -> ColumnNoiseInfo {
    let pillar = params.noise_at(f64::from(x) / 14.0 + 31.5, f64::from(z) / 14.0 + 97.5);
    let pillar_pen = ((pillar - 0.30) * 1.6).max(0.0);
    let entrance = surface_y >= ENTRANCE_MIN_SURFACE_Y
        && params.noise_at(f64::from(x) / 88.0 + 149.2, f64::from(z) / 88.0 + 61.8)
            > ENTRANCE_NOISE_THRESHOLD;
    ColumnNoiseInfo {
        pillar_pen,
        entrance,
    }
}

pub(super) fn corner_at(params: &WorldgenParams, cx: i64, cy: i64, cz: i64) -> NoiseCorner {
    let wx = (cx * i64::from(CELL)) as f64;
    let wy = (cy * i64::from(CELL)) as f64;
    let wz = (cz * i64::from(CELL)) as f64;

    let cheese = if wy <= CHEESE_CORNER_MAX_Y {
        let primary = params.noise3_at(wx / 52.0, wy / 30.0, wz / 52.0);
        let detail = params.noise3_at(wx / 24.0 + 41.3, wy / 16.0 + 83.7, wz / 24.0 + 127.1);
        (primary + 0.45 * detail) / 1.45
    } else {
        -1.0
    };

    let (s1, s2) = if wy <= SPAGHETTI_CORNER_MAX_Y {
        (
            params.noise3_at(wx / 44.0 + 53.7, wy / 30.0 + 19.3, wz / 44.0 + 109.1),
            params.noise3_at(wz / 44.0 + 173.3, wx / 44.0 + 89.9, wy / 30.0 + 211.7),
        )
    } else {
        (1.0, 1.0)
    };

    let (n1, n2) = if wy <= NOODLE_CORNER_MAX_Y {
        (
            params.noise3_at(wx / 24.0 + 19.1, wy / 20.0 + 67.3, wz / 24.0 + 151.9),
            params.noise3_at(wy / 20.0 + 113.7, wz / 24.0 + 229.3, wx / 24.0 + 37.9),
        )
    } else {
        (1.0, 1.0)
    };

    NoiseCorner {
        cheese,
        s1,
        s2,
        n1,
        n2,
    }
}

#[inline]
pub(super) fn cheese_carves(y: i32, surface_y: i32, cheese: f64, pillar_pen: f64) -> bool {
    if y <= WORLD_MIN_Y || y > CHEESE_MAX_Y || y > surface_y - 4 {
        return false;
    }
    let bedrock_pen = (f64::from(-58 - y) / 5.0).clamp(0.0, 1.0) * 0.35;
    let ceil_pen = (f64::from(y - 36) / 8.0).clamp(0.0, 1.0) * 0.25;
    let surf_pen = (f64::from(y - (surface_y - 12)) / 8.0).clamp(0.0, 1.0) * 0.35;
    cheese - pillar_pen > CHEESE_THRESHOLD + bedrock_pen + ceil_pen + surf_pen
}

#[inline]
pub(super) fn spaghetti_radius_sq(y: i32, surface_y: i32, entrance: bool) -> f64 {
    if y <= WORLD_MIN_Y || y > surface_y || y > SPAGHETTI_MAX_Y {
        return 0.0;
    }
    let mut r = if y <= 56 {
        SPAGHETTI_BASE_R
    } else {
        let high_t = (f64::from(y - 56) / 48.0).clamp(0.0, 1.0);
        SPAGHETTI_BASE_R * (1.0 - 0.14 * high_t)
    };
    if y < -59 {
        r *= (f64::from(y - WORLD_MIN_Y) / 5.0).clamp(0.0, 1.0);
    }
    if entrance {
        if y >= surface_y - 4 {
            r *= SPAGHETTI_ENTRANCE_FLARE;
        }
    } else {
        if y > surface_y - 3 {
            return 0.0;
        }
        r *= (f64::from(surface_y - 3 - y) / 6.0).clamp(0.0, 1.0);
    }
    r * r
}

#[inline]
pub(super) fn noodle_radius_sq(y: i32, surface_y: i32) -> f64 {
    if y <= WORLD_MIN_Y || y > NOODLE_MAX_Y || y > surface_y - 5 {
        return 0.0;
    }
    let mut r = NOODLE_BASE_R;
    if y < -60 {
        r *= (f64::from(y - WORLD_MIN_Y) / 4.0).clamp(0.0, 1.0);
    }
    if y > 43 {
        r *= (f64::from(NOODLE_MAX_Y + 1 - y) / 5.0).clamp(0.0, 1.0);
    }
    if y > surface_y - 10 {
        r *= (f64::from(surface_y - 4 - y) / 5.0).clamp(0.0, 1.0);
    }
    r * r
}

#[inline]
fn extract(corners: &[NoiseCorner; 8], f: impl Fn(NoiseCorner) -> f64) -> [f64; 8] {
    [
        f(corners[0]),
        f(corners[1]),
        f(corners[2]),
        f(corners[3]),
        f(corners[4]),
        f(corners[5]),
        f(corners[6]),
        f(corners[7]),
    ]
}

#[inline]
fn range_crosses_band(vals: [f64; 8], radius: f64) -> bool {
    let mut lo = vals[0];
    let mut hi = vals[0];
    for &v in &vals[1..] {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    lo <= radius && hi >= -radius
}

/// Evaluates whether a single Overworld voxel is carved by 3D noise caves using the
/// exact same 4x4x4 corner lattice and trilinear interpolation as chunk generation.
pub(super) fn is_noise_cave_at(
    params: &WorldgenParams,
    x: i32,
    y: i32,
    z: i32,
    surface_y: i32,
) -> bool {
    if y <= WORLD_MIN_Y || y > surface_y || y > SPAGHETTI_MAX_Y {
        return false;
    }
    let col = column_noise_info(params, x, z, surface_y);
    let spag_r2 = spaghetti_radius_sq(y, surface_y, col.entrance);
    let nood_r2 = noodle_radius_sq(y, surface_y);
    let allow_cheese = y <= CHEESE_MAX_Y && y <= surface_y - 4;
    if !allow_cheese && spag_r2 <= 0.0 && nood_r2 <= 0.0 {
        return false;
    }

    let cx = i64::from(x.div_euclid(CELL));
    let cy = i64::from(y.div_euclid(CELL));
    let cz = i64::from(z.div_euclid(CELL));
    let tx = f64::from(x.rem_euclid(CELL)) * CELL_INV;
    let ty = f64::from(y.rem_euclid(CELL)) * CELL_INV;
    let tz = f64::from(z.rem_euclid(CELL)) * CELL_INV;

    let corners = [
        corner_at(params, cx, cy, cz),
        corner_at(params, cx + 1, cy, cz),
        corner_at(params, cx, cy + 1, cz),
        corner_at(params, cx + 1, cy + 1, cz),
        corner_at(params, cx, cy, cz + 1),
        corner_at(params, cx + 1, cy, cz + 1),
        corner_at(params, cx, cy + 1, cz + 1),
        corner_at(params, cx + 1, cy + 1, cz + 1),
    ];

    if allow_cheese {
        let cheese = noise::trilerp(extract(&corners, |c| c.cheese), tx, ty, tz);
        if cheese_carves(y, surface_y, cheese, col.pillar_pen) {
            return true;
        }
    }
    if spag_r2 > 0.0 {
        let s1 = noise::trilerp(extract(&corners, |c| c.s1), tx, ty, tz);
        let s2 = noise::trilerp(extract(&corners, |c| c.s2), tx, ty, tz);
        if s1 * s1 + s2 * s2 < spag_r2 {
            return true;
        }
    }
    if nood_r2 > 0.0 {
        let n1 = noise::trilerp(extract(&corners, |c| c.n1), tx, ty, tz);
        let n2 = noise::trilerp(extract(&corners, |c| c.n2), tx, ty, tz);
        if n1 * n1 + n2 * n2 < nood_r2 {
            return true;
        }
    }
    false
}

#[inline]
fn grid_index(cx: usize, cy: usize, cz: usize) -> usize {
    (cy * CORNER_XZ + cz) * CORNER_XZ + cx
}

/// Evaluates all 3D noise caves for one chunk up to `max_surface_y`, invoking `visit(lx, y, lz)`
/// for every voxel where any noise cave type (cheese, spaghetti, or noodle) carves.
pub(super) fn visit_chunk_noise_caves(
    params: &WorldgenParams,
    base_x: i32,
    base_z: i32,
    heights: &[[i32; SECTION_SIZE as usize]; SECTION_SIZE as usize],
    max_surface_y: i32,
    mut visit: impl FnMut(i32, i32, i32),
) {
    let limit_y = max_surface_y.min(SPAGHETTI_MAX_Y);
    if limit_y <= WORLD_MIN_Y {
        return;
    }
    let y_cells = ((limit_y - WORLD_MIN_Y) / CELL + 1) as usize;
    let corner_y = y_cells + 1;

    let cx0 = i64::from(base_x.div_euclid(CELL));
    let cy0 = i64::from(WORLD_MIN_Y.div_euclid(CELL));
    let cz0 = i64::from(base_z.div_euclid(CELL));

    let mut grid = vec![NoiseCorner::default(); CORNER_XZ * CORNER_XZ * corner_y];
    for cy in 0..corner_y {
        for cz in 0..CORNER_XZ {
            for cx in 0..CORNER_XZ {
                grid[grid_index(cx, cy, cz)] =
                    corner_at(params, cx0 + cx as i64, cy0 + cy as i64, cz0 + cz as i64);
            }
        }
    }

    let mut cols = [[ColumnNoiseInfo {
        pillar_pen: 0.0,
        entrance: false,
    }; SECTION_SIZE as usize]; SECTION_SIZE as usize];
    for lz in 0..SECTION_SIZE as usize {
        for lx in 0..SECTION_SIZE as usize {
            cols[lz][lx] = column_noise_info(
                params,
                base_x.wrapping_add(lx as i32),
                base_z.wrapping_add(lz as i32),
                heights[lz][lx],
            );
        }
    }

    let cells_xz = (SECTION_SIZE / CELL) as usize;
    for cy in 0..y_cells {
        let cell_y = WORLD_MIN_Y + (cy as i32) * CELL;
        for cz in 0..cells_xz {
            let cell_z = (cz as i32) * CELL;
            for cx in 0..cells_xz {
                let cell_x = (cx as i32) * CELL;
                let mut cell_max_h = WORLD_MIN_Y;
                for dz in 0..CELL as usize {
                    for dx in 0..CELL as usize {
                        cell_max_h =
                            cell_max_h.max(heights[cell_z as usize + dz][cell_x as usize + dx]);
                    }
                }
                if cell_y > cell_max_h {
                    continue;
                }

                let corners = [
                    grid[grid_index(cx, cy, cz)],
                    grid[grid_index(cx + 1, cy, cz)],
                    grid[grid_index(cx, cy + 1, cz)],
                    grid[grid_index(cx + 1, cy + 1, cz)],
                    grid[grid_index(cx, cy, cz + 1)],
                    grid[grid_index(cx + 1, cy, cz + 1)],
                    grid[grid_index(cx, cy + 1, cz + 1)],
                    grid[grid_index(cx + 1, cy + 1, cz + 1)],
                ];
                let cheese_c = extract(&corners, |c| c.cheese);
                let s1_c = extract(&corners, |c| c.s1);
                let s2_c = extract(&corners, |c| c.s2);
                let n1_c = extract(&corners, |c| c.n1);
                let n2_c = extract(&corners, |c| c.n2);

                let can_cheese =
                    cell_y <= CHEESE_MAX_Y && cheese_c.iter().any(|&v| v > CHEESE_THRESHOLD - 1e-6);
                let can_spaghetti = cell_y <= SPAGHETTI_MAX_Y
                    && range_crosses_band(s1_c, SPAGHETTI_BOUND_R)
                    && range_crosses_band(s2_c, SPAGHETTI_BOUND_R);
                let can_noodle = cell_y <= NOODLE_MAX_Y
                    && range_crosses_band(n1_c, NOODLE_BOUND_R)
                    && range_crosses_band(n2_c, NOODLE_BOUND_R);
                if !can_cheese && !can_spaghetti && !can_noodle {
                    continue;
                }

                for dy in 0..CELL {
                    let wy = cell_y + dy;
                    if wy <= WORLD_MIN_Y || wy > cell_max_h || wy > SPAGHETTI_MAX_Y {
                        continue;
                    }
                    let ty = f64::from(dy) * CELL_INV;
                    for dz in 0..CELL {
                        let lz = cell_z + dz;
                        let tz = f64::from(dz) * CELL_INV;
                        for dx in 0..CELL {
                            let lx = cell_x + dx;
                            let surface_y = heights[lz as usize][lx as usize];
                            if wy > surface_y {
                                continue;
                            }
                            let tx = f64::from(dx) * CELL_INV;
                            let col = cols[lz as usize][lx as usize];
                            let mut carved = false;
                            if can_cheese && wy <= CHEESE_MAX_Y && wy <= surface_y - 4 {
                                let cheese = noise::trilerp(cheese_c, tx, ty, tz);
                                carved = cheese_carves(wy, surface_y, cheese, col.pillar_pen);
                            }
                            if !carved && can_spaghetti {
                                let spag_r2 = spaghetti_radius_sq(wy, surface_y, col.entrance);
                                if spag_r2 > 0.0 {
                                    let s1 = noise::trilerp(s1_c, tx, ty, tz);
                                    let s2 = noise::trilerp(s2_c, tx, ty, tz);
                                    carved = s1 * s1 + s2 * s2 < spag_r2;
                                }
                            }
                            if !carved && can_noodle {
                                let nood_r2 = noodle_radius_sq(wy, surface_y);
                                if nood_r2 > 0.0 {
                                    let n1 = noise::trilerp(n1_c, tx, ty, tz);
                                    let n2 = noise::trilerp(n2_c, tx, ty, tz);
                                    carved = n1 * n1 + n2 * n2 < nood_r2;
                                }
                            }
                            if carved {
                                visit(lx, wy, lz);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) fn classify_noise_cave_at(
    params: &WorldgenParams,
    x: i32,
    y: i32,
    z: i32,
    surface_y: i32,
) -> (bool, bool, bool) {
    if y <= WORLD_MIN_Y || y > surface_y || y > SPAGHETTI_MAX_Y {
        return (false, false, false);
    }
    let col = column_noise_info(params, x, z, surface_y);
    let cx = i64::from(x.div_euclid(CELL));
    let cy = i64::from(y.div_euclid(CELL));
    let cz = i64::from(z.div_euclid(CELL));
    let tx = f64::from(x.rem_euclid(CELL)) * CELL_INV;
    let ty = f64::from(y.rem_euclid(CELL)) * CELL_INV;
    let tz = f64::from(z.rem_euclid(CELL)) * CELL_INV;
    let corners = [
        corner_at(params, cx, cy, cz),
        corner_at(params, cx + 1, cy, cz),
        corner_at(params, cx, cy + 1, cz),
        corner_at(params, cx + 1, cy + 1, cz),
        corner_at(params, cx, cy, cz + 1),
        corner_at(params, cx + 1, cy, cz + 1),
        corner_at(params, cx, cy + 1, cz + 1),
        corner_at(params, cx + 1, cy + 1, cz + 1),
    ];
    let cheese = cheese_carves(
        y,
        surface_y,
        noise::trilerp(extract(&corners, |c| c.cheese), tx, ty, tz),
        col.pillar_pen,
    );
    let spag_r2 = spaghetti_radius_sq(y, surface_y, col.entrance);
    let spag = if spag_r2 > 0.0 {
        let s1 = noise::trilerp(extract(&corners, |c| c.s1), tx, ty, tz);
        let s2 = noise::trilerp(extract(&corners, |c| c.s2), tx, ty, tz);
        s1 * s1 + s2 * s2 < spag_r2
    } else {
        false
    };
    let nood_r2 = noodle_radius_sq(y, surface_y);
    let nood = if nood_r2 > 0.0 {
        let n1 = noise::trilerp(extract(&corners, |c| c.n1), tx, ty, tz);
        let n2 = noise::trilerp(extract(&corners, |c| c.n2), tx, ty, tz);
        n1 * n1 + n2 * n2 < nood_r2
    } else {
        false
    };
    (cheese, spag, nood)
}
