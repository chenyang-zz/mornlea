//! Horizon-aligned 3D ore vein clusters with air-exposure checks and chunk-local caching.

mod specs;
use specs::{CountRule, OVERWORLD_ORE_SPECS, OreRng, OreSpec, kind_from_byte, sample_height};
#[cfg(test)]
use specs::{DEEPSLATE_FULL_MAX_Y, DEEPSLATE_TRANSITION_MAX_Y};
pub(super) use specs::{OreKind, overworld_rock_at, resolve_ore_block};

use super::caves::{
    AquiferChunkCache, CarvedFill, CarvingMask, aquifer_fill, carving_mask_for, is_noise_cave_at,
    is_seabed_protected,
};
use super::{
    CHUNK_VOLUME, HeightMap, OVERWORLD_WATER_TOP, SECTION_SHIFT, SECTION_SIZE, WORLD_MAX_Y,
    WORLD_MIN_Y, WorldgenParams, dense_index, ore_hash_i64,
};
use crate::native::contracts::world::OverworldUnderground;
use std::cell::RefCell;
use std::f32::consts::PI as PI_F32;
use std::rc::Rc;

const MAX_VEIN_SIZE: usize = 20;
const ORE_CACHE_LEN: usize = 8;

struct DenseHint<'a> {
    dense: &'a [u16],
    lava: u16,
}

#[inline]
fn is_overworld_air_exposure(params: &WorldgenParams, wx: i64, y: i32, wz: i64) -> bool {
    if y <= WORLD_MIN_Y {
        return false;
    }
    if y >= WORLD_MAX_Y {
        return true;
    }
    if wx < i64::from(i32::MIN)
        || wx > i64::from(i32::MAX)
        || wz < i64::from(i32::MIN)
        || wz > i64::from(i32::MAX)
    {
        return false;
    }
    let x = wx as i32;
    let z = wz as i32;
    let height = params.height_at(x, z);
    if y > height {
        return y > OVERWORLD_WATER_TOP;
    }
    if is_seabed_protected(y, height) {
        return false;
    }
    let mask = carving_mask_for(params.seed, x >> SECTION_SHIFT, z >> SECTION_SHIFT);
    let carved = mask.is_carved(x & 15, y, z & 15) || is_noise_cave_at(params, x, y, z, height);
    carved && aquifer_fill(params, x, y, z, height) == CarvedFill::Air
}

struct AirExposureCtx<'a> {
    params: &'a WorldgenParams,
    base_x: i64,
    base_z: i64,
    heights: &'a HeightMap,
    mask: &'a CarvingMask,
    aquifers: &'a AquiferChunkCache,
    dense: Option<DenseHint<'a>>,
}

impl AirExposureCtx<'_> {
    #[inline]
    fn cell_is_air(&self, lx: i32, y: i32, lz: i32) -> bool {
        if y <= WORLD_MIN_Y {
            return false;
        }
        if y >= WORLD_MAX_Y {
            return true;
        }
        if !(0..SECTION_SIZE).contains(&lx) || !(0..SECTION_SIZE).contains(&lz) {
            return is_overworld_air_exposure(
                self.params,
                self.base_x + i64::from(lx),
                y,
                self.base_z + i64::from(lz),
            );
        }
        let height = self.heights[lz as usize][lx as usize];
        if y > height {
            return y > OVERWORLD_WATER_TOP;
        }
        let wx = (self.base_x + i64::from(lx)) as i32;
        let wz = (self.base_z + i64::from(lz)) as i32;
        if let Some(hint) = &self.dense {
            let m = self.params.materials;
            if hint.dense[dense_index(lx, y, lz)] != m.air {
                return false;
            }
            if m.water != m.air && hint.lava != m.air {
                return true;
            }
            return self.aquifers.fill_at(self.params, wx, y, wz, height) == CarvedFill::Air;
        }
        if is_seabed_protected(y, height) {
            return false;
        }
        let carved =
            self.mask.is_carved(lx, y, lz) || is_noise_cave_at(self.params, wx, y, wz, height);
        carved && self.aquifers.fill_at(self.params, wx, y, wz, height) == CarvedFill::Air
    }

    #[inline]
    fn is_exposed(&self, lx: i32, y: i32, lz: i32) -> bool {
        self.cell_is_air(lx - 1, y, lz)
            || self.cell_is_air(lx + 1, y, lz)
            || self.cell_is_air(lx, y - 1, lz)
            || self.cell_is_air(lx, y + 1, lz)
            || self.cell_is_air(lx, y, lz - 1)
            || self.cell_is_air(lx, y, lz + 1)
    }
}

