use super::*;
use crate::terrain_lod::decode::FarQuad;
use client::LodFace;
use domain::blocks;

fn camera(size: usize) -> Camera {
    let (near, far) = (1.0_f32, 9.0_f32);
    Camera {
        width: size,
        height: size,
        eye: [0.0, 0.0, 0.0],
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
        atmosphere: QuantizedAtmosphere::default(),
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
        cull_face: None,
    }
}

fn solid(quads: &[Quad]) -> Surface<'_> {
    Surface {
        origin: [0.; 3],
        bounds: None,
        quads,
        kind: SurfaceKind::Opaque,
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
            kind: SurfaceKind::Cutout,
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
fn cutout_preserves_mip0_holes_when_higher_mips_use_max_alpha() {
    let mut atlas = [0u8; ATLAS_LAYER_BYTES];
    for y in 0..16 {
        for x in 0..16 {
            let idx = (y * 16 + x) * 4;
            if x < 8 {
                atlas[idx..idx + 4].copy_from_slice(&[40, 180, 40, 255]);
            } else {
                atlas[idx..idx + 4].copy_from_slice(&[40, 180, 40, 0]);
            }
        }
    }
    for p in atlas[16 * 16 * 4..].chunks_exact_mut(4) {
        p.copy_from_slice(&[40, 180, 40, 255]);
    }
    let mut face = quad(2.0, 0);
    for p in &mut face.corners {
        if p.uv[0] == 1.0 {
            p.position = p.position.map(|v| v * 3.0);
        }
    }
    let mut out = [[0.0; 4]; 64];
    render(
        &camera(8),
        &[Surface {
            kind: SurfaceKind::Cutout,
            ..solid(&[face])
        }],
        &atlas,
        &mut out,
    );
    let holes = out.iter().filter(|p| p[3] == 0.0).count();
    let solids = out.iter().filter(|p| p[3] > 0.0).count();
    assert!(holes > 0 && solids > 0, "holes={holes} solids={solids}");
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
    let mut cam = camera(32);
    cam.view = [[0., 0., 1., -6.], [1., 0., 0., -4.], [0., 1., 0., -5.]];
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
        &cam,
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
    let mut cam = camera(2);
    let mut out = [[0.; 4]; 4];
    for (daylight, block, expected) in [(1., 0, 0.8037975), (0., 0, 0.), (0., 15, 0.61630696)] {
        cam.atmosphere = QuantizedAtmosphere::from_daylight(daylight);
        face.block = block;
        render(&cam, &[solid(&[face])], &[255; ATLAS_LAYER_BYTES], &mut out);
        assert!((out[0][0] - expected).abs() < 1e-6);
    }
}

#[test]
fn enclosed_sky_light_floor_lifts_unlit_terrain_without_changing_overworld() {
    let mut face = quad(2., 0);
    face.sky = 0;
    let mut cam = camera(2);
    cam.atmosphere = QuantizedAtmosphere::from_daylight(0.85);
    let mut out = [[0.; 4]; 4];
    render(&cam, &[solid(&[face])], &[255; ATLAS_LAYER_BYTES], &mut out);
    let unlit = out[0][0];
    assert!(unlit > 0.0 && unlit < 0.12);
    cam.atmosphere.set_sky_light_floor(4.0 / 15.0);
    render(&cam, &[solid(&[face])], &[255; ATLAS_LAYER_BYTES], &mut out);
    assert!(out[0][0] > 0.3 && out[0][0] > unlit * 3.0);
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
    let mut cam = camera(16);
    for (level, expected) in [(1., 0.13344881), (0.325, 0.007849658)] {
        cam.atmosphere = QuantizedAtmosphere::from_daylight(level);
        render(&cam, &[solid(&faces)], &atlas, &mut out);
        assert!((out[7][0] - expected).abs() < 1e-6);
    }
}

#[test]
fn axial_backface_culling_skips_rear_faces_and_keeps_front_and_water_faces() {
    let mut front = quad(2.0, 0);
    front.cull_face = Some(Face::PosZ);
    let mut back = quad(2.0, 0);
    back.cull_face = Some(Face::NegZ);

    let mut out = [[0.0; 4]; 16];
    render(
        &camera(4),
        &[solid(&[front])],
        &[255; ATLAS_LAYER_BYTES],
        &mut out,
    );
    assert!(out.iter().all(|p| p[3] > 0.0));

    render(
        &camera(4),
        &[solid(&[back])],
        &[255; ATLAS_LAYER_BYTES],
        &mut out,
    );
    assert!(out.iter().all(|p| p[3] == 0.0));

    let water_back = Quad {
        cull_face: None,
        ..back
    };
    render(
        &camera(4),
        &[solid(&[water_back])],
        &[255; ATLAS_LAYER_BYTES],
        &mut out,
    );
    assert!(out.iter().all(|p| p[3] > 0.0));
}

#[test]
fn water_blends_over_opaque_and_exports_both_depths_and_water_overlay() {
    let mut atlas = [0u8; 2 * ATLAS_LAYER_BYTES];
    for p in atlas[..ATLAS_LAYER_BYTES].chunks_exact_mut(4) {
        p.copy_from_slice(&[255, 0, 0, 255]);
    }
    for p in atlas[ATLAS_LAYER_BYTES..].chunks_exact_mut(4) {
        p.copy_from_slice(&[0, 0, 255, 160]);
    }
    let far_red = [quad(4.0, 0)];
    let near_water = [quad(2.0, 1)];
    let surfaces = [
        solid(&far_red),
        Surface {
            kind: SurfaceKind::Water,
            ..solid(&near_water)
        },
    ];
    let cam = camera(16);
    let mut color = vec![0u8; 16 * 16 * 4];
    let mut depth = vec![0u8; 16 * 16 * 4];
    let mut water = vec![0u8; 16 * 16 * 4];
    let mut scratch = Scratch::with_threads(2);
    let has_water = render_scene(
        &cam,
        &surfaces,
        &[],
        Arc::new(atlas.to_vec()),
        &mut color,
        &mut depth,
        &mut water,
        &mut scratch,
    );
    assert!(has_water);
    assert!(color[0] > 40 && color[2] > 100, "rgba={:?}", &color[0..4]);
    let opaque_decoded = color::decode_quarter_power_depth_rg8([depth[0], depth[1]]);
    let water_decoded = color::decode_quarter_power_depth_rg8([depth[2], depth[3]]);
    assert!(
        (opaque_decoded - 0.15625).abs() < 0.005,
        "expected opaque depth ~0.15625, got {opaque_decoded}"
    );
    assert!(
        (water_decoded - 0.4375).abs() < 0.005,
        "expected water depth ~0.4375, got {water_decoded}"
    );
    assert!(
        water[2] > 180 && water[0] == 0 && (i32::from(water[3]) - 160).abs() <= 1,
        "water_rgba={:?}",
        &water[0..4]
    );

    let mut fog_cam = camera(16);
    fog_cam.atmosphere =
        QuantizedAtmosphere::from_raw(1.0, 0.0, [0.02, 0.03, 0.05], [0.5, 0.5, 0.5], 0.25, false);
    let mut fog_color = vec![0u8; 16 * 16 * 4];
    let mut fog_depth = vec![0u8; 16 * 16 * 4];
    let mut fog_water = vec![0u8; 16 * 16 * 4];
    assert!(render_scene(
        &fog_cam,
        &surfaces,
        &[],
        Arc::new(atlas.to_vec()),
        &mut fog_color,
        &mut fog_depth,
        &mut fog_water,
        &mut scratch,
    ));
    let expected_water_fog_r = ((1.0 - (-2.0_f32 * 0.25).exp()) * 0.5 * 255.0).round() as i32;
    assert!(
        (i32::from(fog_water[0]) - expected_water_fog_r).abs() <= 2,
        "water overlay should be fogged at water distance (2.0), expected r~{expected_water_fog_r}, got {:?}",
        &fog_water[0..4]
    );
}

#[test]
fn far_tile_renders_behind_near_terrain_and_depth_roundtrips() {
    let far_quad = FarQuad {
        x: -4,
        z: -4,
        y: -2,
        w: 8,
        d: 8,
        face: LodFace::Top,
        material: blocks::GRASS,
        shade: 255,
    };
    let tile = super::super::far::FarTileBuffer::from_quads([0.0, 0.0, 0.0], &[far_quad]);
    let mut cam = camera(16);
    cam.eye = [0.0, 1.0, 0.0];
    cam.view = [[1., 0., 0., 0.], [0., 0., -1., 0.], [0., 1., 0., -1.]];
    let mut out = [[0.0; 4]; 256];
    render_with_far(&cam, &[], &[&tile], &[255; ATLAS_LAYER_BYTES], &mut out);
    assert!(out.iter().any(|p| p[3] > 0.0 && p[1] > p[0]));

    for d in [0.0005_f32, 0.003125, 0.05, 0.25, 0.9] {
        let enc = color::encode_quarter_power_depth_rg8(d);
        let dec = color::decode_quarter_power_depth_rg8(enc);
        assert!((dec - d).abs() < 0.001, "d={d} dec={dec}");
    }
}

#[test]
fn single_and_parallel_strips_match_and_fog_fades_toward_fog_color() {
    const QUAD_DISTANCE: f32 = 4.0;
    const MAX_FOG_DENSITY: f32 = 0.25;

    let mut atlas = [0u8; ATLAS_LAYER_BYTES];
    for p in atlas.chunks_exact_mut(4) {
        p.copy_from_slice(&[20, 20, 20, 255]);
    }
    let faces = [quad(QUAD_DISTANCE, 0)];
    let surfaces = [solid(&faces)];
    let mut cam = camera(48);
    cam.atmosphere = QuantizedAtmosphere::from_raw(
        1.0,
        0.0,
        [0.4, 0.7, 0.9],
        [0.8, 0.9, 1.0],
        MAX_FOG_DENSITY,
        false,
    );

    let (mut c1, mut d1, mut w1) = (
        vec![0u8; 48 * 48 * 4],
        vec![0u8; 48 * 48 * 4],
        vec![0u8; 48 * 48 * 4],
    );
    let (mut c4, mut d4, mut w4) = (
        vec![0u8; 48 * 48 * 4],
        vec![0u8; 48 * 48 * 4],
        vec![0u8; 48 * 48 * 4],
    );
    let atlas_arc = Arc::new(atlas.to_vec());
    assert!(!render_scene(
        &cam,
        &surfaces,
        &[],
        Arc::clone(&atlas_arc),
        &mut c1,
        &mut d1,
        &mut w1,
        &mut Scratch::with_threads(1),
    ));
    assert!(!render_scene(
        &cam,
        &surfaces,
        &[],
        atlas_arc,
        &mut c4,
        &mut d4,
        &mut w4,
        &mut Scratch::with_threads(4),
    ));
    assert_eq!(c1, c4);
    assert_eq!(d1, d4);
    assert_eq!([d1[2], d1[3]], [0, 0]);
    let expected_blue = ((1.0 - (-(QUAD_DISTANCE * MAX_FOG_DENSITY)).exp()) * 255.0).round() as i32;
    assert!(
        (i32::from(c1[2]) - expected_blue).abs() <= 2,
        "expected fogged blue channel near {expected_blue}, got {:?}",
        &c1[0..4]
    );
}

#[test]
fn sliver_triangle_does_not_extrapolate_depth_or_crash() {
    let mut sliver = quad(2.0, 0);
    sliver.corners[1].position[1] = sliver.corners[0].position[1] + 1e-7;
    sliver.corners[2].position[1] = sliver.corners[0].position[1] + 1e-7;
    let mut out = [[0.0; 4]; 16];
    render(
        &camera(4),
        &[solid(&[sliver])],
        &[255; ATLAS_LAYER_BYTES],
        &mut out,
    );
    assert!(out.iter().all(|p| p[3] >= 0.0 && p[3] <= 1.0));
}

#[test]
fn inline_rounding_and_log2_match_std_math() {
    for value in [
        -1e20_f32,
        -2_147_483_904.0,
        -16.25,
        -1.0,
        -0.0,
        0.0,
        1.0,
        15.9999,
        1e20,
        f32::NAN,
    ] {
        assert_eq!(sample::floor_i32(value), value.floor() as i32, "{value}");
    }
    for value in [
        f64::NEG_INFINITY,
        -1.0,
        0.0,
        1e-9,
        1.0,
        449.000_001,
        450.5,
        f64::NAN,
    ] {
        assert_eq!(
            sample::ceil_clamped_usize(value, 450),
            (value.ceil() as usize).min(450),
            "{value}"
        );
    }
    let log2_table = log2_lut();
    for step in 1..256 {
        let area = step as f32 + 0.375;
        let blended = sample::BlendedMipArea::try_new(area).expect("blended mip area");
        assert!((blended.log2(log2_table) - area.log2()).abs() < 1e-5);
    }
}

#[test]
fn waterlogged_sub_box_section_decodes_and_composites_opaque_and_water_pixels() {
    use std::num::NonZeroU64;
    use std::thread;
    use std::time::{Duration, Instant};

    use client::session::io::MemoryConnector;
    use client::{
        ClientConfig, ClientCore, ClientEndpoint, ClientIdentity, ClientLimits, ClientWorkBudget,
        ConnectorRegistry, Endpoint, FamilyOperation, FamilyRecords, PreparedGeometry, SectionKey,
        StdMonotonicClock, TerrainKey,
    };
    use domain::blocks::{BlockId, BlockState, ChestType, HorizontalFacing, SlabType};
    use domain::{
        BiomeId, ChunkPos, ChunkSnapshot, ChunkSnapshotParts, Dimension, Event, PalettedSection,
        PlayerId,
    };
    use protocol::{LoginStart, LoginSuccess, ProtocolCodec, ServerPacket};

    use crate::quad_decode::{SectionQuadBatch, SubBoxQuad, WATER_MATERIAL, decode_section_batch};

    let limits = ClientLimits::try_new().unwrap();
    let connector_id = NonZeroU64::new(1).unwrap();
    let (connector, peer) = MemoryConnector::pair(limits, connector_id);
    let mut connectors = ConnectorRegistry::new();
    connectors.register(connector_id, connector).unwrap();
    let config = ClientConfig::try_new(
        limits,
        Duration::from_secs(5),
        Duration::from_secs(10),
        Arc::new(StdMonotonicClock),
        Arc::new(connectors),
    )
    .unwrap();
    let mut core = ClientCore::new(config).unwrap();
    let player =
        PlayerId::try_from_bytes([0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 2]).unwrap();
    let identity =
        ClientIdentity::try_new(LoginStart::new(player, "waterlog", 2).unwrap()).unwrap();
    let epoch = core
        .connect(Endpoint::Memory { connector_id }, identity)
        .unwrap();
    peer.drain_sent();

    let mut codec = ProtocolCodec::new().unwrap();
    let mut wire = vec![0u8; 2 << 20];
    let mut feed = |packet: ServerPacket| {
        let len = codec.encode_server_into(&packet, &mut wire).unwrap();
        peer.feed(&protocol::write_frame(packet.key().id, &wire[..len]).unwrap())
            .unwrap();
    };
    feed(ServerPacket::LoginSuccess(LoginSuccess::new(player, 42)));

    let wl_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wl_chest = BlockState::chest(HorizontalFacing::South, ChestType::Single)
        .with_waterlogged(true)
        .unwrap()
        .id();

    let mut sections = Box::new(std::array::from_fn(|_| PalettedSection::single(0).unwrap()));
    let mut words = vec![0u64; 1024];
    let mut set_block = |x: usize, y: usize, z: usize, block: u16| {
        let index = (y * 16 + z) * 16 + x;
        let shift = (index % 4) * 15;
        words[index / 4] &= !(0x7FFF_u64 << shift);
        words[index / 4] |= u64::from(block) << shift;
    };
    set_block(8, 4, 8, wl_slab);
    set_block(10, 4, 8, wl_chest);
    sections[4] = PalettedSection::direct(words.into_boxed_slice()).unwrap();

    feed(
        ServerPacket::try_from(Event::ChunkSnapshot(
            ChunkSnapshot::try_new(ChunkSnapshotParts {
                dimension: Dimension::OVERWORLD,
                chunk: ChunkPos::new(0, 0),
                revision: 1,
                sections,
                biomes: domain::uniform_biome_column(BiomeId::PLAINS),
            })
            .unwrap(),
        ))
        .unwrap(),
    );
    feed(ServerPacket::PlayerState(
        protocol::PlayerState::new(
            1,
            0,
            Dimension::OVERWORLD,
            [9.5, 7.0, 8.5],
            [0.0; 3],
            0.0,
            0.0,
            true,
            true,
            false,
            false,
            protocol::BlockPos::ZERO,
            0.0,
            false,
            20,
            300,
            20,
            false,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        )
        .unwrap(),
    ));

    let target_key = TerrainKey::Section(SectionKey::try_new(ChunkPos::new(0, 0), 4).unwrap());
    let deadline = Instant::now() + Duration::from_secs(20);
    let resource_key = loop {
        assert!(Instant::now() < deadline, "section 4 was never prepared");
        core.step(epoch, ClientWorkBudget::try_new(8, 8).unwrap())
            .unwrap();
        let snap = core.snapshot(epoch).unwrap();
        if let Some(key) = snap
            .families()
            .iter()
            .find_map(|family| match family.records() {
                FamilyRecords::Terrain(records) => records.iter().find_map(|record| {
                    (*record.key() == target_key
                        && record.header().operation() == FamilyOperation::Upsert)
                        .then_some(record.resource().copied())
                        .flatten()
                }),
                _ => None,
            })
        {
            break key;
        }
        thread::sleep(Duration::from_millis(1));
    };

    let geometry = core.prepared_resource(&resource_key).unwrap();
    let PreparedGeometry::Near(quads) = geometry.as_ref() else {
        panic!("expected near geometry");
    };
    let mut batch = SectionQuadBatch::default();
    for q in quads {
        if let Some(bounds) = q.sub_bounds() {
            batch.sub_boxes.push(SubBoxQuad {
                x: q.x(),
                y: q.y(),
                z: q.z(),
                face: q.face(),
                material: q.material(),
                ao: q.ao(),
                light: q.light(),
                bounds,
            });
        } else {
            batch.packed.push(q.packed());
        }
    }
    assert!(
        !batch.sub_boxes.is_empty(),
        "expected waterlogged sub-boxes"
    );
    assert!(!batch.packed.is_empty(), "expected water overlay quads");

    let decoded = decode_section_batch(&batch).expect("waterlogged batch must decode");
    assert!(!decoded.opaque.vertices.is_empty());
    assert!(!decoded.water.vertices.is_empty());
    assert!(
        decoded
            .water
            .vertices
            .iter()
            .all(|v| v.layer == WATER_MATERIAL)
    );
    assert!(decoded.opaque.vertices.iter().any(|v| v.layer == 20));
    assert!(decoded.opaque.vertices.iter().any(|v| v.layer == 10));

    let to_quads =
        |surface: &crate::quad_decode::SurfaceGeometry, double_sided: bool| -> Vec<Quad> {
            surface
                .vertices
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .map(|(idx, chunk)| {
                    Quad::from_vertices(chunk, surface.faces.get(idx).copied(), double_sided)
                })
                .collect()
        };
    let opaque_quads = to_quads(&decoded.opaque, false);
    let water_quads = to_quads(&decoded.water, true);
    let surfaces = [
        Surface {
            origin: [0.0, 0.0, 0.0],
            bounds: None,
            quads: &opaque_quads,
            kind: SurfaceKind::Opaque,
        },
        Surface {
            origin: [0.0, 0.0, 0.0],
            bounds: None,
            quads: &water_quads,
            kind: SurfaceKind::Water,
        },
    ];

    let layer_count = usize::from(WATER_MATERIAL) + 1;
    let mut atlas = vec![0u8; layer_count * ATLAS_LAYER_BYTES];
    for layer in 0..layer_count {
        let pixel = if layer == usize::from(WATER_MATERIAL) {
            [20, 80, 240, 160]
        } else {
            [220, 110, 30, 255]
        };
        let slice = &mut atlas[layer * ATLAS_LAYER_BYTES..(layer + 1) * ATLAS_LAYER_BYTES];
        for p in slice.chunks_exact_mut(4) {
            p.copy_from_slice(&pixel);
        }
    }

    let size = 32usize;
    let mut cam = camera(size);
    cam.eye = [9.5, 7.5, 8.5];
    cam.view = [
        [1.0, 0.0, 0.0, -9.5],
        [0.0, 0.0, -1.0, 8.5],
        [0.0, 1.0, 0.0, -7.5],
    ];

    let mut color = vec![0u8; size * size * 4];
    let mut depth = vec![0u8; size * size * 4];
    let mut water = vec![0u8; size * size * 4];
    let mut scratch = Scratch::with_threads(2);
    let has_water = render_scene(
        &cam,
        &surfaces,
        &[],
        Arc::new(atlas),
        &mut color,
        &mut depth,
        &mut water,
        &mut scratch,
    );
    assert!(has_water);

    let mut composited = 0usize;
    for i in 0..(size * size) {
        let base = i * 4;
        let opaque_d = color::decode_quarter_power_depth_rg8([depth[base], depth[base + 1]]);
        let water_d = color::decode_quarter_power_depth_rg8([depth[base + 2], depth[base + 3]]);
        if opaque_d > 0.0 && water_d > opaque_d {
            assert!(
                water[base + 2] > 80 && water[base + 3] > 100,
                "water overlay pixel {i} missing blue/alpha: {:?}",
                &water[base..base + 4]
            );
            assert!(
                color[base] > 30 && color[base + 2] > 80,
                "composited pixel {i} should blend opaque red and water blue: {:?}",
                &color[base..base + 4]
            );
            composited += 1;
        }
    }
    assert!(
        composited >= 16,
        "expected >= 16 composited waterlogged sub-box pixels, got {composited}"
    );
}
