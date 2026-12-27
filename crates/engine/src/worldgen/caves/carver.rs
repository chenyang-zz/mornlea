//! Horizon-adapted worm cave carver, vertical terraced canyon carver, and packed CarvingMask.
//!
//! References Horizon `horizon-world/src/worldgen/carver.rs`, `carver/canyon.rs`,
//! `carver/generation.rs`, and `horizon-core/src/carving{,.rs,/ellipsoid.rs}`.

use super::super::{SECTION_SHIFT, WORLD_MAX_Y, WORLD_MIN_Y, ore_hash};
use std::cell::RefCell;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;

const WORLD_HEIGHT: usize = (WORLD_MAX_Y - WORLD_MIN_Y) as usize;
const WORDS_PER_COLUMN: usize = WORLD_HEIGHT / 64;
const MASK_WORDS: usize = 256 * WORDS_PER_COLUMN;

// Origin scan radius in chunks: max displacement <= 84 steps + 7.5 radius = 91.5 blocks,
// strictly less than the 97-block minimum gap from distance 7 chunks.
const SCAN_RADIUS: i32 = 6;
const MAX_CARVER_STEPS: i32 = 84;

const CAVE_SALT: u64 = 0x4341_5645_574F_524D;
const CANYON_SALT: u64 = 0x4341_4E59_4F4E_5256;

const CAVE_PROBABILITY: f32 = 0.14;
const CANYON_PROBABILITY: f32 = 0.025;
const CANYON_Y_SCALE: f64 = 3.0;
const CANYON_WIDTH_SMOOTHNESS: i32 = 3;

const MASK_CACHE_LEN: usize = 8;

/// Compact 16x384x16 bitmask covering `WORLD_MIN_Y..WORLD_MAX_Y` (6 u64 words per column).
pub(super) struct CarvingMask {
    words: Box<[u64; MASK_WORDS]>,
    any: bool,
}

impl CarvingMask {
    fn new() -> Self {
        Self {
            words: vec![0u64; MASK_WORDS]
                .into_boxed_slice()
                .try_into()
                .expect("exact mask size"),
            any: false,
        }
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        !self.any
    }

    #[inline]
    pub(super) fn is_carved(&self, lx: i32, y: i32, lz: i32) -> bool {
        if !self.any || y <= WORLD_MIN_Y || y >= WORLD_MAX_Y {
            return false;
        }
        let col = ((lx as usize) << 4) | (lz as usize);
        let yi = (y - WORLD_MIN_Y) as usize;
        (self.words[col * WORDS_PER_COLUMN + (yi >> 6)] >> (yi & 63)) & 1 != 0
    }

    #[inline]
    fn carve_column_run(&mut self, lx: i32, lz: i32, y_lo: i32, y_hi: i32) {
        let lo = y_lo.max(WORLD_MIN_Y + 1);
        let hi = y_hi.min(WORLD_MAX_Y - 1);
        if lo > hi || !(0..16).contains(&lx) || !(0..16).contains(&lz) {
            return;
        }
        self.any = true;
        let col = ((lx as usize) << 4) | (lz as usize);
        let start = (lo - WORLD_MIN_Y) as usize;
        let end = (hi - WORLD_MIN_Y) as usize;
        let base = col * WORDS_PER_COLUMN;
        let w0 = start >> 6;
        let w1 = end >> 6;
        let head = u64::MAX << (start & 63);
        let tail = u64::MAX >> (63 - (end & 63));
        if w0 == w1 {
            self.words[base + w0] |= head & tail;
        } else {
            self.words[base + w0] |= head;
            for w in (w0 + 1)..w1 {
                self.words[base + w] = u64::MAX;
            }
            self.words[base + w1] |= tail;
        }
    }
}

/// Deterministic 64-bit SplitMix stream for carver trajectories.
#[derive(Clone, Copy)]
struct CarverRng {
    state: u64,
}

impl CarverRng {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[inline]
    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    #[inline]
    fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    #[inline]
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        debug_assert!(bound > 0);
        (self.next_u64() % (bound as u64)) as i32
    }
}

#[inline]
fn can_reach(target: [i32; 2], x: f64, z: f64, step: i32, end: i32, thickness: f64) -> bool {
    let dx = x - f64::from(target[0].wrapping_shl(SECTION_SHIFT).wrapping_add(8));
    let dz = z - f64::from(target[1].wrapping_shl(SECTION_SHIFT).wrapping_add(8));
    let remaining = f64::from(end - step);
    let radius = thickness + 18.0;
    dx * dx + dz * dz - remaining * remaining <= radius * radius
}

