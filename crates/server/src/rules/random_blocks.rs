//! Bounded deterministic random rules over compact Ready chunks.
//!
//! The reducer owns active-set admission. This provider observes each prior
//! staged write, including the height cache, and uses checked transactions.

use std::borrow::Cow;

use crate::core::{
    contracts::{
        BlockObservation, BlockWrite, ChunkKey, EnvironmentState, PhaseReport, RuleCall,
        ServerError, SystemRule,
    },
    state::TickContext,
};
use crate::rules::environment::{clear_climate_base, climate_at_base};
use crate::rules::farmland;
use domain::blocks::{
    AIR, CARROT_FIRST, CARROT_MATURE, DIRT, GRASS, POTATO_FIRST, POTATO_MATURE, SAPLING,
    SHORT_GRASS, SNOW_LAYER_1, SNOW_LAYER_4, WHEAT_FIRST, WHEAT_MATURE,
};
use domain::mining::is_snow_layer;
use domain::{BlockPos, Dimension, Weather};
use engine::native::{
    contracts::world::{TreeOp, TreeRequest},
    tree::NativeTree,
};
use world::{SnowSupport, snow_support};

mod leaves;

const CROP_GROWTH_SALT: u64 = 0xc0ffee5eedca11ed;
const SAPLING_GROWTH_SALT: u64 = 0x5341504c47524f57;
const GRASS_SPREAD_SALT: u64 = 0x4752535052454144;

fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

fn section_sample_hash(seed: i64, tick: u64, key: ChunkKey, section: u8) -> u64 {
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
    hash
}