#[inline]
fn skip_air_exposure(seed: i64, wx: i64, y: i32, wz: i64, spec: OreSpec) -> bool {
    if spec.discard_chance <= 0.0 {
        return true;
    }
    if spec.discard_chance >= 1.0 {
        return false;
    }
    let roll = ((ore_hash_i64(seed, wx, i64::from(y), wz, spec.discard_salt) >> 40) as f32)
        * (1.0 / ((1u32 << 24) as f32));
    roll >= spec.discard_chance
}

/// Rasterizes one Horizon `OreFeature` interpolated sphere chain into `overlay` for the target chunk.
fn rasterize_vein(
    ctx: &AirExposureCtx<'_>,
    spec: OreSpec,
    origin: [i64; 3],
    max_surface_y: i32,
    mut rng: OreRng,
    overlay: &mut [u8; CHUNK_VOLUME],
) {
    let size = usize::from(spec.size);
    let size_f = f32::from(spec.size);
    let spread = f64::from(size_f / 8.0);
    let max_r_bound = ((size_f / 16.0 * 2.0 + 1.0) / 2.0).ceil() as i64;
    let reach_xz = spread.ceil() as i64 + max_r_bound;
    let reach_y = 2 + max_r_bound as i32;

    if origin[1] - i64::from(reach_y) > i64::from(max_surface_y)
        || origin[1] + i64::from(reach_y) <= i64::from(WORLD_MIN_Y)
        || origin[0] + reach_xz < ctx.base_x
        || origin[0] - reach_xz > ctx.base_x + 15
        || origin[2] + reach_xz < ctx.base_z
        || origin[2] - reach_xz > ctx.base_z + 15
    {
        return;
    }

    let dir = f64::from(rng.next_f32() * PI_F32);
    let (sin_d, cos_d) = (dir.sin(), dir.cos());
    let x0 = origin[0] as f64 + sin_d * spread;
    let x1 = origin[0] as f64 - sin_d * spread;
    let z0 = origin[2] as f64 + cos_d * spread;
    let z1 = origin[2] as f64 - cos_d * spread;
    let y0 = (origin[1] + i64::from(rng.next_int_bound(3) - 2)) as f64;
    let y1 = (origin[1] + i64::from(rng.next_int_bound(3) - 2)) as f64;

    let mut spheres = [[0.0f64; 4]; MAX_VEIN_SIZE];
    let mut max_radius = 0.0f64;
    for (i, entry) in spheres[..size].iter_mut().enumerate() {
        let step = i as f32 / size_f;
        let step64 = f64::from(step);
        let cx = x0 + step64 * (x1 - x0);
        let cy = y0 + step64 * (y1 - y0);
        let cz = z0 + step64 * (z1 - z0);
        let ss = rng.next_f64() * f64::from(size_f) / 16.0;
        let sine = (PI_F32 * step).sin();
        let r = (f64::from(sine + 1.0) * ss + 1.0) / 2.0;
        max_radius = max_radius.max(r);
        *entry = [cx, cy, cz, r];
    }

    let segment = {
        let (dx, dy, dz) = (x1 - x0, y1 - y0, z1 - z0);
        (dx * dx + dy * dy + dz * dz).sqrt() / f64::from(size_f)
    };
    for i1 in 0..size.saturating_sub(1) {
        let r1 = spheres[i1][3];
        if r1 <= 0.0 {
            continue;
        }
        for i2 in (i1 + 1)..size {
            let r2 = spheres[i2][3];
            if r2 <= 0.0 {
                continue;
            }
            let d = (i2 - i1) as f64 * segment;
            let dr = r1 - r2;
            if dr * dr > d * d {
                if dr > 0.0 {
                    spheres[i2][3] = -1.0;
                } else {
                    spheres[i1][3] = -1.0;
                    break;
                }
            }
            if d > max_radius {
                break;
            }
        }
    }

    let mut col_ranges = [(i32::MAX, i32::MIN); 256];
    let mut any_hit = false;
    for &[cx, cy, cz, r] in &spheres[..size] {
        if r <= 0.0 {
            continue;
        }
        let x_lo = ((cx - r).floor() as i64 - ctx.base_x).clamp(0, 16) as i32;
        let x_hi = ((cx + r).floor() as i64 - ctx.base_x).clamp(-1, 15) as i32;
        let z_lo = ((cz - r).floor() as i64 - ctx.base_z).clamp(0, 16) as i32;
        let z_hi = ((cz + r).floor() as i64 - ctx.base_z).clamp(-1, 15) as i32;
        if x_lo > x_hi || z_lo > z_hi {
            continue;
        }
        let r2 = r * r;
        for lx in x_lo..=x_hi {
            let dx = (ctx.base_x + i64::from(lx)) as f64 + 0.5 - cx;
            let rem_x = r2 - dx * dx;
            if rem_x <= 0.0 {
                continue;
            }
            for lz in z_lo..=z_hi {
                let dz = (ctx.base_z + i64::from(lz)) as f64 + 0.5 - cz;
                let rem_xz = rem_x - dz * dz;
                if rem_xz <= 0.0 {
                    continue;
                }
                let dy = rem_xz.sqrt();
                let y_lo = ((cy - 0.5 - dy).floor() as i32 + 1).max(WORLD_MIN_Y + 1);
                let y_hi = ((cy - 0.5 + dy).ceil() as i32 - 1)
                    .min(ctx.heights[lz as usize][lx as usize])
                    .min(WORLD_MAX_Y - 1);
                if y_lo <= y_hi {
                    let slot = &mut col_ranges[(lz as usize) * 16 + lx as usize];
                    slot.0 = slot.0.min(y_lo);
                    slot.1 = slot.1.max(y_hi);
                    any_hit = true;
                }
            }
        }
    }

    if !any_hit {
        return;
    }
    let kind_byte = spec.kind as u8;
    for lz in 0..SECTION_SIZE {
        let wz = ctx.base_z + i64::from(lz);
        for lx in 0..SECTION_SIZE {
            let (lo, hi) = col_ranges[(lz as usize) * 16 + lx as usize];
            if lo > hi {
                continue;
            }
            let wx = ctx.base_x + i64::from(lx);
            for y in lo..=hi {
                let idx = dense_index(lx, y, lz);
                if overlay[idx] != 0 {
                    continue;
                }
                if skip_air_exposure(ctx.params.seed, wx, y, wz, spec) || !ctx.is_exposed(lx, y, lz)
                {
                    overlay[idx] = kind_byte;
                }
            }
        }
    }
}

