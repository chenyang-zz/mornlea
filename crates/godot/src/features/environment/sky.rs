use std::f32::consts::TAU;

use domain::{Season, Weather};

pub(crate) const DAY_TICKS: u64 = 24_000;
pub(crate) const MIN_DAYLIGHT: f32 = 0.08;
pub(crate) const MAX_DAYLIGHT: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SkyAtmosphere {
    pub(crate) display_time: u16,
    pub(crate) sun_angle: f32,
    pub(crate) daylight: f32,
    pub(crate) sky_color: [f32; 3],
    pub(crate) fog_color: [f32; 3],
    pub(crate) fog_density: f32,
    pub(crate) ambient_color: [f32; 3],
    pub(crate) ambient_energy: f32,
}

impl Default for SkyAtmosphere {
    fn default() -> Self {
        compute_atmosphere(6_000, Weather::Clear, Season::Spring, 0.0)
    }
}

/// Computes display time in `[0, 24000)` without overflowing `u64::MAX`.
pub(crate) fn display_time_ticks(world_time_ticks: u64, day_phase_offset: u16) -> u16 {
    let base = world_time_ticks % DAY_TICKS;
    let offset = u64::from(day_phase_offset) % DAY_TICKS;
    ((base + offset) % DAY_TICKS) as u16
}

/// Computes sky, fog, sun angle, ambient energy, and shader daylight for one world state.
pub(crate) fn compute_atmosphere(
    display_time: u16,
    weather: Weather,
    season: Season,
    thunder_flash: f32,
) -> SkyAtmosphere {
    let wrapped = display_time % (DAY_TICKS as u16);
    let sun_angle = (f32::from(wrapped) / (DAY_TICKS as f32)) * TAU;
    // Tick 0 is sunrise (sin = 0), 6000 is solar noon (sin = 1), 12000 is dusk (sin = 0),
    // and 18000 is midnight (sin = -1).
    let sun_elevation = sun_angle.sin();
    let flash = if thunder_flash.is_finite() {
        thunder_flash.clamp(0.0, 1.0)
    } else {
        0.0
    };

    // Smooth day curve: 0.0 at midnight (-0.28 and below), 1.0 above elevation +0.35.
    let day_factor = smoothstep(-0.28, 0.35, sun_elevation);
    let weather_light = match weather {
        Weather::Clear => 1.0,
        Weather::Rain => 0.72,
        Weather::Thunder => 0.52,
    };
    let raw_daylight = MIN_DAYLIGHT + (MAX_DAYLIGHT - MIN_DAYLIGHT) * day_factor * weather_light;
    let flash_light = if weather == Weather::Thunder {
        flash * 0.38
    } else {
        0.0
    };
    let daylight = (raw_daylight + flash_light).clamp(MIN_DAYLIGHT, MAX_DAYLIGHT);

    // Warm horizon glow around sunrise and sunset, damped by overcast weather.
    let twilight_band = (1.0 - (sun_elevation.abs() / 0.36).min(1.0)).powi(2);
    let twilight = twilight_band
        * match weather {
            Weather::Clear => 1.0,
            Weather::Rain => 0.35,
            Weather::Thunder => 0.12,
        };

    let day_sky = [0.46, 0.71, 0.96];
    let night_sky = [0.03, 0.05, 0.12];
    let twilight_sky = [0.86, 0.48, 0.32];

    let mut sky_color = lerp_rgb(night_sky, day_sky, day_factor);
    sky_color = lerp_rgb(sky_color, twilight_sky, twilight * 0.65);

    let season_tint = season_sky_tint(season);
    sky_color = mul_rgb(sky_color, season_tint);

    let (overcast_mix, overcast_base) = match weather {
        Weather::Clear => (0.0, [0.0; 3]),
        Weather::Rain => (0.50, [0.32, 0.37, 0.44]),
        Weather::Thunder => (0.74, [0.16, 0.19, 0.25]),
    };
    if overcast_mix > 0.0 {
        let overcast = scale_rgb(overcast_base, 0.25 + 0.75 * day_factor);
        sky_color = lerp_rgb(sky_color, overcast, overcast_mix);
    }

    let day_fog = [0.68, 0.82, 0.96];
    let night_fog = [0.05, 0.07, 0.15];
    let twilight_fog = [0.92, 0.58, 0.40];
    let mut fog_color = lerp_rgb(night_fog, day_fog, day_factor);
    fog_color = lerp_rgb(fog_color, twilight_fog, twilight * 0.72);
    fog_color = mul_rgb(fog_color, season_tint);
    if overcast_mix > 0.0 {
        let overcast_fog = scale_rgb(overcast_base, 0.30 + 0.70 * day_factor);
        fog_color = lerp_rgb(fog_color, overcast_fog, overcast_mix * 0.92);
    }

    if weather == Weather::Thunder && flash > 0.0 {
        let lightning = [0.88, 0.93, 1.0];
        sky_color = lerp_rgb(sky_color, lightning, flash * 0.65);
        fog_color = lerp_rgb(fog_color, lightning, flash * 0.45);
    }

    let base_density = match weather {
        Weather::Clear => 0.0024,
        Weather::Rain => 0.0085,
        Weather::Thunder => 0.0135,
    };
    let season_fog_scale = match season {
        Season::Winter => 1.15,
        Season::Autumn => 1.06,
        Season::Spring | Season::Summer => 1.0,
    };
    let fog_density = base_density * season_fog_scale;

    let ambient_color = clamp_rgb(lerp_rgb([0.22, 0.28, 0.45], [0.96, 0.97, 1.0], day_factor));
    let ambient_energy = (0.14
        + 0.80 * ((daylight - MIN_DAYLIGHT) / (MAX_DAYLIGHT - MIN_DAYLIGHT)))
        .clamp(0.12, 0.95);

    SkyAtmosphere {
        display_time: wrapped,
        sun_angle,
        daylight,
        sky_color: clamp_rgb(sky_color),
        fog_color: clamp_rgb(fog_color),
        fog_density,
        ambient_color,
        ambient_energy,
    }
}