fn sample_cell_at(section_hash: u64, attempt: u8) -> u16 {
    (mix(section_hash ^ u64::from(attempt)) % 4096) as u16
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
    let hash = section_sample_hash(seed, tick, key, section);
    Ok((0..attempts).map(|i| sample_cell_at(hash, i)).collect())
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

#[cfg(test)]
pub(crate) fn climate(env: &EnvironmentState, y: i32) -> f32 {
    climate_at_base(
        clear_climate_base(env),
        env.weather,
        f64::from(y),
        None,
        Dimension::OVERWORLD,
    )
}

fn biome_and_precip(
    ctx: &TickContext<'_>,
    dim: Dimension,
    pos: BlockPos,
    above: BlockPos,
) -> (Option<domain::BiomeId>, world::BiomePrecipitation) {
    let view = ctx.read();
    let biome = view.biome(dim, above).or_else(|| view.biome(dim, pos));
    let precip = biome.map_or(world::BiomePrecipitation::Rain, |b| {
        world::biome_precipitation_at(b, above.y().min(319))
    });
    (biome, precip)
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
    dim.facts().skylight().has_skylight()
        && ctx
            .read()
            .highest_non_air(dim, pos.x(), pos.z())
            .is_some_and(|top| top <= pos.y())
}

fn crop_family(block: u16) -> Option<(u16, u16)> {
    [
        (WHEAT_FIRST, WHEAT_MATURE),
        (POTATO_FIRST, POTATO_MATURE),
        (CARROT_FIRST, CARROT_MATURE),
    ]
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

fn settle_snow(
    ctx: &mut TickContext<'_>,
    env: &EnvironmentState,
    clear_base: f64,
    dim: Dimension,
    pos: BlockPos,
    block: u16,
    above: BlockPos,
) -> bool {
    let height = dim.facts().height();
    let Some(support) = snow_support(block) else {
        return false;
    };
    if above.y() >= height.logical_cap_y() {
        return false;
    }
    let Some(layer) = ctx.read().observation(dim, above) else {
        return false;
    };
    let (biome, precip) = biome_and_precip(ctx, dim, pos, above);
    let can_accumulate = matches!(support, SnowSupport::Ground)
        && dim.facts().allows_precipitation()
        && matches!(env.weather, Weather::Rain | Weather::Thunder)
        && precip != world::BiomePrecipitation::None;
    let temp = climate_at_base(clear_base, env.weather, f64::from(above.y()), biome, dim);
    if is_snow_layer(layer.block) {
        if temp > 2.0 {
            let next = if layer.block == SNOW_LAYER_1 {
                AIR
            } else {
                layer.block - 1
            };
            return write(ctx, layer, next);
        }
        return temp <= 0.0
            && can_accumulate
            && layer.block < SNOW_LAYER_4
            && sky(ctx, dim, above)
            && write(ctx, layer, layer.block + 1);
    }
    layer.block == AIR
        && can_accumulate
        && temp <= 0.0
        && ctx.read().highest_non_air(dim, pos.x(), pos.z()) == Some(pos.y())
        && write(ctx, layer, SNOW_LAYER_1)
}

fn settle_grass(
    ctx: &mut TickContext<'_>,
    env: &EnvironmentState,
    dim: Dimension,
    old: BlockObservation,
    above: BlockPos,
) -> (bool, usize) {
    let pos = old.pos;
    let height = dim.facts().height();
    let above_outside_storage = !height.contains(above.y());
    let above_block = if above_outside_storage {
        Some(AIR)
    } else {
        ctx.read().block(dim, above)
    };
    if above_block.is_some_and(|b| !world::grass_survives_under(b)) {
        return (true, usize::from(write(ctx, old, DIRT)));
    }
    let mut applied = 0usize;
    if above_block.is_some() && (above_outside_storage || sky(ctx, dim, above)) {
        for attempt in 0..4u64 {
            let h = roll(
                env.seed,
                env.next_tick,
                dim,
                pos,
                GRASS_SPREAD_SALT ^ attempt,
            );
            let (Some(tx), Some(ty), Some(tz)) = (
                pos.x().checked_add((h % 3) as i32 - 1),
                pos.y().checked_add(((h >> 8) % 5) as i32 - 3),
                pos.z().checked_add(((h >> 16) % 3) as i32 - 1),
            ) else {
                continue;
            };
            if !height.contains_logical(ty) {
                continue;
            }
            let Some(target_obs) = ctx.read().observation(dim, BlockPos::new(tx, ty, tz)) else {
                continue;
            };
            if target_obs.block != DIRT {
                continue;
            }
            let target_above = if !height.contains(ty + 1) {
                Some(AIR)
            } else {
                ctx.read().block(dim, BlockPos::new(tx, ty + 1, tz))
            };
            if target_above.is_some_and(|b| world::grass_survives_under(b) && !world::is_water(b))
                && write(ctx, target_obs, GRASS)
            {
                applied += 1;
            }
        }
    }
    (false, applied)
}

fn settle(
    ctx: &mut TickContext<'_>,
    env: &EnvironmentState,
    clear_base: f64,
    dim: Dimension,
    pos: BlockPos,
) -> usize {
    let Some(old) = ctx.read().observation(dim, pos) else {
        return 0;
    };
    let block = old.block;
    let below = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
    let above = BlockPos::new(pos.x(), pos.y() + 1, pos.z());
    let (seed, tick) = (env.seed, env.next_tick);
    if let Some(family @ (_, mature)) = crop_family(block) {
        if block == mature || !sky(ctx, dim, pos) {
            return 0;
        }
        let bound = (25.0 / crop_growth_speed(&ctx.read(), dim, pos, family)) as u64 + 1;
        return usize::from(
            roll(seed, tick, dim, pos, CROP_GROWTH_SALT).is_multiple_of(bound)
                && write(ctx, old, block + 1),
        );
    }
    if farmland::is_farmland(block) {
        let height = dim.facts().height();
        let raining = dim.facts().allows_precipitation()
            && matches!(env.weather, Weather::Rain | Weather::Thunder);
        let (sky_exposed, temp_c) = if raining {
            let (biome, precip) = biome_and_precip(ctx, dim, pos, above);
            (
                precip != world::BiomePrecipitation::None
                    && (!height.contains(above.y()) || sky(ctx, dim, above)),
                climate_at_base(
                    clear_base,
                    env.weather,
                    f64::from(above.y().min(height.logical_cap_y() - 1)),
                    biome,
                    dim,
                ),
            )
        } else {
            (false, 0.0)
        };
        return usize::from(farmland::settle_farmland_random_tick(
            ctx,
            env,
            dim,
            old,
            above,
            sky_exposed,
            temp_c,
        ));
    }
    if block == SAPLING {
        if pos.y() > 311
            || !ctx
                .read()
                .block(dim, below)
                .is_some_and(world::supports_sapling)
            || !sky(ctx, dim, pos)
            || !roll(seed, tick, dim, pos, SAPLING_GROWTH_SALT).is_multiple_of(7)
        {
            return 0;
        }
        let Some(writes) = try_build_oak_tree_writes(&ctx.read(), dim, pos, seed) else {
            return 0;
        };
        return usize::from(
            ctx.transaction()
                .try_system(SystemRule::RandomBlock, writes)
                .is_ok(),
        );
    }
    match leaves::settle_leaf_decay(ctx, env, dim, old) {
        leaves::LeafDecay::Decayed => return 1,
        leaves::LeafDecay::Deferred => return 0,
        leaves::LeafDecay::NotDecaying => {}
    }
    let mut applied = 0usize;
    if block == GRASS {
        let (decayed, grass_applied) = settle_grass(ctx, env, dim, old, above);
        applied += grass_applied;
        if decayed {
            return applied;
        }
    }
    if settle_snow(ctx, env, clear_base, dim, pos, block, above) {
        applied += 1;
    }
    applied
}

/// No-op batch phase hook; `advance` performs random block sampling over active chunks.
pub fn run(_ctx: &mut TickContext<'_>, _call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    Ok(PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    })
}

/// Samples active sections of each unique Ready key in sorted section order.
/// All key spans are checked before mutation so an extreme coordinate cannot leave a prefix.
pub fn advance(ctx: &mut TickContext<'_>, active: &[ChunkKey]) -> Result<PhaseReport, ServerError> {
    let env = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::InvalidInput {
            field: "environment",
        })?;
    for key in active {
        for coordinate in [key.pos.x(), key.pos.z()] {
            let base = i64::from(coordinate) * 16;
            if base < i64::from(i32::MIN) || base + 15 > i64::from(i32::MAX) {
                return Err(ServerError::InvalidInput { field: "chunk_key" });
            }
        }
    }
    let attempts = env.tunables.random_attempts();
    if attempts > 64 {
        return Err(ServerError::InvalidInput {
            field: "random_attempts",
        });
    }
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    if active.is_empty() || attempts == 0 {
        return Ok(report);
    }
    let keys: Cow<'_, [ChunkKey]> = if active.windows(2).all(|pair| pair[0] < pair[1]) {
        Cow::Borrowed(active)
    } else {
        let mut owned = active.to_vec();
        owned.sort_unstable();
        owned.dedup();
        Cow::Owned(owned)
    };
    let weather_precip = matches!(env.weather, Weather::Rain | Weather::Thunder);
    let clear_base = clear_climate_base(&env);
    let wet_base = clear_base + if weather_precip { -4.0 } else { 0.0 };
    for &key in keys.as_ref() {
        let facts = key.dimension.facts();
        let height = facts.height();
        let min_y = height.min_y();
        let logical_cap_y = height.logical_cap_y();
        let snow_precip_active = facts.allows_precipitation() && weather_precip;
        let Some(mut mask) =
            ctx.read()
                .random_tick_section_mask(key, snow_precip_active, |section, min_offset| {
                    let max_above_y = (min_y + (section as i32) * 16 + 16).min(logical_cap_y - 1);
                    let lapse = if max_above_y > 64 {
                        -1.25 * f64::from(max_above_y - 64)
                    } else {
                        0.0
                    };
                    ((wet_base + lapse + f64::from(min_offset)).clamp(-40.0, 45.0) as f32) <= 0.0
                })
        else {
            continue;
        };
        let (base_x, base_z) = (key.pos.x() * 16, key.pos.z() * 16);
        while mask != 0 {
            let section = mask.trailing_zeros() as u8;
            mask &= mask - 1;
            let section_hash = section_sample_hash(env.seed, env.next_tick, key, section);
            let base_y = min_y + i32::from(section) * 16;
            for attempt in 0..attempts {
                let cell = sample_cell_at(section_hash, attempt);
                let pos = BlockPos::new(
                    base_x + i32::from(cell & 15),
                    base_y + i32::from(cell >> 8),
                    base_z + i32::from((cell >> 4) & 15),
                );
                if !height.contains_logical(pos.y()) {
                    continue;
                }
                report.examined += 1;
                report.applied += settle(ctx, &env, clear_base, key.dimension, pos);
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
