use domain::{Dimension, Season, Weather, WorldState, WorldStateParts};

use crate::core::contracts::{
    EnvironmentState, PhaseReport, RuleCall, RuleEffect, RulePhase, ServerError,
};
use crate::core::state::TickContext;

const SEASON_LENGTH_TICKS: u64 = 72_000;
const YEAR_TICKS: u64 = 288_000;
const SEASON_PROGRESS_QUANTUM: u64 = 256;

const WEATHER_TICKS_PER_MINUTE: u64 = 1_200;
const WEATHER_CLEAR_MIN_TICKS: u64 = 10 * WEATHER_TICKS_PER_MINUTE;
const WEATHER_CLEAR_MAX_TICKS: u64 = 150 * WEATHER_TICKS_PER_MINUTE;
const WEATHER_RAIN_MIN_TICKS: u64 = 3 * WEATHER_TICKS_PER_MINUTE;
const WEATHER_RAIN_MAX_TICKS: u64 = 13 * WEATHER_TICKS_PER_MINUTE;
const WEATHER_RAIN_ONE_IN: u64 = 4;
const WEATHER_THUNDER_ONE_IN: u64 = 8;
const WEATHER_KIND_SALT: u64 = 0x8bad_f00d_51ab_0001;
const WEATHER_THUNDER_SALT: u64 = 0x8bad_f00d_51ab_0002;
const WEATHER_DURATION_SALT: u64 = 0x8bad_f00d_51ab_0003;

/// The environment phase: one batch update of time, weather, and season.
///
/// Refusal policy: a call whose shape does not name this batch phase (wrong
/// `RulePhase`, or any actor, command, or internal payload) is rejected with
/// a zero-count [`PhaseReport`] and no effect — the seam's no-effect rule.
/// A missing tick-start snapshot is a reducer sequencing bug and returns
/// [`ServerError::Internal`] with nothing staged.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::EnvironmentEnd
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
    let baseline = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "environment snapshot",
        })?;
    let completed_tick = baseline.next_tick.saturating_add(1);
    let world_time = baseline.world_time.saturating_add(1);
    let (weather, weather_remaining) = advance_weather(
        baseline.weather,
        baseline.weather_remaining,
        baseline.seed,
        completed_tick,
    );
    let advanced = EnvironmentState {
        seed: baseline.seed,
        next_tick: completed_tick,
        world_time,
        day_phase_offset: baseline.day_phase_offset,
        season_offset: baseline.season_offset,
        weather,
        weather_remaining,
        difficulty: baseline.difficulty,
        tunables: baseline.tunables,
    };
    let temperature = ctx
        .read()
        .world()
        .map(|world| world.temperature())
        .unwrap_or(0);
    let published = WorldState::try_new(WorldStateParts {
        day_phase_offset: advanced.day_phase_offset,
        world_time_ticks: world_time,
        weather: advanced.weather,
        season: season_at(world_time, advanced.season_offset),
        season_progress: season_progress_at(world_time, advanced.season_offset),
        temperature,
    })
    .map_err(|_| ServerError::InvalidInput {
        field: "day_phase_offset",
    })?;
    ctx.stage(RuleEffect::Environment(advanced))
        .map_err(|_| ServerError::Internal {
            invariant: "environment staging",
        })?;
    ctx.stage(RuleEffect::World(published))
        .map_err(|_| ServerError::Internal {
            invariant: "environment publication staging",
        })?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}

fn advance_weather(
    kind: Weather,
    remaining: u32,
    seed: i64,
    completed_tick: u64,
) -> (Weather, u32) {
    if remaining > 1 {
        return (kind, remaining - 1);
    }
    if remaining == 1 {
        return roll_weather_segment(seed, completed_tick);
    }
    let restored = roll_weather_duration(seed, 0, kind);
    (kind, restored - 1)
}

fn roll_weather_segment(seed: i64, completed_tick: u64) -> (Weather, u32) {
    let mut kind = Weather::Clear;
    if weather_hash(seed, completed_tick, WEATHER_KIND_SALT).is_multiple_of(WEATHER_RAIN_ONE_IN) {
        kind = Weather::Rain;
        if weather_hash(seed, completed_tick, WEATHER_THUNDER_SALT)
            .is_multiple_of(WEATHER_THUNDER_ONE_IN)
        {
            kind = Weather::Thunder;
        }
    }
    (kind, roll_weather_duration(seed, completed_tick, kind))
}

