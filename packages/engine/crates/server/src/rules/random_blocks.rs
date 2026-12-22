//! Bounded deterministic random rules over compact Ready chunks.
//!
//! The reducer owns active-set admission. This provider observes each prior
//! staged write, including the height cache, and uses checked transactions.

use std::{collections::BTreeSet, f64::consts::PI};

use crate::core::{
    contracts::{
        BlockObservation, BlockWrite, ChunkKey, EnvironmentState, PhaseReport, RuleCall, RulePhase,
        ServerError, SystemRule,
    },
    state::TickContext,
};
use crate::rules::environment::{effective_day_phase_at, year_phase_at};
use crate::rules::farmland;
use crate::rules::supports::{SnowSupport, snow_support};
use domain::mining::is_snow_layer;
use domain::{BlockPos, Dimension, Weather};
use engine::native::{
    contracts::world::{TreeOp, TreeRequest},
    tree::NativeTree,
};

const AIR: u16 = 0;
const DIRT: u16 = 3;
const GRASS: u16 = 4;
const SHORT_GRASS: u16 = 84;
const SNOW_FIRST: u16 = 85;
const SNOW_LAST: u16 = 88;
const SAPLING: u16 = 89;
const CROP_GROWTH_SALT: u64 = 0xc0ffee5eedca11ed;

fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

/// Samples with replacement using the source section hash chain and bound.
pub fn sample_cells(
    seed: i64,
    tick: u64,
    key: ChunkKey,
    section: u8,
    attempts: u8,
) -> Result<Vec<u16>, ServerError> {
    if section >= 24 {
        return Err(ServerError::InvalidInput { field: "section" });
    }
    if attempts > 64 {
        return Err(ServerError::InvalidInput {
            field: "random_attempts",
        });
    }
    let mut hash = mix(seed as u64);
    for part in [
        tick,
        u64::from(key.dimension.get()),
        u64::from(key.pos.x() as u32),
        u64::from(key.pos.z() as u32),
        u64::from(section),
    ] {
        hash = mix(hash ^ part);
    }
    Ok((0..attempts)
        .map(|i| (mix(hash ^ u64::from(i)) % 4096) as u16)
        .collect())
}

pub(crate) fn roll(seed: i64, tick: u64, dim: Dimension, pos: BlockPos, salt: u64) -> u64 {
    let mut hash = mix(seed as u64 ^ salt);
    for part in [
        tick,
        u64::from(dim.get()),
        u64::from(pos.x() as u32),
        u64::from(pos.y() as u32),
        u64::from(pos.z() as u32),
    ] {
        hash = mix(hash ^ part);
    }
    hash
}

pub(crate) fn climate(env: &EnvironmentState, y: i32) -> f32 {
    let year = year_phase_at(env.world_time, env.season_offset);
    let phase = effective_day_phase_at(env.world_time, env.day_phase_offset, env.season_offset);
    let precip = if matches!(env.weather, Weather::Rain | Weather::Thunder) {
        -4.0
    } else {
        0.0
    };
    let lapse = if y > 64 {
        -1.25 * f64::from(y - 64)
    } else {
        0.0
    };
    (11.0
        + 19.0 * (2.0 * PI * year).sin()
        + 5.0 * (2.0 * PI * (f64::from(phase) - 6000.0) / 24_000.0).sin()
        + precip
        + lapse)
        .clamp(-40.0, 45.0) as f32
}

fn write(ctx: &mut TickContext<'_>, old: BlockObservation, new: u16) -> bool {
    let Ok(write) = BlockWrite::try_new(old, new) else {
        return false;
    };
    ctx.transaction()
        .try_system(SystemRule::RandomBlock, vec![write])
        .is_ok()
}

fn sky(ctx: &TickContext<'_>, dim: Dimension, pos: BlockPos) -> bool {
    ctx.read()
        .highest_non_air(dim, pos.x(), pos.z())
        .is_some_and(|top| top <= pos.y())
}

fn crop_family(block: u16) -> Option<(u16, u16)> {
    [(37, 44), (46, 53), (54, 61)]
        .into_iter()
        .find(|(start, mature)| (*start..=*mature).contains(&block))
}

