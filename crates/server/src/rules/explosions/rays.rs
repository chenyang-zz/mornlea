use std::collections::HashSet;

use domain::blocks::AIR;
use domain::{BlockPos, Dimension, DimensionHeight};

use crate::core::contracts::EnvironmentState;
use crate::core::interaction::{RayBlockMode, RayFluidMode, RayShape, RayWorld, clip_world};
use crate::core::state::{AuthorityRayReader, AuthorityReadView};
use crate::rules::mobs::{roll_f32, splitmix64};

const RAY_POWER_SALT: u64 = 0x4558_504c_5241_5953;
const RAY_SLACK: f64 = 1.0e-3;
const CLEAR_MAX_CELLS: i64 = 1024;
const EXPOSURE_MAX_VISITS: usize = 4096;

#[derive(Clone, Copy, Default)]
struct RayCell {
    taken: f32,
    flags: u8,
}

impl RayCell {
    const KNOWN: u8 = 1;
    const STOP: u8 = 2;
    const IN_SET: u8 = 4;
}

struct RayGrid {
    lo: [i32; 3],
    side: usize,
    cells: Vec<RayCell>,
}

impl RayGrid {
    fn new(center: [f64; 3], radius: f32) -> Self {
        let half = ((radius * 1.74) as i32).saturating_add(2).clamp(0, 24);
        let side = 2 * half as usize + 1;
        Self {
            lo: center.map(|c| (c.floor() as i32).wrapping_sub(half)),
            side,
            cells: vec![RayCell::default(); side * side * side],
        }
    }

    fn index(&self, pos: [i32; 3]) -> Option<usize> {
        let [x, y, z] = std::array::from_fn(|k| pos[k].wrapping_sub(self.lo[k]) as u32 as usize);
        (x < self.side && y < self.side && z < self.side)
            .then(|| (y * self.side + z) * self.side + x)
    }
}

pub(super) fn explosion_seed(
    env: &EnvironmentState,
    tick: u64,
    dimension: Dimension,
    center: [f64; 3],
    salt: u64,
) -> u64 {
    let mut hash = splitmix64((env.seed as u64) ^ salt);
    hash = splitmix64(hash ^ tick);
    hash = splitmix64(hash ^ u64::from(dimension.get()));
    for coord in center {
        hash = splitmix64(hash ^ coord.to_bits());
    }
    hash
}

/// Samples the 16x16x16 outer shell of 1,352 rays and returns unique block
/// positions reachable before each ray's power decays to zero.
pub fn calculate_exploded_positions(
    view: &AuthorityReadView<'_>,
    env: &EnvironmentState,
    dimension: Dimension,
    center: [f64; 3],
    radius: f32,
) -> Vec<BlockPos> {
    if !radius.is_finite() || radius <= 0.0 || !center.iter().all(|v| v.is_finite()) {
        return Vec::new();
    }
    let height = dimension.facts().height();
    let base_hash = explosion_seed(env, view.tick(), dimension, center, RAY_POWER_SALT);
    let mut grid = RayGrid::new(center, radius);
    let mut exploded = Vec::with_capacity(256);
    let mut outside = HashSet::new();

    for (ray_index, step) in world::explosion_ray_steps().iter().enumerate() {
        let ray_hash = splitmix64(base_hash ^ (ray_index as u64));
        let mut power = radius * (0.7 + roll_f32(ray_hash) * 0.6);
        let mut at = center;
        let mut last: Option<([i32; 3], f32)> = None;

        while power > 0.0 {
            let raw = at.map(|v| v.floor() as i32);
            let grid_idx = grid.index(raw);
            let cell = grid_idx.map_or_else(RayCell::default, |idx| grid.cells[idx]);

            let (taken, stop, already_in) = if (cell.flags & RayCell::KNOWN) != 0 {
                (
                    cell.taken,
                    (cell.flags & RayCell::STOP) != 0,
                    (cell.flags & RayCell::IN_SET) != 0,
                )
            } else if let Some((seen, seen_taken)) = last
                && seen == raw
            {
                (seen_taken, false, true)
            } else {
                let pos = BlockPos::new(raw[0], raw[1], raw[2]);
                let lookup = if height.contains(pos.y()) {
                    view.block(dimension, pos)
                } else {
                    None
                };
                match lookup {
                    None => {
                        if let Some(idx) = grid_idx {
                            grid.cells[idx].flags |= RayCell::KNOWN | RayCell::STOP;
                        }
                        (0.0, true, true)
                    }
                    Some(block) => {
                        let resistance = world::block_blast_resistance(block);
                        let taken = world::ray_step_attenuation(resistance);
                        last = Some((raw, taken));
                        if let Some(idx) = grid_idx {
                            let entry = &mut grid.cells[idx];
                            entry.taken = taken;
                            entry.flags |= RayCell::KNOWN;
                        }
                        (taken, false, (cell.flags & RayCell::IN_SET) != 0)
                    }
                }
            };

            if stop {
                break;
            }
            power -= taken;
            if power > 0.0 && !already_in {
                let pos = BlockPos::new(raw[0], raw[1], raw[2]);
                if let Some(idx) = grid_idx {
                    grid.cells[idx].flags |= RayCell::IN_SET;
                    exploded.push(pos);
                } else if outside.insert(raw) {
                    exploded.push(pos);
                }
            }
            at = [at[0] + step[0], at[1] + step[1], at[2] + step[2]];
            power -= world::RAY_AIR_STEP_DECAY;
        }
    }

    exploded
}

