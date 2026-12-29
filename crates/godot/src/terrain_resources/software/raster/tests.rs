use super::super::far::SoftwareFarQuad;
use super::*;
use crate::quad_decode::{CULL_FACE_NONE, Face};

fn camera(size: usize) -> Camera {
    let (near, far) = (1.0_f32, 9.0_f32);
    Camera {
        width: size,
        height: size,
        view: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
        projection: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [
                0.0,
                0.0,
                -(far + near) / (far - near),
                -(2.0 * far * near) / (far - near),
            ],
            [0.0, 0.0, -1.0, 0.0],
        ],
        daylight: 1.0,
        fog_color: [0.0; 3],
        fog_density: 0.0,
        fog_start: 0.0,
        fog_end: 0.0,
    }
}

fn quad(distance: f32, layer: u16) -> Quad {
    Quad {
        corners: [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|[u, v]| Corner {
            position: [
                (2. * u - 1.) * distance,
                (1. - 2. * v) * distance,
                -distance,
            ],
            uv: [u, v],
            shade: 1.0,
        }),
        layer,
        sky: 15,
        block: 0,
        cull_face: CULL_FACE_NONE,
    }
}

fn solid(quads: &[Quad]) -> Surface<'_> {
    Surface {
        origin: [0.; 3],
        bounds: None,
        quads,
        cutout: false,
    }
}

#[test]
fn cutout_holes_leave_color_and_depth_for_the_farther_quad_in_either_order() {
    let mut atlas = [255; 2 * ATLAS_LAYER_BYTES];
    for p in atlas[..ATLAS_LAYER_BYTES].chunks_exact_mut(4) {
        p.copy_from_slice(&[0, 255, 0, 255]);
    }
    for (i, p) in atlas[ATLAS_LAYER_BYTES..].chunks_exact_mut(4).enumerate() {
        p.copy_from_slice(&[255, 0, 0, 127 + (i % 2) as u8]);
    }
    let mut near = quad(2., 1);
    near.corners.reverse();
    let far = [quad(3., 0)];
    let near = [near];
    let mut surfaces = [
        solid(&far),
        Surface {
            cutout: true,
            ..solid(&near)
        },
    ];
    let mut output = [[1.; 4]; 256];
    for _ in 0..2 {
        render(&camera(16), &surfaces, &atlas, &mut output);
        for (i, [r, g, b, z]) in output.into_iter().enumerate() {
            assert_eq!(b, 0.);
            if i % 2 == 0 {
                assert!(r == 0. && g > 0.8);
                assert_eq!(z, 0.25);
            } else {
                assert!(g == 0. && r > 0.8);
                assert_eq!(z, 0.4375);
            }
        }
        surfaces.reverse();
    }
}

#[test]
fn near_clipping_before_the_divide_preserves_the_visible_half_of_a_sloped_quad() {
    let mut sloped = quad(4., 0);
    for p in &mut sloped.corners {
        p.position[2] = -1. - p.position[0] * 0.5;
    }
    let mut out = [[1.; 4]; 16];
    render(
        &camera(4),
        &[solid(&[sloped])],
        &[255; ATLAS_LAYER_BYTES],
        &mut out,
    );
    for row in out.chunks_exact(4) {
        assert_eq!(row[0], [0.; 4]);
        assert_eq!(row[1], [0.; 4]);
        assert!((row[2][3] - 0.859375).abs() < 1e-6);
        assert!((row[3][3] - 0.578125).abs() < 1e-6);
    }
}

#[test]
fn section_origin_and_camera_rotation_align_a_negative_repeating_texture() {
    let mut camera = camera(32);
    camera.view = [[0., 0., 1., -6.], [1., 0., 0., -4.], [0., 1., 0., -5.]];
    let mut rotated = quad(2., 0);
    for p in &mut rotated.corners {
        let [x, y, z] = p.position;
        p.position = [y + 1., z + 2., x + 3.];
        p.uv = p.uv.map(|v| 2. * v - 1.);
    }
    let rotated = [rotated];
    let mut atlas = [0; ATLAS_LAYER_BYTES];
    atlas[..4].copy_from_slice(&[255, 0, 0, 255]);
    let mut out = [[0.; 4]; 1024];
    render(
        &camera,
        &[Surface {
            origin: [3.; 3],
            ..solid(&rotated)
        }],
        &atlas,
        &mut out,
    );
    for (i, p) in out.iter().enumerate() {
        assert_eq!(p[3], 0.4375);
        assert_eq!(p[0] > 0.8, i % 16 == 0 && i / 32 % 16 == 0);
    }
}

