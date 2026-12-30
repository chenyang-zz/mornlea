use super::*;

fn view() -> Camera {
    Camera {
        width: 16,
        height: 16,
        eye: [0.; 3],
        view: [[0.; 4]; 3],
        projection: [[0.; 4]; 4],
        atmosphere: QuantizedAtmosphere::default(),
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
    assert!(!scene.stage(Rid::new(9), &quad(1)[..3], &[], SurfaceKind::Opaque));
    assert!(scene.stage(old, &quad(3), &[], SurfaceKind::Opaque));
    assert!(!scene.draw(Some(view()), |_, _, _| panic!("unplaced mesh")));
    scene.place(old, [-16., 64., 0.]);
    assert!(scene.draw(Some(view()), |_, surfaces, _| {
        assert_eq!(surfaces.len(), 1);
        assert_eq!(surfaces[0].origin, [-16., 64., 0.]);
        assert_eq!(
            surfaces[0].quads,
            [Quad::from_vertices(&quad(3), None, false)]
        );
        true
    }));
    assert!(scene.stage(new, &quad(6), &[], SurfaceKind::Cutout));
    scene.remove(new);
    scene.remove(Rid::new(3));
    assert!(scene.draw(Some(view()), |_, _, _| panic!("unchanged image")));
    scene.remove(old);
    assert!(!scene.draw(Some(view()), |_, _, _| panic!("empty scene")));
}

#[test]
fn replacement_publishes_all_classes_and_only_successful_draws_are_reused() {
    let mut scene = Scene::default();
    let (old, new) = (Rid::new(1), Rid::new(2));
    assert!(scene.stage(old, &quad(1), &[], SurfaceKind::Opaque));
    scene.place(old, [0.; 3]);
    assert!(scene.draw(Some(view()), |_, _, _| true));

    assert!(scene.stage(new, &quad(2), &[], SurfaceKind::Opaque));
    assert!(scene.stage(new, &quad(3), &[], SurfaceKind::Cutout));
    assert!(scene.stage(new, &quad(28), &[], SurfaceKind::Water));
    scene.place(new, [0.; 3]);
    scene.remove(old);
    assert!(!scene.draw(Some(view()), |_, _, _| false));
    assert!(scene.draw(Some(view()), |_, surfaces, _| {
        assert_eq!(surfaces.len(), 3);
        assert_eq!(surfaces[0].kind, SurfaceKind::Opaque);
        assert_eq!(
            surfaces[0].quads,
            [Quad::from_vertices(&quad(2), None, false)]
        );
        assert_eq!(surfaces[1].kind, SurfaceKind::Cutout);
        assert_eq!(
            surfaces[1].quads,
            [Quad::from_vertices(&quad(3), None, false)]
        );
        assert_eq!(surfaces[2].kind, SurfaceKind::Water);
        assert_eq!(
            surfaces[2].quads,
            [Quad::from_vertices(&quad(28), None, true)]
        );
        true
    }));
    assert!(scene.draw(Some(view()), |_, _, _| panic!("unchanged camera")));

    let drifted = Camera {
        atmosphere: QuantizedAtmosphere::from_daylight(1.0 - 0.0005),
        ..view()
    };
    assert!(scene.draw(Some(drifted), |_, _, _| panic!("quantized daylight drift")));

    let night = Camera {
        atmosphere: QuantizedAtmosphere::from_daylight(0.0),
        ..view()
    };
    assert!(!scene.draw(Some(night), |_, _, _| false));
    assert!(scene.draw(Some(view()), |_, _, _| true));
    assert!(!scene.draw(None, |_, _, _| panic!("missing camera")));
    assert!(!scene.draw(Some(view()), |_, _, _| false));
}

#[test]
fn stage_deduplicates_duplicate_plant_back_face_quads() {
    let mut scene = Scene::default();
    let mesh = Rid::new(7);
    let mut vertices = Vec::new();
    vertices.extend_from_slice(&quad(68));
    vertices.extend_from_slice(&quad(68));
    assert!(scene.stage(
        mesh,
        &vertices,
        &[Face::PlantDiagA, Face::PlantDiagA],
        SurfaceKind::Cutout
    ));
    scene.place(mesh, [0.; 3]);
    assert!(scene.draw(Some(view()), |_, surfaces, _| {
        assert_eq!(surfaces.len(), 1);
        assert_eq!(surfaces[0].quads.len(), 1);
        assert_eq!(surfaces[0].quads[0].cull_face, None);
        true
    }));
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
fn strip_pool_recovers_from_worker_and_local_panics_without_deadlock() {
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

    let mode = Arc::new(AtomicU8::new(1));
    let worker_entered = Arc::new(AtomicBool::new(false));
    let local_entered = Arc::new(AtomicBool::new(false));
    let worker_mode = Arc::clone(&mode);
    let entered_flag = Arc::clone(&worker_entered);
    let local_flag = Arc::clone(&local_entered);
    let pool = pool::StripPool::new(3, move |_work: &(), _strip| {
        match worker_mode.load(Ordering::Acquire) {
            1 => {
                entered_flag.store(true, Ordering::Release);
                panic!("synthetic worker failure");
            }
            2 => {
                while !local_flag.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
            }
            _ => {}
        }
    });

    assert!(
        pool.run((), 8, |_, strip| {
            if strip == 0 {
                while !worker_entered.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
            }
        })
        .is_none()
    );
    assert!(worker_entered.load(Ordering::Acquire));

    mode.store(2, Ordering::Release);
    assert!(
        pool.run((), 8, |_, _| {
            local_entered.store(true, Ordering::Release);
            panic!("synthetic local failure");
        })
        .is_none()
    );
    assert!(local_entered.load(Ordering::Acquire));

    mode.store(0, Ordering::Release);
    assert!(pool.run((), 4, |_, _| {}).is_some());
}

#[test]
fn resize_guard_debounces_drags_and_reallocates_once_settled() {
    let mut guard = ResizeGuard::default();
    let t0 = std::time::Instant::now();
    assert_eq!(
        guard.plan((800, 450), t0),
        ResizePlan {
            size: (800, 450),
            reallocate: true,
        }
    );
    guard.mark_allocated((800, 450));

    let t1 = t0 + std::time::Duration::from_millis(50);
    assert_eq!(
        guard.plan((960, 540), t1),
        ResizePlan {
            size: (800, 450),
            reallocate: false,
        }
    );

    let t2 = t1 + std::time::Duration::from_millis(120);
    assert_eq!(
        guard.plan((1280, 720), t2),
        ResizePlan {
            size: (800, 450),
            reallocate: false,
        }
    );

    let t3 = t2 + std::time::Duration::from_millis(249);
    assert_eq!(
        guard.plan((1280, 720), t3),
        ResizePlan {
            size: (800, 450),
            reallocate: false,
        }
    );

    let t4 = t2 + std::time::Duration::from_millis(250);
    assert_eq!(
        guard.plan((1280, 720), t4),
        ResizePlan {
            size: (1280, 720),
            reallocate: true,
        }
    );
    guard.mark_allocated((1280, 720));

    assert_eq!(
        guard.plan((1280, 720), t4 + std::time::Duration::from_millis(500)),
        ResizePlan {
            size: (1280, 720),
            reallocate: false,
        }
    );
}

#[test]
fn bounded_software_size_preserves_native_small_and_caps_large_resolutions() {
    for small in [(320, 180), (640, 360), (800, 450)] {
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
    for requested in [(1200, 900), (2560, 1080), (900, 1600)] {
        let actual = bounded_software_size(requested);
        assert!(actual.0 >= 2 && actual.1 >= 2);
        assert_eq!(actual.0 % 2, 0);
        assert_eq!(actual.1 % 2, 0);
        assert!(actual.0 * actual.1 <= 800 * 450 + 1600);
        let req_aspect = requested.0 as f64 / requested.1 as f64;
        let act_aspect = actual.0 as f64 / actual.1 as f64;
        assert!((req_aspect - act_aspect).abs() / req_aspect < 0.02);
    }
}
