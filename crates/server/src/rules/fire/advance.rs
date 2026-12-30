use domain::blocks::{AIR, BlockId, BlockState, SOUL_FIRE, STONE, block_id, state_of};
use domain::{BlockPos, Dimension, DimensionHeight, Weather};
use world::{SupportFace, SupportType};

use super::schedule::{FireSchedule, fire_tick_delay};
use crate::core::contracts::{
    BlockObservation, BlockWrite, ChunkKey, EnvironmentState, PhaseReport, ServerError, SystemRule,
};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::random_blocks::roll;

const FIRE_RAIN_SALT: u64 = 0x4649_5245_5241_494e;
const FIRE_AGE_SALT: u64 = 0x4649_5245_4147_4550;
const FIRE_AGE15_SALT: u64 = 0x4649_5245_4147_3135;
const FIRE_BURN_SALT: u64 = 0x4649_5245_4255_524e;
const FIRE_BURN_REPLACE_SALT: u64 = 0x4649_5245_5245_504c;
const FIRE_SPREAD_SALT: u64 = 0x4649_5245_5350_5244;

const BURN_FACES: [(SupportFace, u64); 6] = [
    (SupportFace::East, 300),
    (SupportFace::West, 300),
    (SupportFace::Down, 250),
    (SupportFace::Up, 250),
    (SupportFace::North, 300),
    (SupportFace::South, 300),
];

const HORIZONTAL_OFFSETS: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

fn offset_in_range(
    pos: BlockPos,
    dx: i32,
    dy: i32,
    dz: i32,
    in_y: impl FnOnce(i32) -> bool,
) -> Option<BlockPos> {
    let x = pos.x().checked_add(dx)?;
    let y = pos.y().checked_add(dy)?;
    let z = pos.z().checked_add(dz)?;
    in_y(y).then(|| BlockPos::new(x, y, z))
}

fn offset_logical(
    pos: BlockPos,
    dx: i32,
    dy: i32,
    dz: i32,
    height: DimensionHeight,
) -> Option<BlockPos> {
    offset_in_range(pos, dx, dy, dz, |y| height.contains_logical(y))
}

fn offset_storage(
    pos: BlockPos,
    dx: i32,
    dy: i32,
    dz: i32,
    height: DimensionHeight,
) -> Option<BlockPos> {
    offset_in_range(pos, dx, dy, dz, |y| height.contains(y))
}

fn sample_below_checked(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    height: DimensionHeight,
) -> Option<u16> {
    let Some(below_y) = pos.y().checked_sub(1) else {
        return Some(AIR);
    };
    if below_y < height.min_y() {
        return Some(AIR);
    }
    view.block(dim, BlockPos::new(pos.x(), below_y, pos.z()))
}

fn sample_neighbors_for_survival(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    height: DimensionHeight,
) -> [u16; 6] {
    let mut neighbors = [AIR; 6];
    for (slot, face) in neighbors.iter_mut().zip(SupportFace::ALL) {
        let (dx, dy, dz) = face.offset();
        *slot = offset_storage(pos, dx, dy, dz, height)
            .map_or(AIR, |n| view.block(dim, n).unwrap_or(STONE));
    }
    neighbors
}

fn sample_below_and_neighbors(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    height: DimensionHeight,
) -> (u16, [u16; 6]) {
    let neighbors = sample_neighbors_for_survival(view, dim, pos, height);
    (neighbors[0], neighbors)
}

fn is_raining_at(view: &AuthorityReadView<'_>, dim: Dimension, pos: BlockPos) -> bool {
    if !dim.facts().skylight().has_skylight() {
        return false;
    }
    if !view
        .highest_non_air(dim, pos.x(), pos.z())
        .is_none_or(|top| top <= pos.y())
    {
        return false;
    }
    let clamped_y = pos.y().clamp(domain::MIN_Y, domain::MAX_Y - 1);
    view.biome(dim, pos)
        .map_or(world::BiomePrecipitation::Rain, |biome| {
            world::biome_precipitation_at(biome, clamped_y)
        })
        == world::BiomePrecipitation::Rain
}