fn crop_growth_speed(
    view: &crate::core::state::AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    (start, mature): (u16, u16),
) -> f32 {
    let mut speed = 1.0f32;
    let under_y = pos.y() - 1;
    for xx in -1..=1 {
        let Some(x) = pos.x().checked_add(xx) else {
            continue;
        };
        for zz in -1..=1 {
            let Some(z) = pos.z().checked_add(zz) else {
                continue;
            };
            let mut block_speed = match view.block(dim, BlockPos::new(x, under_y, z)) {
                Some(farmland::FARMLAND_WET) => 3.0f32,
                Some(farmland::FARMLAND_DRY) => 1.0f32,
                _ => 0.0f32,
            };
            if xx != 0 || zz != 0 {
                block_speed /= 4.0;
            }
            speed += block_speed;
        }
    }
    let same = |dx: i32, dz: i32| -> bool {
        let (Some(x), Some(z)) = (pos.x().checked_add(dx), pos.z().checked_add(dz)) else {
            return false;
        };
        view.block(dim, BlockPos::new(x, pos.y(), z))
            .is_some_and(|b| (start..=mature).contains(&b))
    };
    let horizontal = same(-1, 0) || same(1, 0);
    let vertical = same(0, -1) || same(0, 1);
    let diagonal = same(-1, -1) || same(1, -1) || same(1, 1) || same(-1, 1);
    if (horizontal && vertical) || diagonal {
        speed /= 2.0;
    }
    speed
}

pub(crate) fn try_build_oak_tree_writes(
    view: &crate::core::state::AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    seed: i64,
) -> Option<Vec<BlockWrite>> {
    let tree = NativeTree
        .tree_blocks(&TreeRequest {
            seed,
            root: [pos.x(), pos.y(), pos.z()],
        })
        .ok()?;
    let mut writes = Vec::with_capacity(tree.records().len());
    for record in tree.records() {
        let (Some(x), Some(z)) = (
            pos.x().checked_add(i32::from(record.offset[0])),
            pos.z().checked_add(i32::from(record.offset[2])),
        ) else {
            return None;
        };
        let target = BlockPos::new(x, pos.y() + i32::from(record.offset[1]), z);
        let existing = view.observation(dim, target)?;
        if target != pos && existing.block != AIR && existing.block != SHORT_GRASS {
            return None;
        }
        writes.push(BlockWrite::try_new(existing, record.block).ok()?);
    }
    Some(writes)
}

fn settle(
    ctx: &mut TickContext<'_>,
    env: &EnvironmentState,
    dim: Dimension,
    pos: BlockPos,
) -> bool {
    let Some(old) = ctx.read().observation(dim, pos) else {
        return false;
    };
    let block = old.block;
    let below = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
    let above = BlockPos::new(pos.x(), pos.y() + 1, pos.z());
    let (seed, tick) = (env.seed, env.next_tick);
    if let Some(family @ (_, mature)) = crop_family(block) {
        if block == mature || !sky(ctx, dim, pos) {
            return false;
        }
        let speed = crop_growth_speed(&ctx.read(), dim, pos, family);
        let bound = (25.0 / speed) as u64 + 1;
        return roll(seed, tick, dim, pos, CROP_GROWTH_SALT).is_multiple_of(bound)
            && write(ctx, old, block + 1);
    }
    if farmland::is_farmland(block) {
        let (sky_exposed, temp_c) = if matches!(env.weather, Weather::Rain | Weather::Thunder) {
            (
                pos.y() >= 319 || sky(ctx, dim, above),
                climate(env, above.y().min(319)),
            )
        } else {
            (false, 0.0)
        };
        return farmland::settle_farmland_random_tick(
            ctx,
            env,
            dim,
            old,
            above,
            sky_exposed,
            temp_c,
        );
    }
    if block == SAPLING {
        if pos.y() > 311
            || !matches!(ctx.read().block(dim, below), Some(DIRT | GRASS))
            || !sky(ctx, dim, pos)
            || roll(seed, tick, dim, pos, 0x5341504c47524f57) & 7 != 0
        {
            return false;
        }
        let Some(writes) = try_build_oak_tree_writes(&ctx.read(), dim, pos, seed) else {
            return false;
        };
        return ctx
            .transaction()
            .try_system(SystemRule::RandomBlock, writes)
            .is_ok();
    }
    if block == DIRT && roll(seed, tick, dim, pos, 0x4752535052454144) & 3 == 0 {
        let cover = ctx.read().block(dim, above);
        if cover == Some(AIR) || cover.is_some_and(is_snow_layer) {
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (Some(x), Some(z)) = (pos.x().checked_add(dx), pos.z().checked_add(dz)) else {
                    continue;
                };
                if ctx.read().block(dim, BlockPos::new(x, pos.y(), z)) == Some(GRASS) {
                    if write(ctx, old, GRASS) {
                        return true;
                    }
                    break;
                }
            }
        }
    }
    let Some(support) = snow_support(block) else {
        return false;
    };
    if pos.y() == 319 {
        return false;
    }
    let Some(layer) = ctx.read().observation(dim, above) else {
        return false;
    };
    let can_accumulate = matches!(support, SnowSupport::Ground)
        && matches!(env.weather, Weather::Rain | Weather::Thunder);
    if is_snow_layer(layer.block) {
        let temp = climate(env, above.y());
        if temp > 2.0 {
            return write(
                ctx,
                layer,
                if layer.block == SNOW_FIRST {
                    AIR
                } else {
                    layer.block - 1
                },
            );
        }
        return temp <= 0.0
            && can_accumulate
            && layer.block < SNOW_LAST
            && sky(ctx, dim, above)
            && write(ctx, layer, layer.block + 1);
    }
    layer.block == AIR
        && can_accumulate
        && climate(env, above.y()) <= 0.0
        && ctx.read().highest_non_air(dim, pos.x(), pos.z()) == Some(pos.y())
        && write(ctx, layer, SNOW_FIRST)
}