fn carve_ellipsoid(
    target: [i32; 2],
    [x, y, z]: [f64; 3],
    horizontal: f64,
    vertical: f64,
    mask: &mut CarvingMask,
    mut skip: impl FnMut([f64; 3], i32) -> bool,
) {
    if horizontal <= 0.0 || vertical <= 0.0 {
        return;
    }
    let cx = target[0].wrapping_shl(SECTION_SHIFT);
    let cz = target[1].wrapping_shl(SECTION_SHIFT);
    let reach = 16.0 + horizontal * 2.0;
    if (x - f64::from(cx.wrapping_add(8))).abs() > reach
        || (z - f64::from(cz.wrapping_add(8))).abs() > reach
    {
        return;
    }
    let min_x = ((x - horizontal).floor() as i32 - cx - 1).max(0);
    let max_x = ((x + horizontal).floor() as i32 - cx).min(15);
    let min_y = ((y - vertical).floor() as i32 - 1).max(WORLD_MIN_Y);
    let max_y = ((y + vertical).floor() as i32 + 1).min(WORLD_MAX_Y - 1);
    let min_z = ((z - horizontal).floor() as i32 - cz - 1).max(0);
    let max_z = ((z + horizontal).floor() as i32 - cz).min(15);

    let inv_h = 1.0 / horizontal;
    let inv_v = 1.0 / vertical;
    for lx in min_x..=max_x {
        let nx = (f64::from(cx.wrapping_add(lx)) + 0.5 - x) * inv_h;
        for lz in min_z..=max_z {
            let nz = (f64::from(cz.wrapping_add(lz)) + 0.5 - z) * inv_h;
            if nx * nx + nz * nz >= 1.0 {
                continue;
            }
            let mut run_hi: Option<i32> = None;
            let mut by = max_y;
            while by > min_y {
                let ny = (f64::from(by) - 0.5 - y) * inv_v;
                if !skip([nx, ny, nz], by) {
                    run_hi.get_or_insert(by);
                } else if let Some(hi) = run_hi.take() {
                    mask.carve_column_run(lx, lz, by + 1, hi);
                }
                by -= 1;
            }
            if let Some(hi) = run_hi {
                mask.carve_column_run(lx, lz, min_y + 1, hi);
            }
        }
    }
}

struct CaveRun<'a> {
    target: [i32; 2],
    mask: &'a mut CarvingMask,
    horizontal: f64,
    vertical: f64,
    floor: f64,
}

#[derive(Clone, Copy)]
struct Tunnel {
    seed: u64,
    pos: [f64; 3],
    thickness: f64,
    yaw: f64,
    pitch: f64,
    start: i32,
    end: i32,
    vertical_scale: f64,
}

impl CaveRun<'_> {
    fn ellipsoid(&mut self, pos: [f64; 3], horizontal: f64, vertical: f64) {
        let floor = self.floor;
        carve_ellipsoid(
            self.target,
            pos,
            horizontal,
            vertical,
            self.mask,
            |[nx, ny, nz], _| ny <= floor || nx * nx + ny * ny + nz * nz >= 1.0,
        );
    }

    fn tunnel(&mut self, mut path: Tunnel) {
        let mut rng = CarverRng::new(path.seed);
        let split = rng.next_int_bound((path.end / 2).max(1)) + path.end / 4;
        let gentle = rng.next_int_bound(6) == 0;
        let (mut yaw_change, mut pitch_change) = (0.0f64, 0.0f64);

        let center_x = f64::from(self.target[0].wrapping_shl(SECTION_SHIFT).wrapping_add(8));
        let center_z = f64::from(self.target[1].wrapping_shl(SECTION_SHIFT).wrapping_add(8));
        let max_radius = (1.5 + path.thickness) * self.horizontal;
        let reach_sq = (11.0 + max_radius) * (11.0 + max_radius);

        for step in path.start..path.end {
            let (sin_pitch, cos_pitch) = path.pitch.sin_cos();
            let (sin_yaw, cos_yaw) = path.yaw.sin_cos();
            path.pos[0] += cos_yaw * cos_pitch;
            path.pos[1] += sin_pitch;
            path.pos[2] += sin_yaw * cos_pitch;
            path.pitch *= if gentle { 0.92 } else { 0.7 };
            path.pitch += pitch_change * 0.1;
            path.yaw += yaw_change * 0.1;
            pitch_change *= 0.9;
            yaw_change *= 0.75;
            pitch_change += (rng.next_f64() - rng.next_f64()) * rng.next_f64() * 2.0;
            yaw_change += (rng.next_f64() - rng.next_f64()) * rng.next_f64() * 4.0;

            if step == split && path.thickness > 1.0 {
                for delta_yaw in [-FRAC_PI_2, FRAC_PI_2] {
                    let seed = rng.next_u64();
                    let thickness = rng.next_f64() * 0.5 + 0.5;
                    self.tunnel(Tunnel {
                        seed,
                        thickness,
                        yaw: path.yaw + delta_yaw,
                        pitch: path.pitch / 3.0,
                        start: step,
                        vertical_scale: 1.0,
                        ..path
                    });
                }
                return;
            }
            if rng.next_int_bound(4) == 0 {
                continue;
            }
            if !can_reach(
                self.target,
                path.pos[0],
                path.pos[2],
                step,
                path.end,
                path.thickness,
            ) {
                return;
            }
            let dx = path.pos[0] - center_x;
            let dz = path.pos[2] - center_z;
            if dx * dx + dz * dz > reach_sq {
                continue;
            }
            let radius = 1.5 + (PI * step as f64 / path.end as f64).sin() * path.thickness;
            let vertical = radius * path.vertical_scale;
            self.ellipsoid(path.pos, radius * self.horizontal, vertical * self.vertical);
        }
    }
}