fn fire_near_rain(view: &AuthorityReadView<'_>, dim: Dimension, pos: BlockPos) -> bool {
    if is_raining_at(view, dim, pos) {
        return true;
    }
    HORIZONTAL_OFFSETS.iter().any(|&(dx, dz)| {
        let (Some(x), Some(z)) = (pos.x().checked_add(dx), pos.z().checked_add(dz)) else {
            return false;
        };
        is_raining_at(view, dim, BlockPos::new(x, pos.y(), z))
    })
}

fn max_ignite_odds(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
    height: DimensionHeight,
) -> u16 {
    let mut max_odds = 0u16;
    for face in SupportFace::ALL {
        let (dx, dy, dz) = face.offset();
        let Some(neighbor) = offset_storage(pos, dx, dy, dz, height) else {
            continue;
        };
        let Some(block) = view.block(dim, neighbor) else {
            continue;
        };
        max_odds = max_odds.max(world::flammability(block).ignite_odds);
    }
    max_odds
}

fn write_fire(ctx: &mut TickContext<'_>, observed: BlockObservation, replacement: u16) -> bool {
    let Ok(write) = BlockWrite::try_new(observed, replacement) else {
        return false;
    };
    ctx.transaction()
        .try_system(SystemRule::Fire, vec![write])
        .is_ok()
}

fn extinguish_self(
    ctx: &mut TickContext<'_>,
    schedule: &mut FireSchedule,
    dim: Dimension,
    pos: BlockPos,
    report: &mut PhaseReport,
) {
    if let Some(cur_obs) = ctx.read().observation(dim, pos)
        && write_fire(ctx, cur_obs, AIR)
    {
        report.applied += 1;
    }
    schedule.cancel(dim, pos);
}

struct FireStepCell<'a> {
    env: &'a EnvironmentState,
    tick: u64,
    dim: Dimension,
    pos: BlockPos,
    height: DimensionHeight,
    age: u8,
    raining: bool,
    increased_burnout: bool,
}

fn check_burn_out(
    ctx: &mut TickContext<'_>,
    schedule: &mut FireSchedule,
    cell: &FireStepCell<'_>,
    report: &mut PhaseReport,
) -> Result<(), ServerError> {
    let extra = if cell.increased_burnout { 50u64 } else { 0u64 };
    for (face_idx, (face, base_chance)) in BURN_FACES.into_iter().enumerate() {
        let chance = base_chance - extra;
        let (dx, dy, dz) = face.offset();
        let Some(target) = offset_logical(cell.pos, dx, dy, dz, cell.height) else {
            continue;
        };
        let Some(target_obs) = ctx.read().observation(cell.dim, target) else {
            continue;
        };
        let burn_odds = u64::from(world::flammability(target_obs.block).burn_odds);
        if burn_odds == 0 {
            continue;
        }
        let roll_burn = roll(
            cell.env.seed,
            cell.tick,
            cell.dim,
            cell.pos,
            FIRE_BURN_SALT ^ (face_idx as u64),
        );
        if (roll_burn % chance) >= burn_odds {
            continue;
        }
        let burned_tnt = block_id(target_obs.block) == Some(BlockId::Tnt);
        let roll_replace = roll(
            cell.env.seed,
            cell.tick,
            cell.dim,
            cell.pos,
            FIRE_BURN_REPLACE_SALT ^ (face_idx as u64),
        );
        let can_replace_with_fire = (roll_replace % u64::from(cell.age + 10)) < 5
            && !(cell.raining && is_raining_at(&ctx.read(), cell.dim, target));
        let mut burned = false;
        if can_replace_with_fire {
            let spread_age = (cell.age + (((roll_replace >> 16) % 5) as u8 / 4)).min(15);
            let (t_below, t_neighbors) =
                sample_below_and_neighbors(&ctx.read(), cell.dim, target, cell.height);
            let next = world::resolve_fire_block_with_age(t_below, t_neighbors, spread_age)
                .unwrap_or_else(|| BlockState::fire(spread_age).expect("valid fire age").id());
            if write_fire(ctx, target_obs, next) {
                report.applied += 1;
                burned = true;
                if block_id(next) == Some(BlockId::Fire) {
                    let delay = fire_tick_delay(cell.env.seed, cell.tick, cell.dim, target);
                    let _ = schedule.enqueue_if_absent(
                        cell.dim,
                        target,
                        cell.tick.saturating_add(delay),
                    );
                }
            }
        } else if write_fire(ctx, target_obs, AIR) {
            report.applied += 1;
            burned = true;
        }
        if burned && burned_tnt {
            let _ = crate::rules::explosions::prime_tnt(ctx, cell.dim, target, false, None)?;
        }
    }
    Ok(())
}