#[test]
fn minification_selects_all_five_stored_mips() {
    let quads = [quad(2., 0)];
    let mut atlas = [0; ATLAS_LAYER_BYTES];
    let mut start = 0;
    for size in [16, 8, 4, 2, 1] {
        atlas.fill(0);
        let end = start + 4 * size * size;
        atlas[start..end].fill(255);
        let mut out = vec![[0.; 4]; size * size];
        render(&camera(size), &[solid(&quads)], &atlas, &mut out);
        assert!(out.iter().all(|p| p[0] > 0.8));
        start = end;
    }
}

#[test]
fn daylight_and_block_light_use_the_terrain_shader_exposure_and_tone_curve() {
    let mut face = quad(2., 0);
    let mut camera = camera(2);
    let mut out = [[0.; 4]; 4];
    for (daylight, block, expected) in [(1., 0, 0.8037975), (0., 0, 0.), (0., 15, 0.61630696)] {
        camera.daylight = daylight;
        face.block = block;
        render(
            &camera,
            &[solid(&[face])],
            &[255; ATLAS_LAYER_BYTES],
            &mut out,
        );
        assert!((out[0][0] - expected).abs() < 1e-6);
    }
}

#[test]
fn foreshortening_changes_the_sampled_texel_and_corner_shade() {
    let mut face = quad(2., 0);
    for p in &mut face.corners {
        if p.uv[0] == 1. {
            p.position = p.position.map(|v| v * 3.);
            p.shade = 0.9;
        } else {
            p.shade = 0.35;
        }
        p.uv[1] = 0.;
    }
    let faces = [face];
    let mut atlas = [0; ATLAS_LAYER_BYTES];
    atlas[3 * 4..4 * 4].copy_from_slice(&[128, 0, 0, 255]);
    let mut out = [[0.; 4]; 256];
    let mut camera = camera(16);
    for (level, expected) in [(1., 0.13344881), (0.325, 0.007849658)] {
        camera.daylight = level;
        render(&camera, &[solid(&faces)], &atlas, &mut out);
        assert!((out[7][0] - expected).abs() < 1e-6);
    }
}

#[test]
fn cutout_at_a_mip_transition_uses_the_footprint_of_each_pixel_pair() {
    let mut face = quad(2., 0);
    for p in &mut face.corners {
        if p.uv[0] == 1. {
            p.position = p.position.map(|v| v * 3.);
        }
        p.uv = [p.uv[0] * 15. / 16., 0.];
    }
    let faces = [face];
    let mut atlas = [0; ATLAS_LAYER_BYTES];
    atlas[16 * 16 * 4..].fill(255);
    let mut out = [[0.; 4]; 256];
    render(
        &camera(16),
        &[Surface {
            cutout: true,
            ..solid(&faces)
        }],
        &atlas,
        &mut out,
    );
    for row in out.chunks_exact(16) {
        assert!(row[10..12].iter().all(|p| p[3] == 0.));
        assert!(row[12..14].iter().all(|p| p[3] > 0.));
    }
}

#[test]
fn unbounded_material_indices_clamp_to_the_last_array_layer() {
    let mut atlas = [0; 2 * ATLAS_LAYER_BYTES];
    atlas[ATLAS_LAYER_BYTES..].fill(255);
    let mut out = [[0.; 4]; 1];
    render(
        &camera(1),
        &[solid(&[quad(2., u16::MAX)])],
        &atlas,
        &mut out,
    );
    assert!(out[0][0] > 0.8);
    render(&camera(1), &[solid(&[quad(2., u16::MAX)])], &[], &mut out);
    assert_eq!(out, [[0.; 4]]);
}