fn carve_cave_origin(world_seed: i64, target: [i32; 2], origin: [i32; 2], mask: &mut CarvingMask) {
    let mut rng = CarverRng::new(ore_hash(world_seed, origin[0], 0, origin[1], CAVE_SALT));
    if rng.next_f32() > CAVE_PROBABILITY {
        return;
    }
    let starts = 1 + rng.next_int_bound(3);
    for _ in 0..starts {
        let x = f64::from(origin[0].wrapping_shl(SECTION_SHIFT) + rng.next_int_bound(16));
        let y = f64::from(-54 + rng.next_int_bound(107));
        let z = f64::from(origin[1].wrapping_shl(SECTION_SHIFT) + rng.next_int_bound(16));
        let horizontal = 0.7 + rng.next_f64() * 0.7;
        let vertical = 0.8 + rng.next_f64() * 0.5;
        let floor = -0.9 + rng.next_f64() * 0.4;
        let mut run = CaveRun {
            target,
            mask,
            horizontal,
            vertical,
            floor,
        };
        let mut tunnels = 1;
        if rng.next_int_bound(4) == 0 {
            let room_v_mult = 0.5 + rng.next_f64() * 0.4;
            let room_radius = 1.5 + (1.0 + rng.next_f64() * 5.0);
            run.ellipsoid([x + 1.0, y, z], room_radius, room_radius * room_v_mult);
            tunnels += rng.next_int_bound(4);
        }
        for _ in 0..tunnels {
            let yaw = rng.next_f64() * TAU;
            let pitch = (rng.next_f64() - 0.5) * 0.25;
            let mut thickness = 0.7 + rng.next_f64() * 1.2;
            if rng.next_int_bound(10) == 0 {
                thickness = (thickness * (1.0 + rng.next_f64() * rng.next_f64() * 1.5)).min(3.5);
            }
            let end = MAX_CARVER_STEPS - rng.next_int_bound(24);
            let seed = rng.next_u64();
            run.tunnel(Tunnel {
                seed,
                pos: [x, y, z],
                thickness,
                yaw,
                pitch,
                start: 0,
                end,
                vertical_scale: 1.0,
            });
        }
    }
}

