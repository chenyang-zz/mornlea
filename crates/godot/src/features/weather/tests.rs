use domain::{Dimension, Season, Weather};

use super::{
    PrecipitationKind, WEATHER_PARTICLE_COUNT, WEATHER_RADIUS, WeatherSimulation,
    classify_precipitation,
};

#[test]
fn precipitation_classification_matches_weather_season_and_temperature() {
    assert_eq!(
        classify_precipitation(Weather::Clear, Season::Winter, -10, Dimension::OVERWORLD),
        PrecipitationKind::None
    );
    assert_eq!(
        classify_precipitation(Weather::Rain, Season::Summer, 22, Dimension::OVERWORLD),
        PrecipitationKind::Rain
    );
    assert_eq!(
        classify_precipitation(Weather::Rain, Season::Spring, 0, Dimension::OVERWORLD),
        PrecipitationKind::Snow
    );
    assert_eq!(
        classify_precipitation(Weather::Rain, Season::Winter, 5, Dimension::OVERWORLD),
        PrecipitationKind::Snow
    );
    assert_eq!(
        classify_precipitation(Weather::Thunder, Season::Autumn, 10, Dimension::OVERWORLD),
        PrecipitationKind::Rain
    );
    assert_eq!(
        classify_precipitation(Weather::Thunder, Season::Winter, 4, Dimension::OVERWORLD),
        PrecipitationKind::Snow
    );
    assert_eq!(
        classify_precipitation(Weather::Thunder, Season::Summer, 22, Dimension::DEPTHS),
        PrecipitationKind::None
    );
    assert_eq!(
        classify_precipitation(Weather::Rain, Season::Winter, -10, Dimension::DEPTHS),
        PrecipitationKind::None
    );
}

#[test]
fn weather_simulation_keeps_drops_bounded_around_camera_and_triggers_thunder_flash() {
    let mut sim = WeatherSimulation::default();
    sim.set_camera([100.0, 70.0, -50.0]);
    assert!(sim.instances().is_empty());

    sim.set_conditions(Weather::Rain, Season::Spring, 14, Dimension::OVERWORLD);
    assert_eq!(sim.kind(), PrecipitationKind::Rain);
    sim.step(0.05);
    let rain_instances = sim.instances();
    assert_eq!(rain_instances.len(), WEATHER_PARTICLE_COUNT);
    for item in &rain_instances {
        let dx = item.position[0] - 100.0;
        let dz = item.position[2] - (-50.0);
        assert!(dx * dx + dz * dz <= (WEATHER_RADIUS + 0.5).powi(2));
        assert!(item.scale[1] > item.scale[0] * 10.0);
    }

    sim.set_conditions(Weather::Thunder, Season::Autumn, 8, Dimension::OVERWORLD);
    let mut saw_flash = false;
    for _ in 0..160 {
        sim.step(0.05);
        if sim.thunder_flash() > 0.5 {
            saw_flash = true;
            break;
        }
    }
    assert!(saw_flash, "thunder weather must trigger a lightning flash");
    for _ in 0..20 {
        sim.step(0.05);
    }
    assert!(sim.thunder_flash() < 0.05, "lightning flash must decay");

    sim.set_conditions(Weather::Clear, Season::Spring, 18, Dimension::OVERWORLD);
    assert_eq!(sim.thunder_flash(), 0.0);
    assert!(sim.instances().is_empty());
}

#[test]
fn depths_weather_has_no_precipitation_or_thunder_until_overworld_returns() {
    let mut sim = WeatherSimulation::default();
    sim.set_camera([0.0, 70.0, 0.0]);

    sim.set_conditions(Weather::Thunder, Season::Summer, 20, Dimension::DEPTHS);
    assert_eq!(sim.kind(), PrecipitationKind::None);
    for _ in 0..160 {
        sim.step(0.05);
        assert_eq!(sim.thunder_flash(), 0.0, "no thunder flash while enclosed");
    }
    assert!(sim.instances().is_empty());

    sim.set_conditions(Weather::Rain, Season::Summer, 20, Dimension::DEPTHS);
    sim.step(0.05);
    assert!(sim.instances().is_empty());

    sim.set_conditions(Weather::Rain, Season::Summer, 20, Dimension::OVERWORLD);
    sim.step(0.05);
    assert_eq!(sim.kind(), PrecipitationKind::Rain);
    assert_eq!(sim.instances().len(), WEATHER_PARTICLE_COUNT);

    sim.set_conditions(Weather::Thunder, Season::Summer, 20, Dimension::OVERWORLD);
    let mut saw_flash = false;
    for _ in 0..160 {
        sim.step(0.05);
        if sim.thunder_flash() > 0.5 {
            saw_flash = true;
            break;
        }
    }
    assert!(
        saw_flash,
        "returning to the overworld restores thunder flashes"
    );
}