#[test]
fn far_plane_clips_a_crossing_quad_and_preserves_empty_depth() {
    let mut face = quad(16., 0);
    for p in &mut face.corners {
        p.position[2] = -9. - p.position[0] * 0.25;
    }
    let mut out = [[1.; 4]; 16];
    render(
        &camera(4),
        &[solid(&[face])],
        &[255; ATLAS_LAYER_BYTES],
        &mut out,
    );
    for row in out.chunks_exact(4) {
        assert!(row[0][3] > row[1][3] && row[1][3] > 0.);
        assert_eq!(row[2..], [[0.; 4]; 2]);
    }
}

#[test]
fn non_finite_daylight_renders_finite_dark_pixels() {
    let mut cam = camera(4);
    cam.daylight = f32::NAN;
    let mut out = [[1.; 4]; 16];
    render(
        &cam,
        &[solid(&[quad(2., 0)])],
        &[255; ATLAS_LAYER_BYTES],
        &mut out,
    );
    assert!(out.iter().all(|pixel| pixel.iter().all(|c| c.is_finite())));
    assert!(out.iter().all(|pixel| pixel[3] > 0. && pixel[0] < 0.1));
}

#[test]
fn nan_footprint_falls_back_to_mip0_and_enforces_cutout_discard() {
    let mut layer = [[0u8; 4]; 341];
    layer[0] = [255, 128, 0, 0];
    let linear = linear_lut();
    let log2_table = log2_lut();
    let opaque = scanline::Material {
        layer: &layer,
        cutout: false,
    };
    let cutout = scanline::Material {
        layer: &layer,
        cutout: true,
    };
    let color = opaque
        .sample(0.0, 0.0, f32::NAN, linear, log2_table)
        .expect("opaque");
    assert!(color.iter().all(|c| c.is_finite()));
    assert_eq!(color[0], 1.0);
    assert_eq!(cutout.sample(0.0, 0.0, f32::NAN, linear, log2_table), None);
}

#[test]
fn frustum_bounds_and_parallel_strips_match_unbounded_render() {
    let mut atlas = [0u8; 2 * ATLAS_LAYER_BYTES];
    for p in atlas[..ATLAS_LAYER_BYTES].chunks_exact_mut(4) {
        p.copy_from_slice(&[80, 180, 60, 255]);
    }
    for (i, p) in atlas[ATLAS_LAYER_BYTES..].chunks_exact_mut(4).enumerate() {
        p.copy_from_slice(&[200, 90, 40, if i % 3 == 0 { 0 } else { 255 }]);
    }
    let visible = [quad(2.5, 0)];
    let cutout = [quad(2.0, 1)];
    let behind = [quad(2.0, 0)];
    let unbounded = [
        solid(&visible),
        Surface {
            cutout: true,
            ..solid(&cutout)
        },
        Surface {
            origin: [0.0, 0.0, 20.0],
            ..solid(&behind)
        },
    ];
    let bounded = [
        Surface {
            bounds: Some(([-2.5, -2.5, -2.5], [2.5, 2.5, -2.5])),
            ..unbounded[0]
        },
        Surface {
            bounds: Some(([-2.0, -2.0, -2.0], [2.0, 2.0, -2.0])),
            ..unbounded[1]
        },
        Surface {
            bounds: Some(([-2.0, -2.0, -2.0], [2.0, 2.0, -2.0])),
            ..unbounded[2]
        },
    ];
    let size = 64;
    let mut out_a = vec![[0.0; 4]; size * size];
    let mut out_b = vec![[0.0; 4]; size * size];
    render(&camera(size), &unbounded, &atlas, &mut out_a);
    render(&camera(size), &bounded, &atlas, &mut out_b);
    assert_eq!(out_a, out_b);
    assert!(out_a.iter().any(|p| p[3] > 0.0));
}

