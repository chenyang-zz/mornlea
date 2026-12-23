//! Reusable local block-light and sky-light solver for mob spawning and sunburn.

use domain::{BlockPos, Dimension};
use world::mob_rules::{
    block_emission, block_light_attenuation, blocks_direct_sky, is_block_opaque,
};

use crate::core::contracts::ServerError;
use crate::core::state::AuthorityReadView;

const LIGHT_RADIUS: i32 = 14;
const LIGHT_SIDE: usize = (2 * LIGHT_RADIUS + 1) as usize;
const LIGHT_STRIDE_Z: usize = LIGHT_SIDE;
const LIGHT_STRIDE_X: usize = LIGHT_SIDE * LIGHT_SIDE;
const LIGHT_CELLS: usize = LIGHT_SIDE * LIGHT_SIDE * LIGHT_SIDE;
const LIGHT_MAX_LEVEL: u8 = 15;
const CENTER_INDEX: usize = (LIGHT_RADIUS as usize * LIGHT_SIDE + LIGHT_RADIUS as usize)
    * LIGHT_SIDE
    + LIGHT_RADIUS as usize;
const UNOBSERVED: u16 = u16::MAX;
const WORLD_MIN_Y: i32 = -64;
const WORLD_MAX_Y: i32 = 320;

/// Reusable scratch buffers for local 29x29x29 light queries.
/// Owned by `AuthorityState` and loaned per phase so steady-state ticks allocate nothing.
#[derive(Debug)]
pub(crate) struct MobLightScratch {
    blocks: Vec<u16>,
    levels: Vec<u8>,
    buckets: [Vec<u16>; 16],
}

impl Default for MobLightScratch {
    fn default() -> Self {
        Self::new()
    }
}

impl MobLightScratch {
    pub(crate) fn new() -> Self {
        Self {
            blocks: vec![UNOBSERVED; LIGHT_CELLS],
            levels: vec![0; LIGHT_CELLS],
            buckets: std::array::from_fn(|_| Vec::new()),
        }
    }

    fn clear_buckets(&mut self) {
        for bucket in &mut self.buckets {
            bucket.clear();
        }
    }
}

fn window_origin(center: BlockPos) -> Result<[i32; 3], ServerError> {
    let invalid = ServerError::InvalidInput { field: "actor" };
    let base_x = center.x().checked_sub(LIGHT_RADIUS).ok_or(invalid)?;
    let _ = center.x().checked_add(LIGHT_RADIUS).ok_or(invalid)?;
    let base_y = center.y().checked_sub(LIGHT_RADIUS).ok_or(invalid)?;
    let _ = center.y().checked_add(LIGHT_RADIUS).ok_or(invalid)?;
    let base_z = center.z().checked_sub(LIGHT_RADIUS).ok_or(invalid)?;
    let _ = center.z().checked_add(LIGHT_RADIUS).ok_or(invalid)?;
    Ok([base_x, base_y, base_z])
}