fn spread_fire(
    ctx: &mut TickContext<'_>,
    schedule: &mut FireSchedule,
    cell: &FireStepCell<'_>,
    report: &mut PhaseReport,
) {
    let difficulty = i32::from(cell.env.difficulty);
    for xx in -1..=1 {
        for zz in -1..=1 {
            for yy in -1..=4 {
                if xx == 0 && yy == 0 && zz == 0 {
                    continue;
                }
                let rate = 100u64 + if yy > 1 { ((yy - 1) as u64) * 100 } else { 0 };
                let Some(test) = offset_logical(cell.pos, xx, yy, zz, cell.height) else {
                    continue;
                };
                let Some(test_obs) = ctx.read().observation(cell.dim, test) else {
                    continue;
                };
                if test_obs.block != AIR {
                    continue;
                }
                let ignite = max_ignite_odds(&ctx.read(), cell.dim, test, cell.height);
                if ignite == 0 {
                    continue;
                }
                let mut odds =
                    (i32::from(ignite) + 40 + difficulty * 7) / (i32::from(cell.age) + 30);
                if cell.increased_burnout {
                    odds /= 2;
                }
                if odds <= 0 {
                    continue;
                }
                let tag = ((xx + 1) as u64) | (((zz + 1) as u64) << 4) | (((yy + 1) as u64) << 8);
                let roll_spread = roll(
                    cell.env.seed,
                    cell.tick,
                    cell.dim,
                    cell.pos,
                    FIRE_SPREAD_SALT ^ tag,
                );
                if ((roll_spread % rate) as i32) > odds
                    || (cell.raining && fire_near_rain(&ctx.read(), cell.dim, test))
                {
                    continue;
                }
                let spread_age = (cell.age + (((roll_spread >> 16) % 5) as u8 / 4)).min(15);
                let (test_below, test_neighbors) =
                    sample_below_and_neighbors(&ctx.read(), cell.dim, test, cell.height);
                if let Some(next) =
                    world::resolve_fire_block_with_age(test_below, test_neighbors, spread_age)
                    && write_fire(ctx, test_obs, next)
                {
                    report.applied += 1;
                    if block_id(next) == Some(BlockId::Fire) {
                        let delay = fire_tick_delay(cell.env.seed, cell.tick, cell.dim, test);
                        let _ = schedule.enqueue_if_absent(
                            cell.dim,
                            test,
                            cell.tick.saturating_add(delay),
                        );
                    }
                }
            }
        }
    }
}

