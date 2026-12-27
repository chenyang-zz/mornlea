//! Horizon-adapted deep lava sea, 16x12x16 Voronoi local aquifers with barrier dams,
//! and 6-neighbor cave-wall water and lava springs.
//!
//! References Horizon `horizon-world/src/worldgen/aquifer.rs`,
//! `aquifer/noise_based.rs`, and `spring.rs`.

use super::super::{WorldgenParams, ore_hash};

pub(super) const DEEP_LAVA_MAX_Y: i32 = -55;
pub(super) const LOCAL_AQUIFER_MAX_Y: i32 = 36;
const AQUIFER_MIN_COVER: i32 = 8;

const AQUIFER_POS_SALT: u64 = 0x4151_5549_4645_5250;
const AQUIFER_STATUS_SALT: u64 = 0x4151_5549_4645_5253;
const SPRING_SALT: u64 = 0x5350_5249_4E47_574C;

pub(super) const WATER_SPRING_MIN_Y: i32 = -28;
pub(super) const WATER_SPRING_MAX_Y: i32 = 52;
pub(super) const LAVA_SPRING_MIN_Y: i32 = -54;
pub(super) const LAVA_SPRING_MAX_Y: i32 = -16;
pub(super) const SPRING_MIN_COVER: i32 = 6;
const WATER_SPRING_ODDS: u64 = 96;
const LAVA_SPRING_ODDS: u64 = 192;

// For y in -54..=36, gy = (y + 1).div_euclid(12) spans -5..=3, so gy + dy spans -6..=4 (11 cells).
const GY_MIN: i32 = -6;
const GY_COUNT: usize = 11;
const GXZ_COUNT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AquiferFluid {
    Dry,
    Water { level: i32 },
    Lava { level: i32 },
}

