use super::*;

fn view() -> Camera {
    Camera {
        width: 16,
        height: 16,
        view: [[0.; 4]; 3],
        projection: [[0.; 4]; 4],
        daylight: 1.,
        sky_light_floor: 0.,
    }
}

fn quad(layer: u16) -> [ExpandedVertex; 4] {
    [ExpandedVertex {
        position: [0.; 3],
        uv: [0.; 2],
        layer,
        sky: 15,
        block: 0,
        shade: 1.,
    }; 4]
}

#[test]
fn failed_replacement_keeps_the_previous_image_and_last_eviction_hides_it() {
    let mut scene = Scene::default();
    let (old, new) = (Rid::new(1), Rid::new(2));
    assert!(!scene.stage(Rid::new(9), &quad(1)[..3], false));
    assert!(scene.stage(old, &quad(3), false));
    assert!(!scene.draw(Some(view()), |_, _| panic!("unplaced mesh")));
    scene.place(old, [-16., 64., 0.]);
    assert!(scene.draw(Some(view()), |_, surfaces| {
        assert_eq!(surfaces.len(), 1);
        assert_eq!(surfaces[0].origin, [-16., 64., 0.]);
        assert_eq!(surfaces[0].quads, [Quad::from_vertices(&quad(3))]);
        true
    }));
    assert!(scene.stage(new, &quad(6), true));
    scene.remove(new);
    scene.remove(Rid::new(3));
    assert!(scene.draw(Some(view()), |_, _| panic!("unchanged image")));
    scene.remove(old);
    assert!(!scene.draw(Some(view()), |_, _| panic!("empty scene")));
}

#[test]
fn replacement_publishes_both_classes_and_only_successful_draws_are_reused() {
    let mut scene = Scene::default();
    let (old, new) = (Rid::new(1), Rid::new(2));
    assert!(scene.stage(old, &quad(1), false));
    scene.place(old, [0.; 3]);
    assert!(scene.draw(Some(view()), |_, _| true));

    assert!(scene.stage(new, &quad(2), false));
    assert!(scene.stage(new, &quad(3), true));
    scene.place(new, [0.; 3]);
    scene.remove(old);
    assert!(!scene.draw(Some(view()), |_, _| false));
    assert!(scene.draw(Some(view()), |_, surfaces| {
        assert_eq!(surfaces.len(), 2);
        assert!(!surfaces[0].cutout);
        assert_eq!(surfaces[0].quads, [Quad::from_vertices(&quad(2))]);
        assert!(surfaces[1].cutout);
        assert_eq!(surfaces[1].quads, [Quad::from_vertices(&quad(3))]);
        true
    }));
    assert!(scene.draw(Some(view()), |_, _| panic!("unchanged camera")));
    let night = Camera {
        daylight: 0.,
        ..view()
    };
    assert!(!scene.draw(Some(night), |_, _| false));
    assert!(scene.draw(Some(view()), |_, _| true));
    assert!(!scene.draw(None, |_, _| panic!("missing camera")));
    assert!(!scene.draw(Some(view()), |_, _| false));
}

#[test]
fn viewport_dimensions_rejects_degenerate_and_non_finite_extents() {
    assert_eq!(viewport_dimensions(800.0, 450.0), Some((800, 450)));
    for (width, height) in [
        (0.5, 450.0),
        (800.0, 0.5),
        (0.0, 0.0),
        (-4.0, 16.0),
        (f32::NAN, 16.0),
        (16.0, f32::NAN),
        (f32::INFINITY, 16.0),
        (16.0, f32::NEG_INFINITY),
    ] {
        assert_eq!(viewport_dimensions(width, height), None);
    }
}