/// Validates the frozen batch shape. Its active set is supplied to `advance`.
pub fn run(_ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::RandomBlock
        || call.actor.is_some()
        || call.command.is_some()
        || call.internal.is_some()
    {
        return Ok(PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0,
        });
    }
    Ok(PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    })
}

/// Samples each unique Ready key in sorted section order. All key spans are
/// checked before mutation so an extreme coordinate cannot leave a prefix.
pub fn advance(ctx: &mut TickContext<'_>, active: &[ChunkKey]) -> Result<PhaseReport, ServerError> {
    let env = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::InvalidInput {
            field: "environment",
        })?;
    let keys: BTreeSet<_> = active.iter().copied().collect();
    for key in &keys {
        for coordinate in [key.pos.x(), key.pos.z()] {
            let base = i64::from(coordinate) * 16;
            if base < i64::from(i32::MIN) || base + 15 > i64::from(i32::MAX) {
                return Err(ServerError::InvalidInput { field: "chunk_key" });
            }
        }
    }
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    for key in keys {
        if !ctx.read().ready_chunk(key) {
            continue;
        }
        let (base_x, base_z) = (key.pos.x() * 16, key.pos.z() * 16);
        for section in 0..24 {
            for cell in sample_cells(
                env.seed,
                env.next_tick,
                key,
                section,
                env.tunables.random_attempts(),
            )? {
                let pos = BlockPos::new(
                    base_x + i32::from(cell & 15),
                    -64 + i32::from(section) * 16 + i32::from(cell >> 8),
                    base_z + i32::from((cell >> 4) & 15),
                );
                report.examined += 1;
                if settle(ctx, &env, key.dimension, pos) {
                    report.applied += 1;
                }
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::contracts::RuleTunables;

    #[test]
    fn climate_source_anchors() {
        let mut env = EnvironmentState {
            seed: 7,
            next_tick: 0,
            world_time: 7_800,
            day_phase_offset: 0,
            season_offset: 64_200,
            weather: Weather::Clear,
            weather_remaining: 0,
            difficulty: 0,
            tunables: RuleTunables::source_defaults(),
        };
        assert_eq!(climate(&env, 64), 30.0);
        assert_eq!(climate(&env, 88), 0.0);
        env.world_time = 4_200;
        env.season_offset = 211_800;
        assert_eq!(climate(&env, 64), -8.0);
        env.world_time = 6_000;
        env.season_offset = 282_000;
        env.weather = Weather::Rain;
        assert_eq!(climate(&env, 69), 0.75);
    }
}