#[test]
fn inline_rounding_and_log2_match_std_math() {
    for value in [
        -1e20_f32,
        -2_147_483_904.0,
        -2_147_483_648.0,
        -16.25,
        -16.0,
        -1.0001,
        -1.0,
        -0.0001,
        -0.0,
        0.0,
        0.0001,
        1.0,
        15.9999,
        16.0,
        16_777_215.0,
        2_147_483_520.0,
        2_147_483_648.0,
        1e20,
        f32::NEG_INFINITY,
        f32::INFINITY,
        f32::NAN,
    ] {
        assert_eq!(scanline::floor_i32(value), value.floor() as i32, "{value}");
    }

    let limit = 450;
    for value in [
        f64::NEG_INFINITY,
        -100.5,
        -1.0,
        -0.0,
        0.0,
        1e-9,
        1.0,
        1.000_001,
        449.0,
        449.000_001,
        450.0,
        450.5,
        1e20,
        f64::INFINITY,
        f64::NAN,
    ] {
        assert_eq!(
            scanline::ceil_clamped_usize(value, limit),
            (value.ceil() as usize).min(limit),
            "{value}"
        );
    }

    let log2_table = log2_lut();
    for rejected in [
        f32::NEG_INFINITY,
        -4.0,
        -0.0,
        0.0,
        f32::MIN_POSITIVE,
        1.0,
        256.0,
        1024.0,
        f32::INFINITY,
        f32::NAN,
    ] {
        assert!(scanline::BlendedMipArea::try_new(rejected).is_none());
    }
    for step in 1..256 {
        let area = step as f32 + 0.375;
        let blended = scanline::BlendedMipArea::try_new(area).expect("blended mip area");
        let err = (blended.log2(log2_table) - area.log2()).abs();
        assert!(err < 1e-5, "area={area} err={err}");
    }
}

#[test]
fn single_worker_strips_match_parallel_render() {
    let mut atlas = [0u8; 2 * ATLAS_LAYER_BYTES];
    for p in atlas[..ATLAS_LAYER_BYTES].chunks_exact_mut(4) {
        p.copy_from_slice(&[80, 180, 60, 255]);
    }
    for (i, p) in atlas[ATLAS_LAYER_BYTES..].chunks_exact_mut(4).enumerate() {
        p.copy_from_slice(&[200, 90, 40, if i % 3 == 0 { 0 } else { 255 }]);
    }
    let visible = [quad(2.5, 0)];
    let cutout = [quad(2.0, 1)];
    let surfaces = [
        solid(&visible),
        Surface {
            cutout: true,
            ..solid(&cutout)
        },
    ];
    for (width, height) in [(64, 64), (64, 50)] {
        let cam = Camera {
            width,
            height,
            ..camera(width)
        };
        let mut single_bytes = vec![0u8; width * height * PIXEL_BYTES];
        let mut parallel_bytes = vec![0u8; width * height * PIXEL_BYTES];
        let mut scratch = Scratch::default();
        let layers = atlas_layers_arc(&atlas);
        render_to_bytes_with_threads(
            &cam,
            &surfaces,
            &[],
            &layers,
            &mut single_bytes,
            &mut scratch,
            1,
        );
        render_to_bytes_with_threads(
            &cam,
            &surfaces,
            &[],
            &layers,
            &mut parallel_bytes,
            &mut scratch,
            4,
        );
        assert_eq!(single_bytes, parallel_bytes, "size={width}x{height}");
        assert!(single_bytes.iter().any(|&b| b != 0));
    }
}

#[test]
fn terrain_rect_maps_pixel_bounds_to_godot_screen_uv_ndc() {
    let bottom = pixel_bounds_to_ndc((0, 50, 100, 100), 100, 100);
    assert!((bottom[0] - (-1.0)).abs() < 1e-6);
    assert!((bottom[1] - (-0.04)).abs() < 1e-5);
    assert!((bottom[2] - 1.0).abs() < 1e-6);
    assert!((bottom[3] - 1.0).abs() < 1e-6);

    let mut bottom_quad = quad(2.0, 0);
    for corner in &mut bottom_quad.corners {
        corner.position[1] = corner.position[1].min(0.0);
    }
    let mut out = vec![[0.0; 4]; 64 * 64];
    let rect = render(
        &camera(64),
        &[solid(&[bottom_quad])],
        &[255; ATLAS_LAYER_BYTES],
        &mut out,
    )
    .expect("visible bottom quad produces bounds");
    assert!(out[..30 * 64].iter().all(|p| p[3] == 0.0));
    assert!(out[34 * 64..].iter().all(|p| p[3] > 0.0));
    assert!(rect[1] > -0.15 && rect[1] < 0.05, "rect={rect:?}");
    assert!((rect[3] - 1.0).abs() < 1e-5, "rect={rect:?}");
}

