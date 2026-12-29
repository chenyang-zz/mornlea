use super::*;
use std::time::Duration;

fn view() -> Camera {
    Camera {
        width: 16,
        height: 16,
        view: [[0.; 4]; 3],
        projection: [[0.; 4]; 4],
        daylight: 1.,
        fog_color: [0.; 3],
        fog_density: 0.,
        fog_start: 0.,
        fog_end: 0.,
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

fn sample_far_tile() -> SoftwareFarTile {
    SoftwareFarTile {
        origin: [64.0, 0.0, -64.0],
        quads: vec![SoftwareFarQuad {
            corners: [
                [0.0, 65.0, 0.0],
                [4.0, 65.0, 0.0],
                [4.0, 65.0, 4.0],
                [0.0, 65.0, 4.0],
            ],
            shade: 1.0,
            atlas_layer: Some(2),
            fallback_linear_rgb: [0.2, 0.4, 0.1],
            cull_face: 3,
            block_light: 0,
        }],
    }
}

#[test]
fn failed_replacement_keeps_the_previous_image_and_last_eviction_hides_it() {
    let mut scene = Scene::default();
    let (old, new) = (Rid::new(1), Rid::new(2));
    assert!(!scene.stage(Rid::new(9), &quad(1)[..3], &[], false));
    assert!(scene.stage(old, &quad(3), &[], false));
    assert!(!scene.draw(Some(view()), |_, _, _| panic!("unplaced mesh")));
    scene.place(old, [-16., 64., 0.]);
    assert!(scene.draw(Some(view()), |_, surfaces, far| {
        assert_eq!(surfaces.len(), 1);
        assert!(far.is_empty());
        assert_eq!(surfaces[0].origin, [-16., 64., 0.]);
        assert_eq!(
            surfaces[0].quads,
            [Quad::from_vertices(&quad(3), CULL_FACE_NONE)]
        );
        DrawStatus::Visible
    }));
    assert!(scene.stage(new, &quad(6), &[], true));
    scene.remove(new);
    scene.remove(Rid::new(3));
    assert!(scene.draw(Some(view()), |_, _, _| panic!("unchanged image")));
    scene.remove(old);
    assert!(!scene.draw(Some(view()), |_, _, _| panic!("empty scene")));
}

#[test]
fn replacement_publishes_both_classes_and_only_successful_draws_are_reused() {
    let mut scene = Scene::default();
    let (old, new) = (Rid::new(1), Rid::new(2));
    assert!(scene.stage(old, &quad(1), &[], false));
    scene.place(old, [0.; 3]);
    assert!(scene.draw(Some(view()), |_, _, _| DrawStatus::Visible));

    assert!(scene.stage(new, &quad(2), &[], false));
    assert!(scene.stage(new, &quad(3), &[], true));
    scene.place(new, [0.; 3]);
    scene.remove(old);
    assert!(!scene.draw(Some(view()), |_, _, _| DrawStatus::Failed));
    assert!(scene.draw(Some(view()), |_, surfaces, _| {
        assert_eq!(surfaces.len(), 2);
        assert!(!surfaces[0].cutout);
        assert_eq!(
            surfaces[0].quads,
            [Quad::from_vertices(&quad(2), CULL_FACE_NONE)]
        );
        assert!(surfaces[1].cutout);
        assert_eq!(
            surfaces[1].quads,
            [Quad::from_vertices(&quad(3), CULL_FACE_NONE)]
        );
        DrawStatus::Visible
    }));
    assert!(scene.draw(Some(view()), |_, _, _| panic!("unchanged camera")));
    let night = Camera {
        daylight: 0.,
        ..view()
    };
    assert!(!scene.draw(Some(night), |_, _, _| DrawStatus::Failed));
    assert!(scene.draw(Some(view()), |_, _, _| DrawStatus::Visible));
    assert!(!scene.draw(None, |_, _, _| panic!("missing camera")));
    assert!(!scene.draw(Some(view()), |_, _, _| DrawStatus::Failed));
}

#[test]
fn empty_draw_is_cached_and_far_tiles_render_without_near_sections() {
    let mut scene = Scene::default();
    let key = FarTileId {
        dimension: 0,
        x: 1,
        z: -1,
    };
    scene.upsert_far_tile(key, sample_far_tile());
    assert!(!scene.draw(Some(view()), |_, surfaces, far| {
        assert!(surfaces.is_empty());
        assert_eq!(far.len(), 1);
        DrawStatus::Empty
    }));
    assert!(!scene.draw(Some(view()), |_, _, _| panic!("cached empty frame")));
    scene.remove_far_tile(key);
    assert!(!scene.draw(Some(view()), |_, _, _| panic!("no geometry left")));
}

#[test]
fn resize_guard_debounces_texture_reallocation_and_commits_once_settled() {
    let mut guard = ResizeGuard::default();
    let t0 = Instant::now();

    assert_eq!(
        guard.plan((800, 450), t0),
        ResizePlan {
            size: (800, 450),
            reallocate: true,
        }
    );
    guard.mark_allocated((800, 450));

    let t1 = t0 + Duration::from_millis(16);
    assert_eq!(
        guard.plan((1000, 560), t1),
        ResizePlan {
            size: (800, 450),
            reallocate: false,
        }
    );
    let t2 = t1 + Duration::from_millis(200);
    assert_eq!(
        guard.plan((1280, 720), t2),
        ResizePlan {
            size: (800, 450),
            reallocate: false,
        }
    );
    assert_eq!(
        guard.plan((1280, 720), t2 + Duration::from_millis(249)),
        ResizePlan {
            size: (800, 450),
            reallocate: false,
        }
    );
    assert_eq!(
        guard.plan((1280, 720), t2 + Duration::from_millis(250)),
        ResizePlan {
            size: (1280, 720),
            reallocate: true,
        }
    );
    guard.mark_allocated((1280, 720));

    assert_eq!(
        guard.plan((1280, 720), t2 + Duration::from_millis(300)),
        ResizePlan {
            size: (1280, 720),
            reallocate: false,
        }
    );

    let t3 = t2 + Duration::from_millis(400);
    assert_eq!(
        guard.plan((900, 500), t3),
        ResizePlan {
            size: (1280, 720),
            reallocate: false,
        }
    );
    assert_eq!(
        guard.plan((1280, 720), t3 + Duration::from_millis(100)),
        ResizePlan {
            size: (1280, 720),
            reallocate: false,
        }
    );
    assert_eq!(
        guard.plan((900, 500), t3 + Duration::from_millis(260)),
        ResizePlan {
            size: (1280, 720),
            reallocate: false,
        }
    );
}

#[test]
fn quantize_atmosphere_absorbs_small_tick_jitter_without_dropping_real_steps() {
    let base = TerrainAtmosphere {
        daylight: 192.0 / 255.0 + 0.0002,
        fog_color: [173.0 / 255.0, 209.0 / 255.0, 245.0 / 255.0],
        fog_density: 0.00241,
    };
    let jittered = TerrainAtmosphere {
        daylight: 192.0 / 255.0 - 0.0002,
        fog_color: [
            173.0 / 255.0 + 0.0003,
            209.0 / 255.0 - 0.0003,
            245.0 / 255.0 - 0.0003,
        ],
        fog_density: 0.00244,
    };
    assert_eq!(quantize_atmosphere(base), quantize_atmosphere(jittered));

    let dusk = TerrainAtmosphere {
        daylight: 0.50,
        ..base
    };
    assert_ne!(quantize_atmosphere(base), quantize_atmosphere(dusk));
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

#[test]
fn bounded_software_size_preserves_native_small_and_caps_large_resolutions() {
    for small in [(800, 450), (640, 360), (401, 301), (1, 1)] {
        assert_eq!(bounded_software_size(small), small);
    }
    for large_16_9 in [
        (1225, 689),
        (1280, 720),
        (1600, 900),
        (1920, 1080),
        (2560, 1440),
        (3840, 2160),
    ] {
        assert_eq!(bounded_software_size(large_16_9), (800, 450));
    }
    for (requested, expected) in [
        ((1440, 900), (758, 474)),
        ((1920, 1200), (758, 474)),
        ((1024, 768), (692, 520)),
        ((1200, 1200), (600, 600)),
        ((720, 1280), (450, 800)),
    ] {
        let actual = bounded_software_size(requested);
        assert_eq!(actual, expected);
        assert_eq!(actual.0 % 2, 0);
        assert_eq!(actual.1 % 2, 0);
        assert!(actual.0 * actual.1 <= viewport::MAX_SOFTWARE_PIXELS);
        let req_ratio = requested.0 as f64 / requested.1 as f64;
        let out_ratio = actual.0 as f64 / actual.1 as f64;
        assert!((req_ratio - out_ratio).abs() / req_ratio < 0.01);
    }
    let overflow_safe = bounded_software_size((usize::MAX, 2));
    assert!(overflow_safe.0 >= 2 && overflow_safe.1 >= 2);
}
