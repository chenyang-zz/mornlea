use super::*;

const SEASON_PINS: [(u64, u32, Season, u8); 17] = [
    (0, 0, Season::Spring, 0),
    (281, 0, Season::Spring, 0),
    (282, 0, Season::Spring, 1),
    (71_999, 0, Season::Spring, 255),
    (72_000, 0, Season::Summer, 0),
    (143_999, 0, Season::Summer, 255),
    (144_000, 0, Season::Autumn, 0),
    (216_000, 0, Season::Winter, 0),
    (287_999, 0, Season::Winter, 255),
    (288_000, 0, Season::Spring, 0),
    (0, 14_818, Season::Spring, 52),
    (88, 14_818, Season::Spring, 52),
    (89, 14_818, Season::Spring, 53),
    (0, 287_999, Season::Winter, 255),
    (1, 287_999, Season::Spring, 0),
    (u64::MAX, 0, Season::Summer, 140),
    (u64::MAX, u32::MAX, Season::Summer, 223),
];

#[test]
fn season_derivation_matches_go_pins() {
    for (world_time, offset, season, progress) in SEASON_PINS {
        assert_eq!(
            (
                season_at(world_time, offset),
                season_progress_at(world_time, offset)
            ),
            (season, progress),
            "world_time={world_time} season_offset={offset}"
        );
    }
}

#[test]
fn ambient_temperature_in_biome_applies_offsets_and_dry_rain_immunity() {
    let mut env = EnvironmentState {
        seed: 0,
        next_tick: 1,
        world_time: 6_000,
        day_phase_offset: 0,
        season_offset: 282_000,
        weather: Weather::Clear,
        weather_remaining: 1_000,
        difficulty: 0,
        tunables: crate::core::contracts::RuleTunables::source_defaults(),
    };
    assert_eq!(ambient_temperature(&env, Dimension::OVERWORLD, 64.0), 11);
    assert_eq!(
        ambient_temperature_in_biome(
            &env,
            Dimension::OVERWORLD,
            64.0,
            Some(domain::BiomeId::PLAINS)
        ),
        11
    );
    assert_eq!(
        ambient_temperature_in_biome(
            &env,
            Dimension::OVERWORLD,
            64.0,
            Some(domain::BiomeId::SNOWY_PLAINS)
        ),
        -7
    );
    assert_eq!(
        ambient_temperature_in_biome(
            &env,
            Dimension::OVERWORLD,
            64.0,
            Some(domain::BiomeId::DESERT)
        ),
        27
    );

    env.weather = Weather::Rain;
    assert_eq!(ambient_temperature(&env, Dimension::OVERWORLD, 64.0), 7);
    assert_eq!(
        ambient_temperature_in_biome(
            &env,
            Dimension::OVERWORLD,
            64.0,
            Some(domain::BiomeId::PLAINS)
        ),
        7
    );
    assert_eq!(
        ambient_temperature_in_biome(
            &env,
            Dimension::OVERWORLD,
            64.0,
            Some(domain::BiomeId::SNOWY_PLAINS)
        ),
        -11
    );
    assert_eq!(
        ambient_temperature_in_biome(
            &env,
            Dimension::OVERWORLD,
            64.0,
            Some(domain::BiomeId::DESERT)
        ),
        27
    );
    assert_eq!(
        ambient_temperature_in_biome(&env, Dimension::DEPTHS, 64.0, Some(domain::BiomeId::DEPTHS)),
        19
    );

    env.weather = Weather::Thunder;
    assert_eq!(
        ambient_temperature_in_biome(
            &env,
            Dimension::OVERWORLD,
            64.0,
            Some(domain::BiomeId::DESERT)
        ),
        27
    );
}