fn build_ore_overlay(
    params: &WorldgenParams,
    eff_cx: i32,
    eff_cz: i32,
    heights: &HeightMap,
    mask: &CarvingMask,
    aquifers: &AquiferChunkCache,
    dense: Option<DenseHint<'_>>,
) -> Box<[u8; CHUNK_VOLUME]> {
    let mut overlay: Box<[u8; CHUNK_VOLUME]> = vec![0u8; CHUNK_VOLUME]
        .into_boxed_slice()
        .try_into()
        .expect("exact chunk volume");
    let mut max_surface_y = WORLD_MIN_Y;
    for row in heights {
        for &h in row {
            max_surface_y = max_surface_y.max(h);
        }
    }
    let ctx = AirExposureCtx {
        params,
        base_x: i64::from(eff_cx) << SECTION_SHIFT,
        base_z: i64::from(eff_cz) << SECTION_SHIFT,
        heights,
        mask,
        aquifers,
        dense,
    };

    for spec in OVERWORLD_ORE_SPECS {
        for dcz in -1..=1i64 {
            let scz = i64::from(eff_cz) + dcz;
            for dcx in -1..=1i64 {
                let scx = i64::from(eff_cx) + dcx;
                let mut chunk_rng = OreRng::new(ore_hash_i64(params.seed, scx, 0, scz, spec.salt));
                let attempts = match spec.count {
                    CountRule::Fixed(n) => n,
                    CountRule::Rarity(denom) => {
                        u32::from(chunk_rng.next_int_bound(denom as i32) == 0)
                    }
                };
                for _ in 0..attempts {
                    let ox = (scx << SECTION_SHIFT) + i64::from(chunk_rng.next_int_bound(16));
                    let oz = (scz << SECTION_SHIFT) + i64::from(chunk_rng.next_int_bound(16));
                    let oy = i64::from(sample_height(spec.height, &mut chunk_rng));
                    let vein_rng = OreRng::new(chunk_rng.next_u64());
                    rasterize_vein(
                        &ctx,
                        spec,
                        [ox, oy, oz],
                        max_surface_y,
                        vein_rng,
                        &mut overlay,
                    );
                }
            }
        }
    }
    overlay
}

#[inline]
fn perm_fingerprint(perm: &[u8; 512]) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325u64;
    for chunk in perm[..256].chunks_exact(8) {
        let word = u64::from_le_bytes(chunk.try_into().unwrap());
        hash ^= word;
        hash = hash.wrapping_mul(0x1000_0000_01B3);
    }
    hash
}