/// Reports whether `pos` has an unobstructed vertical line to open sky (`sky_light == 15`).
/// Uses `highest_non_air` to prune upward scans immediately on ready chunks.
#[allow(dead_code)]
pub(crate) fn can_see_sky(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> bool {
    if pos.y() < WORLD_MIN_Y {
        return false;
    }
    if let Some(highest) = view.highest_non_air(dimension, pos.x(), pos.z()) {
        if pos.y() > highest {
            return true;
        }
        for y in pos.y()..=highest {
            let Some(block) = view.block(dimension, BlockPos::new(pos.x(), y, pos.z())) else {
                return false;
            };
            if blocks_direct_sky(block) {
                return false;
            }
        }
        return true;
    }
    if pos.y() >= WORLD_MAX_Y {
        return false;
    }
    for y in pos.y()..WORLD_MAX_Y {
        let Some(block) = view.block(dimension, BlockPos::new(pos.x(), y, pos.z())) else {
            return false;
        };
        if blocks_direct_sky(block) {
            return false;
        }
    }
    true
}

/// Computes local block light (`0..=15`) at `center` over a 29x29x29 window using
/// one chunk-grouped box fill and descending-level bucket BFS.
#[allow(dead_code)]
pub(crate) fn local_block_light(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    center: BlockPos,
    scratch: &mut MobLightScratch,
) -> Result<u8, ServerError> {
    let origin = window_origin(center)?;
    scratch.blocks.fill(UNOBSERVED);
    view.fill_block_box_y_fast(
        dimension,
        origin,
        [LIGHT_SIDE as u32; 3],
        None,
        &mut scratch.blocks,
    );

    let mut any_emitter = false;
    for (idx, &block) in scratch.blocks.iter().enumerate() {
        if block == UNOBSERVED {
            continue;
        }
        let emission = block_emission(block);
        if emission > 0 {
            if !any_emitter {
                scratch.levels.fill(0);
                for bucket in &mut scratch.buckets {
                    bucket.clear();
                }
                any_emitter = true;
            }
            scratch.levels[idx] = emission;
            scratch.buckets[usize::from(emission)].push(idx as u16);
        }
    }
    if !any_emitter {
        return Ok(0);
    }

    propagate_buckets(scratch, |block| 1 + block_light_attenuation(block));
    Ok(scratch.levels[CENTER_INDEX])
}

/// Computes local sky light (`0..=15`) at `center`.
/// Fast-paths to `15` when `can_see_sky(center)` holds; otherwise seeds direct-sky cells
/// across the 29x29 column footprint and propagates via descending-level bucket BFS.
#[allow(dead_code)]
pub(crate) fn local_sky_light(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    center: BlockPos,
    scratch: &mut MobLightScratch,
) -> Result<u8, ServerError> {
    let origin = window_origin(center)?;
    if can_see_sky(view, dimension, center) {
        return Ok(LIGHT_MAX_LEVEL);
    }

    scratch.blocks.fill(UNOBSERVED);
    view.fill_block_box_y_fast(
        dimension,
        origin,
        [LIGHT_SIDE as u32; 3],
        None,
        &mut scratch.blocks,
    );

    let [base_x, base_y, base_z] = origin;
    let top_y = base_y + LIGHT_SIDE as i32 - 1;
    let mut any_seed = false;

    for lx in 0..LIGHT_SIDE {
        let wx = base_x + lx as i32;
        for lz in 0..LIGHT_SIDE {
            let wz = base_z + lz as i32;
            let highest = view.highest_non_air(dimension, wx, wz);
            let direct_above = match highest {
                Some(h) => {
                    top_y >= h
                        || ((top_y + 1).max(WORLD_MIN_Y)..=h).all(|y| {
                            view.block(dimension, BlockPos::new(wx, y, wz))
                                .is_some_and(|block| !blocks_direct_sky(block))
                        })
                }
                None => {
                    top_y < WORLD_MAX_Y
                        && ((top_y + 1).max(WORLD_MIN_Y)..WORLD_MAX_Y).all(|y| {
                            view.block(dimension, BlockPos::new(wx, y, wz))
                                .is_some_and(|block| !blocks_direct_sky(block))
                        })
                }
            };
            if !direct_above {
                continue;
            }
            let col = (lx * LIGHT_SIDE + lz) * LIGHT_SIDE;
            for ly in (0..LIGHT_SIDE).rev() {
                let wy = base_y + ly as i32;
                if wy < WORLD_MIN_Y {
                    break;
                }
                if wy >= WORLD_MAX_Y {
                    if wy == WORLD_MAX_Y && highest.is_some() {
                        seed_cell(scratch, &mut any_seed, col + ly, LIGHT_MAX_LEVEL);
                    }
                    continue;
                }
                let block = scratch.blocks[col + ly];
                if block == UNOBSERVED {
                    break;
                }
                if !blocks_direct_sky(block) {
                    seed_cell(scratch, &mut any_seed, col + ly, LIGHT_MAX_LEVEL);
                } else {
                    if ly == LIGHT_SIDE - 1 && !is_block_opaque(block) {
                        seed_cell(scratch, &mut any_seed, col + ly, LIGHT_MAX_LEVEL - 1);
                    }
                    break;
                }
            }
        }
    }

    if !any_seed {
        return Ok(0);
    }

    // Direct level-15 downward sky rays through air/glass are already seeded above;
    // every remaining neighbor transition attenuates by 1 (opaque cells block).
    propagate_buckets(scratch, |_| 1);
    Ok(scratch.levels[CENTER_INDEX])
}

fn seed_cell(scratch: &mut MobLightScratch, any_seed: &mut bool, idx: usize, level: u8) {
    if !*any_seed {
        scratch.levels.fill(0);
        scratch.clear_buckets();
        *any_seed = true;
    }
    scratch.levels[idx] = level;
    scratch.buckets[usize::from(level)].push(idx as u16);
}

fn propagate_buckets(scratch: &mut MobLightScratch, step_cost: impl Fn(u16) -> u8) {
    for level in (2..=usize::from(LIGHT_MAX_LEVEL)).rev() {
        let level_u8 = level as u8;
        let (lower, upper) = scratch.buckets.split_at_mut(level);
        let current = &mut upper[0];
        for &cell in current.iter() {
            let idx = usize::from(cell);
            if scratch.levels[idx] != level_u8 {
                continue;
            }
            let ly = idx % LIGHT_SIDE;
            let xz = idx / LIGHT_SIDE;
            let lz = xz % LIGHT_SIDE;
            let lx = xz / LIGHT_SIDE;

            let mut relax = |nidx: usize| {
                let block = scratch.blocks[nidx];
                if block == UNOBSERVED || is_block_opaque(block) {
                    return;
                }
                let cost = step_cost(block);
                if level_u8 <= cost {
                    return;
                }
                let candidate = level_u8 - cost;
                if scratch.levels[nidx] >= candidate {
                    return;
                }
                scratch.levels[nidx] = candidate;
                if candidate > 1 {
                    lower[usize::from(candidate)].push(nidx as u16);
                }
            };

            if lx > 0 {
                relax(idx - LIGHT_STRIDE_X);
            }
            if lx + 1 < LIGHT_SIDE {
                relax(idx + LIGHT_STRIDE_X);
            }
            if lz > 0 {
                relax(idx - LIGHT_STRIDE_Z);
            }
            if lz + 1 < LIGHT_SIDE {
                relax(idx + LIGHT_STRIDE_Z);
            }
            if ly > 0 {
                relax(idx - 1);
            }
            if ly + 1 < LIGHT_SIDE {
                relax(idx + 1);
            }
        }
        current.clear();
    }
    scratch.buckets[1].clear();
    scratch.buckets[0].clear();
}

#[cfg(test)]
#[path = "light_tests.rs"]
mod tests;
