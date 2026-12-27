use super::*;

const DEPTHS_FLOOR_BEDROCK_TOP: i32 = -60;
const DEPTHS_ROOF_BEDROCK_BOTTOM: i32 = 123;
const DEPTHS_ROOF_SOLID_Y: i32 = 127;
const DEPTHS_BEDROCK_SPAN: u64 = 5;
const DEPTHS_BEDROCK_SALT: u64 = 0x4445_5054_4853_4252;

const DEPTHS_CELL: i32 = 4;
const DEPTHS_CELL_INV: f64 = 1.0 / (DEPTHS_CELL as f64);
const DEPTHS_XZ_SCALE: f64 = 1.0 / 32.0;
const DEPTHS_Y_SCALE: f64 = 1.0 / 20.0;
const DEPTHS_DETAIL_SCALE: f64 = 2.0;
const DEPTHS_DETAIL_WEIGHT: f64 = 0.5;
const DEPTHS_AIR_THRESHOLD: f64 = 0.02;

const DEPTHS_FLOOR_TAPER_TOP: f64 = -50.0;
const DEPTHS_FLOOR_TAPER_SPAN: f64 = 14.0;
const DEPTHS_ROOF_TAPER_BOTTOM: f64 = 108.0;
const DEPTHS_ROOF_TAPER_SPAN: f64 = 18.0;
const DEPTHS_TAPER_BIAS: f64 = 0.65;

const DEPTHS_CORNER_XZ: usize = (SECTION_SIZE / DEPTHS_CELL + 1) as usize;
const DEPTHS_Y_CELLS: usize =
    ((DEPTHS_ROOF_SOLID_Y - WORLD_MIN_Y + DEPTHS_CELL - 1) / DEPTHS_CELL) as usize;
const DEPTHS_CORNER_Y: usize = DEPTHS_Y_CELLS + 1;
const LAYER_CELLS: usize = (SECTION_SIZE as usize) * (SECTION_SIZE as usize);

fn grad3(h: u8, x: f64, y: f64, z: f64) -> f64 {
    let h = h & 15;
    let u = if h < 8 { x } else { y };
    let v = if h < 4 {
        y
    } else if h == 12 || h == 14 {
        x
    } else {
        z
    };
    let first = if h & 1 == 0 { u } else { -u };
    let second = if h & 2 == 0 { v } else { -v };
    first + second
}

#[inline]
fn trilerp(corners: [f64; 8], tx: f64, ty: f64, tz: f64) -> f64 {
    let x00 = noise::lerp(corners[0], corners[1], tx);
    let x10 = noise::lerp(corners[2], corners[3], tx);
    let x01 = noise::lerp(corners[4], corners[5], tx);
    let x11 = noise::lerp(corners[6], corners[7], tx);
    let y0 = noise::lerp(x00, x10, ty);
    let y1 = noise::lerp(x01, x11, ty);
    noise::lerp(y0, y1, tz)
}

#[inline]
fn corner_index(cx: usize, cy: usize, cz: usize) -> usize {
    (cy * DEPTHS_CORNER_XZ + cz) * DEPTHS_CORNER_XZ + cx
}

impl WorldgenParams {
    fn noise3_at(&self, x: f64, y: f64, z: f64) -> f64 {
        let fx = x.floor();
        let fy = y.floor();
        let fz = z.floor();
        let xi = ((fx as i64) & 255) as usize;
        let yi = ((fy as i64) & 255) as usize;
        let zi = ((fz as i64) & 255) as usize;
        let xf = x - fx;
        let yf = y - fy;
        let zf = z - fz;
        let u = noise::fade(xf);
        let v = noise::fade(yf);
        let w = noise::fade(zf);

        let perm = &self.perm;
        let a = perm[xi] as usize + yi;
        let aa = perm[a] as usize + zi;
        let ab = perm[a + 1] as usize + zi;
        let b = perm[xi + 1] as usize + yi;
        let ba = perm[b] as usize + zi;
        let bb = perm[b + 1] as usize + zi;

        let corners = [
            grad3(perm[aa], xf, yf, zf),
            grad3(perm[ba], xf - 1.0, yf, zf),
            grad3(perm[ab], xf, yf - 1.0, zf),
            grad3(perm[bb], xf - 1.0, yf - 1.0, zf),
            grad3(perm[aa + 1], xf, yf, zf - 1.0),
            grad3(perm[ba + 1], xf - 1.0, yf, zf - 1.0),
            grad3(perm[ab + 1], xf, yf - 1.0, zf - 1.0),
            grad3(perm[bb + 1], xf - 1.0, yf - 1.0, zf - 1.0),
        ];
        trilerp(corners, u, v, w)
    }

