use domain::{Season, Weather};

use super::{
    PrecipitationKind, WEATHER_PARTICLE_COUNT, WEATHER_RADIUS, WeatherSimulation,
    classify_precipitation,
};

#[test]
fn precipitation_classification_matches_weather_season_and_temperature() {
    assert_eq!(
        classify_precipitation(Weather::Clear, Season::Winter, -10),
        PrecipitationKind::None
    );
    assert_eq!(
        classify_precipitation(Weather::Rain, Season::Summer, 22),
        PrecipitationKind::Rain
    );
    assert_eq!(
        classify_precipitation(Weather::Rain, Season::Spring, 0),
        PrecipitationKind::Snow
    );
    assert_eq!(
        classify_precipitation(Weather::Rain, Season::Winter, 5),
        PrecipitationKind::Snow
    );
    assert_eq!(
        classify_precipitation(Weather::Thunder, Season::Autumn, 10),
        PrecipitationKind::Rain
    );
    assert_eq!(
        classify_precipitation(Weather::Thunder, Season::Winter, 4),
        PrecipitationKind::Snow
    );
}

#[test]
fn weather_simulation_keeps_drops_bounded_around_camera_and_triggers_thunder_flash() {
    let mut sim = WeatherSimulation::default();
    sim.set_camera([100.0, 70.0, -50.0]);
    assert!(sim.instances().is_empty());

    sim.set_conditions(Weather::Rain, Season::Spring, 14);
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

    sim.set_conditions(Weather::Thunder, Season::Autumn, 8);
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

    sim.set_conditions(Weather::Clear, Season::Spring, 18);
    assert_eq!(sim.thunder_flash(), 0.0);
    assert!(sim.instances().is_empty());
}