fn ray_cell_span(a: f64, b: f64) -> (i32, i32) {
    (
        (a.min(b) - RAY_SLACK).floor() as i32,
        (a.max(b) + RAY_SLACK).floor() as i32,
    )
}

fn rays_clear(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    center: [f64; 3],
    min: [f64; 3],
    max: [f64; 3],
) -> bool {
    for k in 0..3 {
        if !(center[k].is_finite() && min[k].is_finite() && max[k].is_finite())
            || max[k] < min[k]
            || (center[k] - min[k]).abs() > 48.0
            || (center[k] - max[k]).abs() > 48.0
        {
            return false;
        }
    }
    if (0..3).all(|k| center[k] >= min[k] - 0.5 && center[k] <= max[k] + 0.5) {
        return false;
    }
    let spans: [(i32, i32); 3] = std::array::from_fn(|k| {
        let reach = if k == 1 { max[k] } else { max[k] + 0.5 };
        ray_cell_span(min[k].min(center[k]), reach.max(center[k]))
    });
    let (lo, hi) = (spans.map(|c| c.0), spans.map(|c| c.1));
    let total: i64 = (0..3).map(|k| i64::from(hi[k] - lo[k] + 1)).product();
    if total > CLEAR_MAX_CELLS {
        return false;
    }
    let height = dimension.facts().height();
    for y in lo[1]..=hi[1] {
        if !height.contains(y) {
            continue;
        }
        for z in lo[2]..=hi[2] {
            for x in lo[0]..=hi[0] {
                let Some(block) = view.block(dimension, BlockPos::new(x, y, z)) else {
                    return false;
                };
                if !world::block_ray_shape(block, RayBlockMode::Collider).is_empty() {
                    return false;
                }
            }
        }
    }
    true
}

struct ExposureRayWorld<'a, 'b> {
    reader: &'b mut AuthorityRayReader<'a>,
    height: DimensionHeight,
}

impl RayWorld for ExposureRayWorld<'_, '_> {
    type Error = ();
    type Block = u16;

    fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
        if !self.height.contains(cell[1]) {
            return Ok(AIR);
        }
        Ok(self
            .reader
            .block(BlockPos::new(cell[0], cell[1], cell[2]))
            .unwrap_or(AIR))
    }

    fn block_shape(
        &mut self,
        block: Self::Block,
        cell: [i32; 3],
        mode: RayBlockMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(self
            .reader
            .block_shape(BlockPos::new(cell[0], cell[1], cell[2]), block, mode))
    }

    fn fluid_shape(
        &mut self,
        _block: Self::Block,
        _cell: [i32; 3],
        _mode: RayFluidMode,
    ) -> Result<RayShape, Self::Error> {
        Ok(RayShape::Empty)
    }
}

/// Vanilla/Horizon `ServerExplosion.getSeenPercent` against block colliders.
pub fn seen_percent(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    center: [f64; 3],
    min: [f64; 3],
    max: [f64; 3],
) -> f32 {
    if rays_clear(view, dimension, center, min, max) {
        return 1.0;
    }
    let xs = 1.0 / ((max[0] - min[0]) * 2.0 + 1.0);
    let ys = 1.0 / ((max[1] - min[1]) * 2.0 + 1.0);
    let zs = 1.0 / ((max[2] - min[2]) * 2.0 + 1.0);
    if !xs.is_finite() || !ys.is_finite() || !zs.is_finite() || xs <= 0.0 || ys <= 0.0 || zs <= 0.0
    {
        return 0.0;
    }
    let x_offset = (1.0 - (1.0 / xs).floor() * xs) / 2.0;
    let z_offset = (1.0 - (1.0 / zs).floor() * zs) / 2.0;
    let height = dimension.facts().height();
    let mut reader = AuthorityRayReader::new(view, dimension);
    let mut ray_world = ExposureRayWorld {
        reader: &mut reader,
        height,
    };

    let mut missed = 0u32;
    let mut total = 0u32;
    let mut xx = 0.0;
    while xx <= 1.0 {
        let mut yy = 0.0;
        while yy <= 1.0 {
            let mut zz = 0.0;
            while zz <= 1.0 {
                let from = [
                    min[0] + (max[0] - min[0]) * xx + x_offset,
                    min[1] + (max[1] - min[1]) * yy,
                    min[2] + (max[2] - min[2]) * zz + z_offset,
                ];
                let clear = clip_world(
                    &mut ray_world,
                    from,
                    center,
                    RayBlockMode::Collider,
                    RayFluidMode::None,
                    EXPOSURE_MAX_VISITS,
                )
                .is_ok_and(|hit| hit.is_none());
                if clear {
                    missed += 1;
                }
                total += 1;
                zz += zs;
            }
            yy += ys;
        }
        xx += xs;
    }
    if total == 0 {
        0.0
    } else {
        missed as f32 / total as f32
    }
}