fn season_sky_tint(season: Season) -> [f32; 3] {
    match season {
        Season::Spring => [1.00, 1.02, 1.00],
        Season::Summer => [1.04, 1.01, 0.94],
        Season::Autumn => [1.06, 0.96, 0.88],
        Season::Winter => [0.92, 0.98, 1.08],
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn mul_rgb(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

fn scale_rgb(a: [f32; 3], factor: f32) -> [f32; 3] {
    [a[0] * factor, a[1] * factor, a[2] * factor]
}

fn clamp_rgb(c: [f32; 3]) -> [f32; 3] {
    [
        c[0].clamp(0.0, 1.0),
        c[1].clamp(0.0, 1.0),
        c[2].clamp(0.0, 1.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_time_wraps_modulo_day_without_u64_overflow() {
        assert_eq!(display_time_ticks(0, 0), 0);
        assert_eq!(display_time_ticks(23_999, 1), 0);
        assert_eq!(display_time_ticks(24_000, 6_000), 6_000);
        assert_eq!(display_time_ticks(u64::MAX, 0), 15_615);
        assert_eq!(display_time_ticks(u64::MAX, 23_999), 15_614);
    }

    #[test]
    fn day_night_curve_reaches_peak_at_noon_and_floor_at_midnight() {
        let noon = compute_atmosphere(6_000, Weather::Clear, Season::Spring, 0.0);
        let dawn = compute_atmosphere(0, Weather::Clear, Season::Spring, 0.0);
        let dusk = compute_atmosphere(12_000, Weather::Clear, Season::Spring, 0.0);
        let midnight = compute_atmosphere(18_000, Weather::Clear, Season::Spring, 0.0);

        assert!((noon.daylight - MAX_DAYLIGHT).abs() < 1e-4);
        assert!((midnight.daylight - MIN_DAYLIGHT).abs() < 1e-4);
        assert!(dawn.daylight > midnight.daylight && dawn.daylight < noon.daylight);
        assert!((dawn.daylight - dusk.daylight).abs() < 1e-4);
        assert!(noon.sky_color[2] > midnight.sky_color[2] + 0.5);
        assert!(dawn.sky_color[0] > dawn.sky_color[2]);
    }

    #[test]
    fn weather_and_season_modulate_sky_fog_and_daylight() {
        let clear = compute_atmosphere(6_000, Weather::Clear, Season::Spring, 0.0);
        let rain = compute_atmosphere(6_000, Weather::Rain, Season::Spring, 0.0);
        let thunder = compute_atmosphere(6_000, Weather::Thunder, Season::Spring, 0.0);
        let flash = compute_atmosphere(6_000, Weather::Thunder, Season::Spring, 1.0);

        assert!(rain.daylight < clear.daylight);
        assert!(thunder.daylight < rain.daylight);
        assert!(thunder.daylight >= MIN_DAYLIGHT);
        assert!(rain.fog_density > clear.fog_density);
        assert!(thunder.fog_density > rain.fog_density);
        assert!(flash.sky_color[0] > thunder.sky_color[0]);
        assert!(flash.daylight > thunder.daylight);

        let autumn = compute_atmosphere(6_000, Weather::Clear, Season::Autumn, 0.0);
        let winter = compute_atmosphere(6_000, Weather::Clear, Season::Winter, 0.0);
        assert!(autumn.sky_color[0] > winter.sky_color[0]);
        assert!(winter.sky_color[2] > autumn.sky_color[2]);
        assert!(winter.fog_density > clear.fog_density);
    }
}
