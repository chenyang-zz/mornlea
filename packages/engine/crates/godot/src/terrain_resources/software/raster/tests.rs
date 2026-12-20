use super::*;

fn camera(size: usize) -> Camera {
    // Vertical FOV 90 degrees, near 1, far 9.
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
            [0.0, 0.0, -1.25, -2.25],
            [0.0, 0.0, -1.0, 0.0],
        ],
        daylight: 1.0,
    }
}

fn quad(distance: f32, layer: u16) -> [ExpandedVertex; 4] {
    [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|[u, v]| ExpandedVertex {
        position: [
            (2. * u - 1.) * distance,
            (1. - 2. * v) * distance,
            -distance,
        ],
        uv: [u, v],
        layer,
        sky: 15,
        block: 0,
        shade: 1.0,
    })
}

fn solid(vertices: &[ExpandedVertex]) -> Surface<'_> {
    Surface {
        origin: [0.; 3],
        vertices,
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
    near.reverse();
    let far = quad(3., 0);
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
    let mut points = quad(4., 0);
    // In view space z = -1 - x/2. The left edge is behind the eye.
    // A ray at NDC u has reciprocal distance 1-u/2.
    for p in &mut points {
        p.position[2] = -1. - p.position[0] * 0.5;
    }
    let mut out = [[1.; 4]; 16];
    render(
        &camera(4),
        &[solid(&points)],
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
    let points = quad(2., 0).map(|mut p| {
        let [x, y, z] = p.position;
        p.position = [y + 1., z + 2., x + 3.];
        p.uv = p.uv.map(|v| 2. * v - 1.);
        p
    });
    let mut atlas = [0; ATLAS_LAYER_BYTES];
    atlas[..4].copy_from_slice(&[255, 0, 0, 255]);
    let mut out = [[0.; 4]; 1024];
    render(
        &camera,
        &[Surface {
            origin: [3.; 3],
            ..solid(&points)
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
    let points = quad(2., 0);
    let mut atlas = [0; ATLAS_LAYER_BYTES];
    let mut start = 0;
    for size in [16, 8, 4, 2, 1] {
        atlas.fill(0);
        let end = start + 4 * size * size;
        atlas[start..end].fill(255);
        let mut out = vec![[0.; 4]; size * size];
        render(&camera(size), &[solid(&points)], &atlas, &mut out);
        assert!(out.iter().all(|p| p[0] > 0.8));
        start = end;
    }
}

#[test]
fn daylight_and_block_light_use_the_terrain_shader_exposure_and_tone_curve() {
    let mut points = quad(2., 0);
    let mut camera = camera(2);
    let mut out = [[0.; 4]; 4];
    for (daylight, block, expected) in [(1., 0, 0.8037975), (0., 0, 0.), (0., 15, 0.61630696)] {
        camera.daylight = daylight;
        for p in &mut points {
            p.block = block;
        }
        render(
            &camera,
            &[solid(&points)],
            &[255; ATLAS_LAYER_BYTES],
            &mut out,
        );
        assert!((out[0][0] - expected).abs() < 1e-6);
    }
}

#[test]
fn foreshortening_changes_the_sampled_texel_and_corner_shade() {
    let mut points = quad(2., 0);
    for p in &mut points {
        if p.uv[0] == 1. {
            p.position = p.position.map(|v| v * 3.);
            p.shade = 0.9;
        } else {
            p.shade = 0.35;
        }
        p.uv[1] = 0.;
    }
    // At screen x = 7.5/16 the ray hits u = 15/66, texel 3, shade 0.475.
    let mut atlas = [0; ATLAS_LAYER_BYTES];
    atlas[3 * 4..4 * 4].copy_from_slice(&[128, 0, 0, 255]);
    let mut out = [[0.; 4]; 256];
    let mut camera = camera(16);
    for (level, expected) in [(1., 0.13344881), (0.325, 0.007849658)] {
        camera.daylight = level;
        render(&camera, &[solid(&points)], &atlas, &mut out);
        assert!((out[7][0] - expected).abs() < 1e-6);
    }
}

#[test]
fn cutout_at_a_mip_transition_uses_the_footprint_of_each_pixel_pair() {
    let mut points = quad(2., 0);
    for p in &mut points {
        if p.uv[0] == 1. {
            p.position = p.position.map(|v| v * 3.);
        }
        p.uv = [p.uv[0] * 15. / 16., 0.];
    }
    let mut atlas = [0; ATLAS_LAYER_BYTES];
    atlas[16 * 16 * 4..].fill(255);
    let mut out = [[0.; 4]; 256];
    render(
        &camera(16),
        &[Surface {
            cutout: true,
            ..solid(&points)
        }],
        &atlas,
        &mut out,
    );
    // The neighboring rays sample 1.07 and 1.49 texels apart respectively.
    // Half alpha falls at sqrt(2) texels, halfway between mip 0 and mip 1.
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
    render(&camera(1), &[solid(&quad(2., u16::MAX))], &atlas, &mut out);
    assert!(out[0][0] > 0.8);
    render(&camera(1), &[solid(&quad(2., u16::MAX))], &[], &mut out);
    assert_eq!(out, [[0.; 4]]);
}

#[test]
fn far_plane_clips_a_crossing_quad_and_preserves_empty_depth() {
    let mut points = quad(16., 0);
    // z = -9 - x/4. The right half lies beyond the far plane.
    for p in &mut points {
        p.position[2] = -9. - p.position[0] * 0.25;
    }
    let mut out = [[1.; 4]; 16];
    render(
        &camera(4),
        &[solid(&points)],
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
        &[solid(&quad(2., 0))],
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
    let linear = std::array::from_fn(|i| (i as f32 / 255.0).powf(2.2));
    let opaque = Material {
        layer: &layer,
        cutout: false,
    };
    let cutout = Material {
        layer: &layer,
        cutout: true,
    };
    let color = opaque.sample(0.0, 0.0, f32::NAN, &linear).expect("opaque");
    assert!(color.iter().all(|c| c.is_finite()));
    assert_eq!(color[0], 1.0);
    assert_eq!(cutout.sample(0.0, 0.0, f32::NAN, &linear), None);
}