fn roll_weather_duration(seed: i64, completed_tick: u64, kind: Weather) -> u32 {
    let (min, max) = if kind == Weather::Clear {
        (WEATHER_CLEAR_MIN_TICKS, WEATHER_CLEAR_MAX_TICKS)
    } else {
        (WEATHER_RAIN_MIN_TICKS, WEATHER_RAIN_MAX_TICKS)
    };
    let span = max - min + 1;
    (min + weather_hash(seed, completed_tick, WEATHER_DURATION_SALT) % span) as u32
}

fn weather_hash(seed: i64, completed_tick: u64, salt: u64) -> u64 {
    splitmix64(splitmix64(
        splitmix64((seed as u64) ^ salt) ^ completed_tick,
    ))
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

pub(crate) fn year_index(world_time: u64, season_offset: u32) -> u64 {
    (world_time % YEAR_TICKS + u64::from(season_offset) % YEAR_TICKS) % YEAR_TICKS
}

pub(crate) fn year_phase_at(world_time: u64, season_offset: u32) -> f64 {
    year_index(world_time, season_offset) as f64 / YEAR_TICKS as f64
}

pub(crate) fn season_at(world_time: u64, season_offset: u32) -> Season {
    match year_index(world_time, season_offset) / SEASON_LENGTH_TICKS {
        0 => Season::Spring,
        1 => Season::Summer,
        2 => Season::Autumn,
        _ => Season::Winter,
    }
}

pub(crate) fn season_progress_at(world_time: u64, season_offset: u32) -> u8 {
    let in_season = year_index(world_time, season_offset) % SEASON_LENGTH_TICKS;
    (in_season * SEASON_PROGRESS_QUANTUM / SEASON_LENGTH_TICKS) as u8
}

pub(crate) use domain::{day_arc_ticks, effective_day_phase};

pub(crate) fn effective_day_phase_at(world_time: u64, offset: u16, season_offset: u32) -> u16 {
    effective_day_phase(
        world_time,
        offset,
        day_arc_ticks(year_phase_at(world_time, season_offset)),
    )
}

pub(crate) fn clear_climate_base(environment: &EnvironmentState) -> f64 {
    let phase = year_phase_at(environment.world_time, environment.season_offset);
    let angle = 2.0 * std::f64::consts::PI * phase;
    let effective = effective_day_phase_at(
        environment.world_time,
        environment.day_phase_offset,
        environment.season_offset,
    );
    11.0 + 19.0 * angle.sin()
        + 5.0 * (2.0 * std::f64::consts::PI * (f64::from(effective) - 6_000.0) / 24_000.0).sin()
}

pub(crate) fn climate_at_base(
    clear_base: f64,
    weather: Weather,
    y: f64,
    biome: Option<domain::BiomeId>,
    dimension: Dimension,
) -> f32 {
    let precip_y = y.floor().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    let has_precip = dimension.facts().allows_precipitation()
        && biome.map_or(true, |b| {
            world::biome_precipitation_at(b, precip_y) != world::BiomePrecipitation::None
        });
    let precipitation = if weather == Weather::Clear || !has_precip {
        0.0
    } else {
        -4.0
    };
    let lapse = if y > 64.0 { -1.25 * (y - 64.0) } else { 0.0 };
    let biome_offset = f64::from(biome.map_or(0, world::biome_temperature_offset_c));
    (clear_base + precipitation + lapse + biome_offset).clamp(-40.0, 45.0) as f32
}

pub(crate) fn ambient_temperature_in_biome(
    environment: &EnvironmentState,
    dimension: Dimension,
    y: f32,
    biome: Option<domain::BiomeId>,
) -> i8 {
    climate_at_base(
        clear_climate_base(environment),
        environment.weather,
        f64::from(y),
        biome,
        dimension,
    )
    .round() as i8
}

#[cfg(test)]
pub(crate) fn ambient_temperature(
    environment: &EnvironmentState,
    dimension: Dimension,
    y: f32,
) -> i8 {
    ambient_temperature_in_biome(environment, dimension, y, None)
}

#[cfg(test)]
mod day_arc_tests;
#[cfg(test)]
mod season_tests;
#[cfg(test)]
mod year_phase_tests;