#[test]
fn axial_backface_culling_rejects_back_facing_opaque_quads_but_keeps_cutouts() {
    let atlas = [255; ATLAS_LAYER_BYTES];
    let front = Quad {
        cull_face: Face::PosZ as u8,
        ..quad(2.0, 0)
    };
    let back = Quad {
        cull_face: Face::NegZ as u8,
        ..quad(2.0, 0)
    };
    let mut out_front = [[0.0; 4]; 16];
    let mut out_back = [[0.0; 4]; 16];
    let mut out_cutout = [[0.0; 4]; 16];

    assert!(render(&camera(4), &[solid(&[front])], &atlas, &mut out_front).is_some());
    assert!(out_front.iter().all(|p| p[3] > 0.0));

    assert!(render(&camera(4), &[solid(&[back])], &atlas, &mut out_back).is_none());
    assert!(out_back.iter().all(|p| p[3] == 0.0));

    let back_slice = [back];
    assert!(
        render(
            &camera(4),
            &[Surface {
                cutout: true,
                ..solid(&back_slice)
            }],
            &atlas,
            &mut out_cutout
        )
        .is_some()
    );
    assert_eq!(out_cutout, out_front);
}

#[test]
fn unified_fog_blends_near_and_far_terrain_identically_with_early_z() {
    let mut atlas = [0u8; ATLAS_LAYER_BYTES];
    for p in atlas.chunks_exact_mut(4) {
        p.copy_from_slice(&[110, 170, 80, 255]);
    }
    let mut cam = camera(16);
    cam.daylight = 0.85;
    cam.fog_color = [0.68, 0.82, 0.96];
    cam.fog_density = 0.15;
    cam.fog_start = 4.0;
    cam.fog_end = 8.0;

    let near_quad = Quad {
        cull_face: Face::PosZ as u8,
        ..quad(3.0, 0)
    };
    let far_quad = SoftwareFarQuad {
        corners: near_quad.corners.map(|c| c.position),
        shade: 1.0,
        atlas_layer: Some(0),
        fallback_linear_rgb: [0.0; 3],
        cull_face: Face::PosZ as u8,
        block_light: 0,
    };
    let far_surface = FarSurface {
        origin: [0.0; 3],
        bounds: None,
        quads: &[far_quad],
    };

    let mut near_out = [[0.0; 4]; 256];
    let mut far_out = [[0.0; 4]; 256];
    render(&cam, &[solid(&[near_quad])], &atlas, &mut near_out);
    render_with_far(&cam, &[], &[far_surface], &atlas, &mut far_out);
    for (n, f) in near_out.iter().zip(&far_out) {
        for c in 0..4 {
            assert!((n[c] - f[c]).abs() < 1e-5, "near={n:?} far={f:?}");
        }
    }

    let closer_near = quad(2.0, 0);
    let mut combined = [[0.0; 4]; 256];
    let mut near_only = [[0.0; 4]; 256];
    render(&cam, &[solid(&[closer_near])], &atlas, &mut near_only);
    render_with_far(
        &cam,
        &[solid(&[closer_near])],
        &[far_surface],
        &atlas,
        &mut combined,
    );
    assert_eq!(combined, near_only);

    let mut far_horizon = far_quad;
    for corner in &mut far_horizon.corners {
        corner[0] *= 3.0;
        corner[1] *= 3.0;
        corner[2] = -8.5;
    }
    let horizon_surface = FarSurface {
        origin: [0.0; 3],
        bounds: None,
        quads: &[far_horizon],
    };
    let mut horizon_out = [[0.0; 4]; 256];
    render_with_far(&cam, &[], &[horizon_surface], &atlas, &mut horizon_out);
    for c in 0..3 {
        assert!(
            (horizon_out[0][c] - cam.fog_color[c]).abs() < 1e-5,
            "expected full horizon fog, got {:?}",
            horizon_out[0]
        );
    }
}