    fn depths_corner_density(&self, cx: i64, cy: i64, cz: i64) -> f64 {
        let wx = (cx * i64::from(DEPTHS_CELL)) as f64;
        let wy = (cy * i64::from(DEPTHS_CELL)) as f64;
        let wz = (cz * i64::from(DEPTHS_CELL)) as f64;
        let nx = wx * DEPTHS_XZ_SCALE;
        let ny = wy * DEPTHS_Y_SCALE;
        let nz = wz * DEPTHS_XZ_SCALE;
        let primary = self.noise3_at(nx, ny, nz);
        let detail = self.noise3_at(
            nx * DEPTHS_DETAIL_SCALE,
            ny * DEPTHS_DETAIL_SCALE,
            nz * DEPTHS_DETAIL_SCALE,
        );
        let cave = (primary + detail * DEPTHS_DETAIL_WEIGHT) / (1.0 + DEPTHS_DETAIL_WEIGHT);
        let floor_bias = ((DEPTHS_FLOOR_TAPER_TOP - wy) / DEPTHS_FLOOR_TAPER_SPAN).clamp(0.0, 1.0);
        let roof_bias = ((wy - DEPTHS_ROOF_TAPER_BOTTOM) / DEPTHS_ROOF_TAPER_SPAN).clamp(0.0, 1.0);
        cave + DEPTHS_TAPER_BIAS * (floor_bias + roof_bias)
    }

    #[inline]
    fn depths_bedrock_at(&self, x: i32, y: i32, z: i32) -> bool {
        if y == WORLD_MIN_Y || y >= DEPTHS_ROOF_SOLID_Y {
            return true;
        }
        let odds = if y <= DEPTHS_FLOOR_BEDROCK_TOP {
            u64::try_from(DEPTHS_FLOOR_BEDROCK_TOP + 1 - y).unwrap_or(0)
        } else if y >= DEPTHS_ROOF_BEDROCK_BOTTOM {
            u64::try_from(y - DEPTHS_ROOF_BEDROCK_BOTTOM + 1).unwrap_or(0)
        } else {
            return false;
        };
        ore_hash(self.seed, x, y, z, DEPTHS_BEDROCK_SALT) % DEPTHS_BEDROCK_SPAN < odds
    }

    #[inline]
    fn depths_cell_block(&self, x: i32, y: i32, z: i32, density: f64) -> u16 {
        if self.depths_bedrock_at(x, y, z) {
            return self.materials.bedrock;
        }
        if density <= DEPTHS_AIR_THRESHOLD {
            self.materials.air
        } else {
            self.stone_at(x, y, z)
        }
    }