type CacheKey = (i64, u64, i32, i32);

struct OreCacheEntry {
    key: CacheKey,
    overlay: Rc<[u8; CHUNK_VOLUME]>,
}

struct OreCache {
    entries: [Option<OreCacheEntry>; ORE_CACHE_LEN],
    next_slot: usize,
}

impl OreCache {
    const fn new() -> Self {
        Self {
            entries: [const { None }; ORE_CACHE_LEN],
            next_slot: 0,
        }
    }

    fn get(&self, key: CacheKey) -> Option<Rc<[u8; CHUNK_VOLUME]>> {
        for entry in self.entries.iter().flatten() {
            if entry.key == key {
                return Some(Rc::clone(&entry.overlay));
            }
        }
        None
    }

    fn insert(&mut self, key: CacheKey, overlay: Rc<[u8; CHUNK_VOLUME]>) {
        self.entries[self.next_slot] = Some(OreCacheEntry { key, overlay });
        self.next_slot = (self.next_slot + 1) % ORE_CACHE_LEN;
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.entries = [const { None }; ORE_CACHE_LEN];
        self.next_slot = 0;
    }
}

thread_local! {
    static ORE_CACHE: RefCell<OreCache> = const { RefCell::new(OreCache::new()) };
}

#[cfg(test)]
pub(super) fn clear_ore_cache() {
    ORE_CACHE.with_borrow_mut(OreCache::clear);
}

impl WorldgenParams {
    pub(super) fn overworld_ore_kind_at(&self, x: i32, y: i32, z: i32) -> OreKind {
        if !(WORLD_MIN_Y + 1..WORLD_MAX_Y).contains(&y) {
            return OreKind::None;
        }
        let eff_cx = x >> SECTION_SHIFT;
        let eff_cz = z >> SECTION_SHIFT;
        let key = (self.seed, perm_fingerprint(&self.perm), eff_cx, eff_cz);
        let overlay = ORE_CACHE.with_borrow_mut(|cache| {
            if let Some(hit) = cache.get(key) {
                return hit;
            }
            let base_x = eff_cx.wrapping_shl(SECTION_SHIFT);
            let base_z = eff_cz.wrapping_shl(SECTION_SHIFT);
            let mut heights = HeightMap::default();
            for (lz, row) in heights.iter_mut().enumerate() {
                for (lx, cell) in row.iter_mut().enumerate() {
                    *cell = self.height_at(
                        base_x.wrapping_add(lx as i32),
                        base_z.wrapping_add(lz as i32),
                    );
                }
            }
            let mask = carving_mask_for(self.seed, eff_cx, eff_cz);
            let aquifers = AquiferChunkCache::new(self.seed, eff_cx, eff_cz);
            let built: Rc<[u8; CHUNK_VOLUME]> = Rc::from(build_ore_overlay(
                self, eff_cx, eff_cz, &heights, &mask, &aquifers, None,
            ));
            cache.insert(key, Rc::clone(&built));
            built
        });
        kind_from_byte(overlay[dense_index(x & 15, y, z & 15)])
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_overworld_ores(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        heights: &HeightMap,
        mask: &CarvingMask,
        aquifers: &AquiferChunkCache,
        lava: u16,
        underground: OverworldUnderground,
        dense: &mut [u16],
    ) {
        let base_x = chunk_x.wrapping_shl(SECTION_SHIFT);
        let base_z = chunk_z.wrapping_shl(SECTION_SHIFT);
        let eff_cx = base_x >> SECTION_SHIFT;
        let eff_cz = base_z >> SECTION_SHIFT;
        let key = (self.seed, perm_fingerprint(&self.perm), eff_cx, eff_cz);
        let overlay = ORE_CACHE.with_borrow_mut(|cache| {
            if let Some(hit) = cache.get(key) {
                return hit;
            }
            let built: Rc<[u8; CHUNK_VOLUME]> = Rc::from(build_ore_overlay(
                self,
                eff_cx,
                eff_cz,
                heights,
                mask,
                aquifers,
                Some(DenseHint { dense, lava }),
            ));
            cache.insert(key, Rc::clone(&built));
            built
        });

        let m = self.materials;
        for (cell, &raw) in dense.iter_mut().zip(overlay.iter()) {
            if raw == 0 {
                continue;
            }
            let is_deepslate = *cell == underground.deepslate;
            if (*cell == m.stone || is_deepslate)
                && let Some(ore) =
                    resolve_ore_block(kind_from_byte(raw), is_deepslate, &m, underground)
            {
                *cell = ore;
            }
        }
    }
}

#[cfg(test)]
mod tests;