pub fn advance(
    ctx: &mut TickContext<'_>,
    tick: u64,
    schedule: &mut FireSchedule,
    active_keys: &[ChunkKey],
) -> Result<PhaseReport, ServerError> {
    let env = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::InvalidInput {
            field: "environment",
        })?;
    schedule.rescan_active_chunks(ctx, active_keys, tick, &[]);
    let due = schedule.pop_due(tick);
    if !due.is_empty() && schedule.has_deferred_work(ctx, active_keys) {
        // Admit deferred fires into slots freed by `pop_due` before ticking `due`
        // so permanent infiniburn fires cannot monopolize schedule capacity.
        schedule.rescan_active_chunks(ctx, active_keys, tick, &due);
    }
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    for (dim, pos) in due {
        report.examined += 1;
        let Some(obs) = ctx.read().observation(dim, pos) else {
            continue;
        };
        if block_id(obs.block) != Some(BlockId::Fire) {
            continue;
        }
        let height = dim.facts().height();
        let (below, neighbors) = {
            let view = ctx.read();
            let Some(below) = sample_below_checked(&view, dim, pos, height) else {
                continue;
            };
            let neighbors = sample_neighbors_for_survival(&view, dim, pos, height);
            (below, neighbors)
        };
        if world::is_soul_fire_base(below) {
            if write_fire(ctx, obs, SOUL_FIRE) {
                report.applied += 1;
            }
            schedule.cancel(dim, pos);
            continue;
        }
        if !world::supports_fire(below, neighbors) {
            if write_fire(ctx, obs, AIR) {
                report.applied += 1;
            }
            schedule.cancel(dim, pos);
            continue;
        }
        let next_delay = fire_tick_delay(env.seed, tick, dim, pos);
        let _ = schedule.enqueue(dim, pos, tick.saturating_add(next_delay));

        let age = state_of(obs.block).and_then(BlockState::age).unwrap_or(0);
        let infini = world::is_infiniburn_base(dim, below);
        let raining = dim.facts().allows_precipitation()
            && matches!(env.weather, Weather::Rain | Weather::Thunder);
        if !infini && raining && fire_near_rain(&ctx.read(), dim, pos) {
            let roll_rain = roll(env.seed, tick, dim, pos, FIRE_RAIN_SALT);
            let f = ((roll_rain >> 40) as f32) / ((1u32 << 24) as f32);
            if f < 0.2 + f32::from(age) * 0.03 {
                if write_fire(ctx, obs, AIR) {
                    report.applied += 1;
                }
                schedule.cancel(dim, pos);
                continue;
            }
        }

        let roll_age = roll(env.seed, tick, dim, pos, FIRE_AGE_SALT);
        let new_age = (age + ((roll_age % 3) as u8 / 2)).min(15);
        if new_age != age {
            let aged = BlockState::fire(new_age).expect("valid fire age").id();
            if write_fire(ctx, obs, aged) {
                report.applied += 1;
            }
        }

        if !infini {
            if !world::has_flammable_neighbor(neighbors) {
                if !world::is_face_sturdy(below, SupportFace::Up, SupportType::Full) || new_age > 3
                {
                    extinguish_self(ctx, schedule, dim, pos, &mut report);
                }
                continue;
            }
            let roll_age15 = roll(env.seed, tick, dim, pos, FIRE_AGE15_SALT);
            if new_age == 15
                && roll_age15.is_multiple_of(4)
                && !world::flammability(below).is_flammable()
            {
                extinguish_self(ctx, schedule, dim, pos, &mut report);
                continue;
            }
        }

        let increased_burnout = ctx
            .read()
            .biome(dim, pos)
            .is_some_and(world::is_increased_fire_burnout_biome);
        let cell = FireStepCell {
            env: &env,
            tick,
            dim,
            pos,
            height,
            age: new_age,
            raining,
            increased_burnout,
        };
        check_burn_out(ctx, schedule, &cell, &mut report)?;
        spread_fire(ctx, schedule, &cell, &mut report);
    }
    if !schedule.is_full() && schedule.has_deferred_work(ctx, active_keys) {
        schedule.rescan_active_chunks(ctx, active_keys, tick, &[]);
    }
    report.carried = schedule.deferred_chunk_count(ctx, active_keys);
    Ok(report)
}
