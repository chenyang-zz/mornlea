use super::world_view;
use crate::abi::boundary::BoundaryValue;
use ::client::presentation::{EnvironmentView, WorldUiView};
use domain::{Dimension, Season, Weather, WorldState, WorldStateParts};

fn environment(dimension: Dimension) -> WorldUiView {
    let world = WorldState::try_new(WorldStateParts {
        day_phase_offset: 0,
        world_time_ticks: 0,
        weather: Weather::Clear,
        season: Season::Spring,
        season_progress: 0,
        temperature: 0,
    })
    .expect("world state");
    WorldUiView::Environment(EnvironmentView::new(dimension, world))
}

#[test]
fn environment_boundary_fields_follow_dimension_facts() {
    for (dimension, skybox, fog_type, precipitation, sky_light) in [
        (Dimension::OVERWORLD, "Overworld", "Atmospheric", true, 15),
        (Dimension::DEPTHS, "None", "Enclosed", false, 4),
    ] {
        let rendered = world_view(&environment(dimension));
        let (tag, fields) = rendered.tag().expect("tagged environment view");
        assert_eq!(tag, "Environment");
        assert_eq!(
            fields.field("dimension"),
            Some(&BoundaryValue::Int(i64::from(dimension.get())))
        );
        assert_eq!(
            fields.field("skybox"),
            Some(&BoundaryValue::Text(skybox.to_owned()))
        );
        assert_eq!(
            fields.field("fog_type"),
            Some(&BoundaryValue::Text(fog_type.to_owned()))
        );
        assert_eq!(
            fields.field("allows_precipitation"),
            Some(&BoundaryValue::Bool(precipitation))
        );
        assert_eq!(
            fields.field("sky_light_level"),
            Some(&BoundaryValue::Int(i64::from(sky_light)))
        );
    }
}
