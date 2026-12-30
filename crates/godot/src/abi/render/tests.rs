use super::{actor_detail, actor_id, world_view};
use crate::abi::boundary::BoundaryValue;
use ::client::presentation::frame::{ActorDetail, ActorId};
use ::client::presentation::{EnvironmentView, WorldUiView};
use domain::{
    Dimension, FallingBlockId, PrimedTntId, Season, Weather, WorldState, WorldStateParts,
};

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
fn falling_block_actor_id_and_detail_render_tagged_boundary_values() {
    let id = FallingBlockId::try_new(42).expect("falling block id");
    let rendered_id = actor_id(&ActorId::FallingBlock(id));
    assert_eq!(
        rendered_id,
        BoundaryValue::tagged("FallingBlock", BoundaryValue::Text("42".to_owned()))
    );

    let rendered_detail = actor_detail(&ActorDetail::FallingBlock {
        block_state: domain::blocks::ANVIL,
    });
    let (tag, fields) = rendered_detail.tag().expect("tagged falling block detail");
    assert_eq!(tag, "FallingBlock");
    assert_eq!(
        fields.field("block_state"),
        Some(&BoundaryValue::Int(i64::from(domain::blocks::ANVIL)))
    );

    let tnt_id = PrimedTntId::try_new(77).expect("primed tnt id");
    assert_eq!(
        actor_id(&ActorId::PrimedTnt(tnt_id)),
        BoundaryValue::tagged("PrimedTnt", BoundaryValue::Text("77".to_owned()))
    );
    let rendered_tnt = actor_detail(&ActorDetail::PrimedTnt { fuse: 45 });
    let (tag, fields) = rendered_tnt.tag().expect("tagged primed tnt detail");
    assert_eq!(tag, "PrimedTnt");
    assert_eq!(fields.field("fuse"), Some(&BoundaryValue::Int(45)));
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