impl AquiferFluid {
    #[inline]
    fn fill_at(self, y: i32) -> CarvedFill {
        match self {
            Self::Dry => CarvedFill::Air,
            Self::Water { level } if y < level => CarvedFill::Water,
            Self::Lava { level } if y < level => CarvedFill::Lava,
            Self::Water { .. } | Self::Lava { .. } => CarvedFill::Air,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CarvedFill {
    Air,
    Water,
    Lava,
    Barrier,
}

#[derive(Clone, Copy)]
struct VoronoiCell {
    px: i32,
    py: i32,
    pz: i32,
    status: AquiferFluid,
}

impl Default for VoronoiCell {
    fn default() -> Self {
        Self {
            px: 0,
            py: 0,
            pz: 0,
            status: AquiferFluid::Dry,
        }
    }
}

#[inline]
fn cell_data(seed: i64, cx: i32, cy: i32, cz: i32) -> VoronoiCell {
    let h_pos = ore_hash(seed, cx, cy, cz, AQUIFER_POS_SALT);
    let px = (cx << 4).wrapping_add((h_pos % 10) as i32);
    let py = cy.wrapping_mul(12).wrapping_add(((h_pos >> 16) % 9) as i32);
    let pz = (cz << 4).wrapping_add(((h_pos >> 32) % 10) as i32);

    let h_status = ore_hash(seed, cx, cy, cz, AQUIFER_STATUS_SALT);
    let roll = (h_status % 100) as u32;
    let offset = ((h_status >> 8) % 6) as i32;
    let status = if py <= -18 && roll < 11 {
        AquiferFluid::Lava {
            level: (py + 2 + offset).clamp(-53, -20),
        }
    } else if (-46..=34).contains(&py) && (11..33).contains(&roll) {
        AquiferFluid::Water {
            level: (py + 2 + offset).clamp(-44, 32),
        }
    } else {
        AquiferFluid::Dry
    };

    VoronoiCell { px, py, pz, status }
}

#[inline]
fn resolve_closest_pair(
    params: &WorldgenParams,
    [x, y, z]: [i32; 3],
    first: (i32, AquiferFluid),
    second: (i32, AquiferFluid),
) -> CarvedFill {
    let (d1, s1) = first;
    let (d2, s2) = second;
    let f1 = s1.fill_at(y);
    let f2 = s2.fill_at(y);
    if f1 == CarvedFill::Air && f2 == CarvedFill::Air {
        return CarvedFill::Air;
    }
    if f1 == CarvedFill::Water && y <= -53 {
        return CarvedFill::Barrier;
    }
    if s1 != s2 {
        let diff = d2 - d1;
        if (f1 == CarvedFill::Water && f2 == CarvedFill::Lava)
            || (f1 == CarvedFill::Lava && f2 == CarvedFill::Water)
        {
            if diff <= 72 {
                return CarvedFill::Barrier;
            }
        } else if (f1 != f2 || f1 != CarvedFill::Air) && diff <= 64 {
            let b = params.noise3_at(
                f64::from(x) / 24.0 + 17.5,
                f64::from(y) / 24.0 + 43.5,
                f64::from(z) / 24.0 + 89.5,
            );
            let threshold = 44 + (b * 14.0) as i32;
            if diff <= threshold {
                return CarvedFill::Barrier;
            }
        }
    }
    f1
}

/// Evaluates the aquifer fluid or rock barrier for a single carved voxel.
pub(super) fn aquifer_fill(
    params: &WorldgenParams,
    x: i32,
    y: i32,
    z: i32,
    column_height: i32,
) -> CarvedFill {
    if y <= DEEP_LAVA_MAX_Y {
        return CarvedFill::Lava;
    }
    if y > LOCAL_AQUIFER_MAX_Y || y > column_height - AQUIFER_MIN_COVER {
        return CarvedFill::Air;
    }

    let gx = x.wrapping_sub(5) >> 4;
    let gy = y.wrapping_add(1).div_euclid(12);
    let gz = z.wrapping_sub(5) >> 4;

    let mut d1 = i32::MAX;
    let mut d2 = i32::MAX;
    let mut s1 = AquiferFluid::Dry;
    let mut s2 = AquiferFluid::Dry;

    for dx in 0..=1i32 {
        for dy in -1..=1i32 {
            for dz in 0..=1i32 {
                let cell = cell_data(
                    params.seed,
                    gx.wrapping_add(dx),
                    gy.wrapping_add(dy),
                    gz.wrapping_add(dz),
                );
                let ox = cell.px.wrapping_sub(x);
                let oy = cell.py.wrapping_sub(y);
                let oz = cell.pz.wrapping_sub(z);
                let dist_sq = ox * ox + oy * oy + oz * oz;
                if dist_sq < d1 {
                    d2 = d1;
                    s2 = s1;
                    d1 = dist_sq;
                    s1 = cell.status;
                } else if dist_sq < d2 {
                    d2 = dist_sq;
                    s2 = cell.status;
                }
            }
        }
    }

    resolve_closest_pair(params, [x, y, z], (d1, s1), (d2, s2))
}

/// Stack-allocated Voronoi grid for one chunk (`3 x 11 x 3 = 99` cells), matching
/// `aquifer_fill` in loop order and tie-breaking bit-for-bit.
pub(super) struct AquiferChunkCache {
    gx_min: i32,
    gz_min: i32,
    cells: [VoronoiCell; GXZ_COUNT * GY_COUNT * GXZ_COUNT],
}

impl AquiferChunkCache {
    pub(super) fn new(seed: i64, chunk_x: i32, chunk_z: i32) -> Self {
        let gx_min = chunk_x.wrapping_sub(1);
        let gz_min = chunk_z.wrapping_sub(1);
        let mut cells = [VoronoiCell::default(); GXZ_COUNT * GY_COUNT * GXZ_COUNT];
        for ix in 0..GXZ_COUNT {
            for iy in 0..GY_COUNT {
                for iz in 0..GXZ_COUNT {
                    cells[Self::idx(ix, iy, iz)] = cell_data(
                        seed,
                        gx_min.wrapping_add(ix as i32),
                        GY_MIN + iy as i32,
                        gz_min.wrapping_add(iz as i32),
                    );
                }
            }
        }
        Self {
            gx_min,
            gz_min,
            cells,
        }
    }

    #[inline]
    fn idx(ix: usize, iy: usize, iz: usize) -> usize {
        (ix * GY_COUNT + iy) * GXZ_COUNT + iz
    }

    #[inline]
    pub(super) fn fill_at(
        &self,
        params: &WorldgenParams,
        x: i32,
        y: i32,
        z: i32,
        column_height: i32,
    ) -> CarvedFill {
        if y <= DEEP_LAVA_MAX_Y {
            return CarvedFill::Lava;
        }
        if y > LOCAL_AQUIFER_MAX_Y || y > column_height - AQUIFER_MIN_COVER {
            return CarvedFill::Air;
        }
        let gx = x.wrapping_sub(5) >> 4;
        let gy = y.wrapping_add(1).div_euclid(12);
        let gz = z.wrapping_sub(5) >> 4;
        let bx = gx.wrapping_sub(self.gx_min) as usize;
        let by = gy.wrapping_sub(GY_MIN) as usize;
        let bz = gz.wrapping_sub(self.gz_min) as usize;

        let mut d1 = i32::MAX;
        let mut d2 = i32::MAX;
        let mut s1 = AquiferFluid::Dry;
        let mut s2 = AquiferFluid::Dry;

        for dx in 0..=1usize {
            for dy in 0..=2usize {
                for dz in 0..=1usize {
                    let cell = self.cells[Self::idx(bx + dx, by + dy - 1, bz + dz)];
                    let ox = cell.px.wrapping_sub(x);
                    let oy = cell.py.wrapping_sub(y);
                    let oz = cell.pz.wrapping_sub(z);
                    let dist_sq = ox * ox + oy * oy + oz * oz;
                    if dist_sq < d1 {
                        d2 = d1;
                        s2 = s1;
                        d1 = dist_sq;
                        s1 = cell.status;
                    } else if dist_sq < d2 {
                        d2 = dist_sq;
                        s2 = cell.status;
                    }
                }
            }
        }

        resolve_closest_pair(params, [x, y, z], (d1, s1), (d2, s2))
    }
}

/// Sparse deterministic hash gate for cave-wall springs. Disjoint buckets ensure
/// water and lava spring candidates never overlap on the same voxel.
#[inline]
pub(super) fn spring_candidate(
    seed: i64,
    x: i32,
    y: i32,
    z: i32,
    water: u16,
    lava: u16,
    air: u16,
) -> Option<u16> {
    let can_water = water != air && (WATER_SPRING_MIN_Y..=WATER_SPRING_MAX_Y).contains(&y);
    let can_lava = lava != air && (LAVA_SPRING_MIN_Y..=LAVA_SPRING_MAX_Y).contains(&y);
    if !can_water && !can_lava {
        return None;
    }
    let h = ore_hash(seed, x, y, z, SPRING_SALT);
    if can_water && h.is_multiple_of(WATER_SPRING_ODDS) {
        return Some(water);
    }
    if can_lava && h % LAVA_SPRING_ODDS == 1 {
        return Some(lava);
    }
    None
}

/// Checks Horizon's 6-neighbor wall cavity condition on pre-spring blocks:
/// solid above and below, and horizontally 3 solid rock walls + 1 carved dry air hole.
#[inline]
pub(super) fn spring_cavity_matches(
    above: u16,
    below: u16,
    horiz: [u16; 4],
    air: u16,
    water: u16,
    lava: u16,
) -> bool {
    let is_solid = |b: u16| b != air && b != water && b != lava;
    if !is_solid(above) || !is_solid(below) {
        return false;
    }
    let mut solid_count = 0u8;
    let mut air_count = 0u8;
    for b in horiz {
        if b == air {
            air_count += 1;
        } else if is_solid(b) {
            solid_count += 1;
        } else {
            return false;
        }
    }
    solid_count == 3 && air_count == 1
}
