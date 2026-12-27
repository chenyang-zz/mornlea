use std::f64::consts::PI;

use crate::core::contracts::EnvironmentState;
use crate::rules::environment::{effective_day_phase_at, year_phase_at};
use domain::{Dimension, Weather};

pub(super) fn climate_base(env: &EnvironmentState, dim: Dimension) -> f64 {
    let year = year_phase_at(env.world_time, env.season_offset);
    let phase = effective_day_phase_at(env.world_time, env.day_phase_offset, env.season_offset);
    let precip = if dim.facts().allows_precipitation()
        && matches!(env.weather, Weather::Rain | Weather::Thunder)
    {
        -4.0
    } else {
        0.0
    };
    11.0 + 19.0 * (2.0 * PI * year).sin()
        + 5.0 * (2.0 * PI * (f64::from(phase) - 6000.0) / 24_000.0).sin()
        + precip
}

pub(super) fn climate_at_base(base: f64, y: i32) -> f32 {
    let lapse = if y > 64 {
        -1.25 * f64::from(y - 64)
    } else {
        0.0
    };
    (base + lapse).clamp(-40.0, 45.0) as f32
}

#[cfg(test)]
pub(crate) fn climate(env: &EnvironmentState, y: i32) -> f32 {
    climate_at_base(climate_base(env, Dimension::OVERWORLD), y)
}