fn carve_canyon_origin(
    world_seed: i64,
    target: [i32; 2],
    origin: [i32; 2],
    mask: &mut CarvingMask,
) {
    let mut rng = CarverRng::new(ore_hash(world_seed, origin[0], 1, origin[1], CANYON_SALT));
    if rng.next_f32() > CANYON_PROBABILITY {
        return;
    }
    let mut x = f64::from(origin[0].wrapping_shl(SECTION_SHIFT) + rng.next_int_bound(16));
    let mut y = f64::from(-16 + rng.next_int_bound(69));
    let mut z = f64::from(origin[1].wrapping_shl(SECTION_SHIFT) + rng.next_int_bound(16));
    let mut yaw = rng.next_f64() * TAU;
    let mut pitch = (rng.next_f64() - 0.5) * 0.25;
    let thickness = 1.5 + rng.next_f64() * 1.5;
    let end = MAX_CARVER_STEPS - rng.next_int_bound(24);
    let mut local = CarverRng::new(rng.next_u64());

    let mut width = [1.0f32; WORLD_HEIGHT];
    let mut factor = 1.0f32;
    for (idx, slot) in width.iter_mut().enumerate() {
        if idx == 0 || local.next_int_bound(CANYON_WIDTH_SMOOTHNESS) == 0 {
            factor = 1.0 + local.next_f32() * local.next_f32();
        }
        *slot = factor * factor;
    }

    let (mut yaw_change, mut pitch_change) = (0.0f64, 0.0f64);
    for step in 0..end {
        let mut horizontal = 1.5 + (step as f64 * PI / end as f64).sin() * thickness;
        let mut vertical = horizontal * CANYON_Y_SCALE;
        horizontal *= 0.75 + 0.25 * local.next_f64();
        let center = 1.0 - (0.5 - step as f64 / end as f64).abs() * 2.0;
        let mult = 1.0 + center;
        vertical = (mult * vertical) * (0.75 + 0.25 * local.next_f64());

        let (sin_pitch, cos_pitch) = pitch.sin_cos();
        let (sin_yaw, cos_yaw) = yaw.sin_cos();
        x += cos_yaw * cos_pitch;
        y += sin_pitch;
        z += sin_yaw * cos_pitch;
        pitch *= 0.7;
        pitch += pitch_change * 0.05;
        yaw += yaw_change * 0.05;
        pitch_change *= 0.8;
        yaw_change *= 0.5;
        pitch_change += (local.next_f64() - local.next_f64()) * local.next_f64() * 2.0;
        yaw_change += (local.next_f64() - local.next_f64()) * local.next_f64() * 4.0;

        if local.next_int_bound(4) == 0 {
            continue;
        }
        if !can_reach(target, x, z, step, end, thickness) {
            return;
        }
        carve_ellipsoid(
            target,
            [x, y, z],
            horizontal,
            vertical,
            mask,
            |[nx, ny, nz], by| {
                let ledge = width[(by - WORLD_MIN_Y) as usize];
                (nx * nx + nz * nz) * f64::from(ledge) + ny * ny / 6.0 >= 1.0
            },
        );
    }
}

fn build_carving_mask(
    world_seed: i64,
    target: [i32; 2],
    include_caves: bool,
    include_canyons: bool,
) -> CarvingMask {
    let mut mask = CarvingMask::new();
    for dx in -SCAN_RADIUS..=SCAN_RADIUS {
        for dz in -SCAN_RADIUS..=SCAN_RADIUS {
            let origin = [target[0].wrapping_add(dx), target[1].wrapping_add(dz)];
            if include_caves {
                carve_cave_origin(world_seed, target, origin, &mut mask);
            }
            if include_canyons {
                carve_canyon_origin(world_seed, target, origin, &mut mask);
            }
        }
    }
    mask
}

struct MaskCacheEntry {
    key: (i64, i32, i32),
    mask: Rc<CarvingMask>,
}

struct MaskCache {
    entries: [Option<MaskCacheEntry>; MASK_CACHE_LEN],
    next_slot: usize,
}

impl MaskCache {
    const fn new() -> Self {
        Self {
            entries: [const { None }; MASK_CACHE_LEN],
            next_slot: 0,
        }
    }

    fn get_or_build(&mut self, world_seed: i64, chunk_x: i32, chunk_z: i32) -> Rc<CarvingMask> {
        let key = (world_seed, chunk_x, chunk_z);
        for entry in self.entries.iter().flatten() {
            if entry.key == key {
                return Rc::clone(&entry.mask);
            }
        }
        let mask = Rc::new(build_carving_mask(
            world_seed,
            [chunk_x, chunk_z],
            true,
            true,
        ));
        self.entries[self.next_slot] = Some(MaskCacheEntry {
            key,
            mask: Rc::clone(&mask),
        });
        self.next_slot = (self.next_slot + 1) % MASK_CACHE_LEN;
        mask
    }
}

thread_local! {
    static CARVING_CACHE: RefCell<MaskCache> = const { RefCell::new(MaskCache::new()) };
}

pub(super) fn carving_mask_for(world_seed: i64, chunk_x: i32, chunk_z: i32) -> Rc<CarvingMask> {
    CARVING_CACHE.with_borrow_mut(|cache| cache.get_or_build(world_seed, chunk_x, chunk_z))
}

#[cfg(test)]
pub(super) fn cave_only_mask_for(world_seed: i64, chunk_x: i32, chunk_z: i32) -> CarvingMask {
    build_carving_mask(world_seed, [chunk_x, chunk_z], true, false)
}

#[cfg(test)]
pub(super) fn canyon_only_mask_for(world_seed: i64, chunk_x: i32, chunk_z: i32) -> CarvingMask {
    build_carving_mask(world_seed, [chunk_x, chunk_z], false, true)
}