    /// Evaluates one DEPTHS voxel using the same 4x4x4 density lattice as chunk generation.
    pub(crate) fn depths_block_at(&self, x: i32, y: i32, z: i32) -> u16 {
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y) {
            return self.materials.air;
        }
        if self.depths_bedrock_at(x, y, z) {
            return self.materials.bedrock;
        }
        let cx = i64::from(x.div_euclid(DEPTHS_CELL));
        let cy = i64::from(y.div_euclid(DEPTHS_CELL));
        let cz = i64::from(z.div_euclid(DEPTHS_CELL));
        let tx = f64::from(x.rem_euclid(DEPTHS_CELL)) * DEPTHS_CELL_INV;
        let ty = f64::from(y.rem_euclid(DEPTHS_CELL)) * DEPTHS_CELL_INV;
        let tz = f64::from(z.rem_euclid(DEPTHS_CELL)) * DEPTHS_CELL_INV;
        let corners = [
            self.depths_corner_density(cx, cy, cz),
            self.depths_corner_density(cx + 1, cy, cz),
            self.depths_corner_density(cx, cy + 1, cz),
            self.depths_corner_density(cx + 1, cy + 1, cz),
            self.depths_corner_density(cx, cy, cz + 1),
            self.depths_corner_density(cx + 1, cy, cz + 1),
            self.depths_corner_density(cx, cy + 1, cz + 1),
            self.depths_corner_density(cx + 1, cy + 1, cz + 1),
        ];
        self.depths_cell_block(x, y, z, trilerp(corners, tx, ty, tz))
    }

    /// Writes an enclosed cave chunk with bedrock floor/roof, 3D caverns, and ores.
    pub(super) fn generate_depths_chunk(&self, chunk_x: i32, chunk_z: i32, dense: &mut [u16]) {
        let base_x = chunk_x.wrapping_shl(SECTION_SHIFT);
        let base_z = chunk_z.wrapping_shl(SECTION_SHIFT);
        let cx0 = i64::from(base_x.div_euclid(DEPTHS_CELL));
        let cy0 = i64::from(WORLD_MIN_Y.div_euclid(DEPTHS_CELL));
        let cz0 = i64::from(base_z.div_euclid(DEPTHS_CELL));

        let mut grid = [0.0f64; DEPTHS_CORNER_XZ * DEPTHS_CORNER_XZ * DEPTHS_CORNER_Y];
        for cy in 0..DEPTHS_CORNER_Y {
            for cz in 0..DEPTHS_CORNER_XZ {
                for cx in 0..DEPTHS_CORNER_XZ {
                    grid[corner_index(cx, cy, cz)] = self.depths_corner_density(
                        cx0 + cx as i64,
                        cy0 + cy as i64,
                        cz0 + cz as i64,
                    );
                }
            }
        }

        for cy in 0..DEPTHS_Y_CELLS {
            for cz in 0..(SECTION_SIZE / DEPTHS_CELL) as usize {
                for cx in 0..(SECTION_SIZE / DEPTHS_CELL) as usize {
                    let corners = [
                        grid[corner_index(cx, cy, cz)],
                        grid[corner_index(cx + 1, cy, cz)],
                        grid[corner_index(cx, cy + 1, cz)],
                        grid[corner_index(cx + 1, cy + 1, cz)],
                        grid[corner_index(cx, cy, cz + 1)],
                        grid[corner_index(cx + 1, cy, cz + 1)],
                        grid[corner_index(cx, cy + 1, cz + 1)],
                        grid[corner_index(cx + 1, cy + 1, cz + 1)],
                    ];
                    let cell_y = WORLD_MIN_Y + (cy as i32) * DEPTHS_CELL;
                    let cell_x = (cx as i32) * DEPTHS_CELL;
                    let cell_z = (cz as i32) * DEPTHS_CELL;
                    for dy in 0..DEPTHS_CELL {
                        let wy = cell_y + dy;
                        if wy >= DEPTHS_ROOF_SOLID_Y {
                            break;
                        }
                        let ty = f64::from(dy) * DEPTHS_CELL_INV;
                        for dz in 0..DEPTHS_CELL {
                            let lz = cell_z + dz;
                            let wz = base_z.wrapping_add(lz);
                            let tz = f64::from(dz) * DEPTHS_CELL_INV;
                            for dx in 0..DEPTHS_CELL {
                                let lx = cell_x + dx;
                                let wx = base_x.wrapping_add(lx);
                                let tx = f64::from(dx) * DEPTHS_CELL_INV;
                                let density = trilerp(corners, tx, ty, tz);
                                dense[dense_index(lx, wy, lz)] =
                                    self.depths_cell_block(wx, wy, wz, density);
                            }
                        }
                    }
                }
            }
        }

        let roof_start = (DEPTHS_ROOF_SOLID_Y - WORLD_MIN_Y) as usize * LAYER_CELLS;
        dense[roof_start..].fill(self.materials.bedrock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_params(seed: i64) -> WorldgenParams {
        let mut perm = [0u8; 512];
        let mut state = (seed as u64) ^ 0xA5A5_5A5A_1234_5678;
        let mut base: [u8; 256] = std::array::from_fn(|i| i as u8);
        for i in (1..256).rev() {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let j = ((state >> 33) as usize) % (i + 1);
            base.swap(i, j);
        }
        perm[..256].copy_from_slice(&base);
        perm[256..].copy_from_slice(&base);
        let materials = Materials {
            air: 0,
            stone: 1,
            dirt: 2,
            grass: 3,
            bedrock: 4,
            snow: 5,
            sand: 6,
            clay: 7,
            gravel: 8,
            iron_ore: 9,
            coal_ore: 10,
            oak_log: 11,
            leaves: 12,
            water: 13,
            short_grass: 14,
        };
        WorldgenParams {
            seed,
            preset: TerrainPreset::Depths,
            materials,
            perm,
        }
    }

    #[test]
    fn depths_chunk_is_enclosed_deterministic_and_matches_pointwise() {
        let params = test_params(42);
        let mut dense = vec![u16::MAX; CHUNK_VOLUME];
        let mut repeat = vec![u16::MAX; CHUNK_VOLUME];
        params.generate_chunk(-1, -2, &mut dense);
        params.generate_chunk(-1, -2, &mut repeat);
        assert_eq!(dense, repeat);

        let mut other = vec![u16::MAX; CHUNK_VOLUME];
        test_params(99).generate_chunk(-1, -2, &mut other);
        assert_ne!(dense, other);

        let m = params.materials;
        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                assert_eq!(dense[dense_index(lx, WORLD_MIN_Y, lz)], m.bedrock);
                for y in DEPTHS_ROOF_SOLID_Y..WORLD_MAX_Y {
                    assert_eq!(dense[dense_index(lx, y, lz)], m.bedrock);
                }
                for y in WORLD_MIN_Y..=DEPTHS_ROOF_SOLID_Y {
                    let wx = -16 + lx;
                    let wz = -32 + lz;
                    assert_eq!(
                        params.depths_block_at(wx, y, wz),
                        dense[dense_index(lx, y, lz)],
                        "mismatch at ({wx}, {y}, {wz})"
                    );
                }
            }
        }
        assert_eq!(params.depths_block_at(0, WORLD_MIN_Y - 1, 0), m.air);
        assert_eq!(params.depths_block_at(0, WORLD_MAX_Y, 0), m.air);
        for id in [
            m.dirt,
            m.grass,
            m.snow,
            m.sand,
            m.clay,
            m.gravel,
            m.oak_log,
            m.leaves,
            m.water,
            m.short_grass,
        ] {
            assert!(!dense.contains(&id), "unexpected surface/water block {id}");
        }
    }

    #[test]
    fn depths_interior_contains_air_stone_and_both_ores() {
        let params = test_params(42);
        let m = params.materials;
        let mut air = 0usize;
        let mut stone = 0usize;
        let mut coal = 0usize;
        let mut iron = 0usize;
        let mut dense = vec![0u16; CHUNK_VOLUME];
        for cz in -1..=1 {
            for cx in -1..=1 {
                params.generate_chunk(cx, cz, &mut dense);
                for y in (WORLD_MIN_Y + 1)..DEPTHS_ROOF_SOLID_Y {
                    let start = (y - WORLD_MIN_Y) as usize * LAYER_CELLS;
                    for &b in &dense[start..start + LAYER_CELLS] {
                        if b == m.air {
                            air += 1;
                        } else if b == m.stone {
                            stone += 1;
                        } else if b == m.coal_ore {
                            coal += 1;
                        } else if b == m.iron_ore {
                            iron += 1;
                        }
                    }
                }
            }
        }
        let interior = air + stone + coal + iron;
        assert!(
            air * 10 > interior && air * 10 < interior * 9,
            "air={air} interior={interior}"
        );
        assert!(
            stone > 0 && coal > 0 && iron > 0,
            "stone={stone} coal={coal} iron={iron}"
        );
    }
}
