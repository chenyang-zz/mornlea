use super::geometry::{face_shade, hemi_factor};
use super::{
    BED_MATERIAL_FIRST, BED_MATERIAL_LAST, CUTOUT_MATERIAL_GLASS, CUTOUT_MATERIAL_LEAVES,
    DOOR_MATERIAL, DecodedQuad, FARMLAND_MATERIAL_FIRST, FARMLAND_MATERIAL_LAST, Face,
    PLANT_MATERIAL_FIRST, PLANT_MATERIAL_LAST, PLANT_MATERIAL_SAPLING, PLANT_MATERIAL_SHORT_GRASS,
    PLANT_RESERVED_MASK, QUAD_BYTES, QUAD_INDICES, QuadClass, QuadStream, SHIFT_AO, SHIFT_CORNER2,
    SHIFT_CORNER3, SHIFT_FACE, SHIFT_H, SHIFT_LIGHT, SHIFT_MAT, SHIFT_W, SHIFT_X, SHIFT_Y, SHIFT_Z,
    Shape, TORCH_MATERIAL, TestQuad, WATER_MATERIAL, check_world_batch, classify,
    corner_height_material, cutout_material, decode_pilot_section, decode_quad, decode_section,
    expand, plant_material, stream_of,
};
use crate::abi;

const TERRAIN_WGSL: &str = include_str!("../../../client_legacy/shaders/terrain.wgsl");
const WATER_WGSL: &str = include_str!("../../../client_legacy/shaders/water.wgsl");
const RENDER_SETUP_RS: &str = include_str!("../../../client_legacy/src/render/setup.rs");

fn approx(got: f32, want: f32) {
    assert!(
        (got - want).abs() < 1e-6,
        "value {got:.9} is not within 1e-6 of {want:.9}"
    );
}

type PositionTable = [[f32; 3]; 4];
type UvTable = [[f32; 2]; 4];

fn decoded(test: TestQuad) -> DecodedQuad {
    decode_quad(test.pack()).expect("fixture quad must decode")
}

#[test]
fn quad_decode_pins_bit_layout_and_plant_sets() {
    assert_eq!(
        [
            SHIFT_X,
            SHIFT_Y,
            SHIFT_Z,
            SHIFT_W,
            SHIFT_H,
            SHIFT_FACE,
            SHIFT_MAT,
            SHIFT_AO,
            SHIFT_LIGHT,
            SHIFT_CORNER2,
            SHIFT_CORNER3,
        ],
        [0, 4, 8, 12, 16, 20, 23, 39, 47, 55, 59]
    );
    assert_eq!(PLANT_RESERVED_MASK, (0xFF << SHIFT_W) ^ (1 << SHIFT_W));
    assert_eq!(QUAD_BYTES, 8);
    assert_eq!(
        (
            PLANT_MATERIAL_FIRST,
            PLANT_MATERIAL_LAST,
            PLANT_MATERIAL_SHORT_GRASS,
            PLANT_MATERIAL_SAPLING,
            DOOR_MATERIAL,
            WATER_MATERIAL,
        ),
        (31, 54, 68, 164, 55, 28)
    );
    assert!(plant_material(PLANT_MATERIAL_FIRST));
    assert!(plant_material(PLANT_MATERIAL_LAST));
    assert!(!plant_material(PLANT_MATERIAL_FIRST - 1));
    assert!(!plant_material(PLANT_MATERIAL_LAST + 1));
    assert!(plant_material(PLANT_MATERIAL_SHORT_GRASS));
    assert!(plant_material(PLANT_MATERIAL_SAPLING));
    assert!(!plant_material(PLANT_MATERIAL_SAPLING - 1));
    assert!(!plant_material(PLANT_MATERIAL_SAPLING + 1));
}

#[test]
fn quad_decode_pins_the_shader_material_gates_against_terrain_wgsl() {
    assert!(TERRAIN_WGSL.contains("return mat >= 29u && mat <= 30u;"));
    assert!(TERRAIN_WGSL.contains("return mat == 59u;"));
    assert!(TERRAIN_WGSL.contains("return mat >= 60u && mat <= 67u;"));
    assert_eq!(FARMLAND_MATERIAL_FIRST, 29);
    assert_eq!(FARMLAND_MATERIAL_LAST, 30);
    assert_eq!(TORCH_MATERIAL, 59);
    assert_eq!(BED_MATERIAL_FIRST, 60);
    assert_eq!(BED_MATERIAL_LAST, 67);
    // The material routing vocabulary mirrors the shader's gates;
    // routing correctness itself is carried by the decode-time
    // corner-2 discriminator, so these sets exist to alarm on
    // cross-language layer drift, exactly as in the shader.
    assert!(corner_height_material(FARMLAND_MATERIAL_FIRST));
    assert!(corner_height_material(FARMLAND_MATERIAL_LAST));
    assert!(corner_height_material(TORCH_MATERIAL));
    assert!(corner_height_material(BED_MATERIAL_FIRST));
    assert!(corner_height_material(BED_MATERIAL_LAST));
    assert!(!corner_height_material(0));
    assert!(!corner_height_material(DOOR_MATERIAL));
    // The routing set is completed by the structural discriminator.
    assert!(TERRAIN_WGSL.contains("|| corner_height(lo, hi, 2u) != 0u) {"));
    // The expansion semantics mirrored below, pinned in place.
    assert!(TERRAIN_WGSL.contains("local = vec3f(px, y + cv[vi], z + s);"));
    assert!(TERRAIN_WGSL.contains("px = x + 1.0 - s;"));
    assert!(TERRAIN_WGSL.contains("uv = vec2f(world.x, -world.y);"));
    for shader in [TERRAIN_WGSL, WATER_WGSL] {
        assert!(shader.contains("local.y = y + (f32(raw) + 1.0) / 16.0;"));
        assert!(shader.contains("if (axis == 0u) { return vec2f(world.z, -world.y); }"));
        assert!(shader.contains("let ao_factor = 0.55 + 0.45 * (ao_level / 3.0);"));
        assert!(shader.contains("let sky = f32((light >> 4u) & 0xFu) / 15.0;"));
        assert!(shader.contains("let block = f32(light & 0xFu) / 15.0;"));
    }
}

#[test]
fn quad_decode_pins_shading_factors_against_the_shaders() {
    assert!(TERRAIN_WGSL.contains("case 3u: { return 1.00; }"));
    assert!(TERRAIN_WGSL.contains("case 2u: { return 0.50; }"));
    assert!(TERRAIN_WGSL.contains("case 0u, 1u: { return 0.68; }"));
    assert!(TERRAIN_WGSL.contains("case 6u, 7u: { return 1.00; }"));
    assert!(TERRAIN_WGSL.contains("default: { return 0.84; }"));
    assert!(TERRAIN_WGSL.contains("if (face >= 6u) { return 0.95; }"));
    assert!(TERRAIN_WGSL.contains("return mix(0.38, 1.0, ny * 0.5 + 0.5);"));
    for (face, shade, hemi) in [
        (Face::NegX, 0.68, 0.69),
        (Face::PosX, 0.68, 0.69),
        (Face::NegY, 0.50, 0.38),
        (Face::PosY, 1.00, 1.00),
        (Face::NegZ, 0.84, 0.69),
        (Face::PosZ, 0.84, 0.69),
        (Face::PlantDiagA, 1.00, 0.95),
        (Face::PlantDiagB, 1.00, 0.95),
    ] {
        approx(face_shade(face), shade);
        approx(hemi_factor(face), hemi);
    }
}

#[test]
fn quad_decode_pins_cutout_and_batch_limits() {
    assert!(cutout_material(CUTOUT_MATERIAL_LEAVES));
    assert!(cutout_material(CUTOUT_MATERIAL_GLASS));
    assert!(cutout_material(TORCH_MATERIAL));
    assert!(cutout_material(PLANT_MATERIAL_FIRST));
    assert!(cutout_material(PLANT_MATERIAL_LAST));
    assert!(cutout_material(PLANT_MATERIAL_SHORT_GRASS));
    assert!(cutout_material(PLANT_MATERIAL_SAPLING));
    assert!(!cutout_material(DOOR_MATERIAL));
    assert!(!cutout_material(WATER_MATERIAL));
    assert!(!cutout_material(0));

    assert!(RENDER_SETUP_RS.contains("u32s_to_bytes(&[0, 1, 2, 0, 2, 3])"));
    assert_eq!(QUAD_INDICES, [0, 1, 2, 0, 2, 3]);
    assert_eq!(abi::MAX_SECTION_MESH_QUADS, 6 * 16 * 16 * 16);
    assert_eq!(abi::MAX_WORLD_BATCH_OPERATIONS, 4096);
    assert_eq!(abi::MAX_WORLD_BATCH_QUADS, 4 * 1024 * 1024 / 8);
}

// ------------------------------------------------------------------
// Decode: layout round-trips and domain boundaries.
// ------------------------------------------------------------------

#[test]
fn quad_decode_decodes_one_merged_quad_bit_exactly() {
    // Hand-assembled word independent of the fixture packer, pinning
    // the whole layout in one place (mirrors the engine's own
    // `pack_matches_go_layout`).
    let want = 3u64
        | 4u64 << SHIFT_Y
        | 5u64 << SHIFT_Z
        | 5u64 << SHIFT_W
        | 6u64 << SHIFT_H
        | 3u64 << SHIFT_FACE
        | 0x1234u64 << SHIFT_MAT
        | 0xa5u64 << SHIFT_AO
        | 0xbcu64 << SHIFT_LIGHT;
    assert_eq!(
        TestQuad {
            x: 3,
            y: 4,
            z: 5,
            w: 6,
            h: 7,
            face: 3,
            material: 0x1234,
            ao: 0xa5,
            light: 0xbc,
            ..TestQuad::default()
        }
        .pack(),
        want
    );
    assert_eq!(
        decode_quad(want).expect("layout word must decode"),
        DecodedQuad {
            x: 3,
            y: 4,
            z: 5,
            face: Face::PosY,
            material: 0x1234,
            ao: 0xa5,
            light: 0xbc,
            shape: Shape::Merged { w: 6, h: 7 },
        }
    );
}

#[test]
fn quad_decode_decodes_the_atlas_layer_domain_boundaries() {
    // The material layer carries the full u16 domain; the quad
    // contract does not bound it by the atlas size. 65535 shares no
    // bit with the reserved bit 63.
    for material in [
        0u16,
        WATER_MATERIAL,
        FARMLAND_MATERIAL_FIRST,
        FARMLAND_MATERIAL_LAST,
        PLANT_MATERIAL_FIRST,
        PLANT_MATERIAL_LAST,
        DOOR_MATERIAL,
        TORCH_MATERIAL,
        BED_MATERIAL_FIRST,
        BED_MATERIAL_LAST,
        PLANT_MATERIAL_SHORT_GRASS,
        PLANT_MATERIAL_SAPLING,
        u16::MAX,
    ] {
        // Plant-set materials travel on a cross diagonal; the rest on
        // an axial face, exactly as the producer emits them.
        let face = if plant_material(material) { 6 } else { 3 };
        let quad = decoded(TestQuad {
            face,
            material,
            ..TestQuad::default()
        });
        assert_eq!(quad.material, material, "material {material}");
    }
}

#[test]
fn quad_decode_decodes_the_full_ao_and_light_domain() {
    for value in 0..=u8::MAX {
        let quad = decoded(TestQuad {
            face: 3,
            ao: value,
            light: value,
            ..TestQuad::default()
        });
        assert_eq!(quad.ao, value);
        assert_eq!(quad.light, value);
        let expanded = expand(&quad);
        for (index, vertex) in expanded.vertices.iter().enumerate() {
            let level = f32::from((value >> (index * 2)) & 0x3);
            approx(vertex.shade, 0.55 + 0.45 * (level / 3.0));
            assert_eq!(vertex.sky, value >> 4);
            assert_eq!(vertex.block, value & 0xF);
        }
    }
    // One patterned byte pins each two-bit slot and each nibble.
    let quad = decoded(TestQuad {
        face: 3,
        ao: 0xE4,
        light: 0xA5,
        ..TestQuad::default()
    });
    let expanded = expand(&quad);
    for (vertex, shade) in expanded.vertices.iter().zip([0.55, 0.70, 0.85, 1.00]) {
        approx(vertex.shade, shade);
    }
    assert_eq!(expanded.vertices[0].sky, 10);
    assert_eq!(expanded.vertices[0].block, 5);
}

// ------------------------------------------------------------------
// Expansion geometry: every face, hand-computed against the shaders.
// ------------------------------------------------------------------

#[test]
fn quad_decode_expands_every_axial_face() {
    // Merged quad x=2 y=3 z=5 w=4 h=6 on each axial face; the vertex
    // tables are hand-derived from terrain.wgsl's construction
    // (axis_vec / ua / va with the cu/cv corner table).
    let cases: [(u8, PositionTable, f32, UvTable); 6] = [
        // Face 0 (NegX): U along +Y scaled by w, V along +Z by h.
        (
            0,
            [
                [2.0, 3.0, 5.0],
                [2.0, 7.0, 5.0],
                [2.0, 7.0, 11.0],
                [2.0, 3.0, 11.0],
            ],
            0.68 * 0.69,
            [[5.0, -3.0], [5.0, -7.0], [11.0, -7.0], [11.0, -3.0]],
        ),
        (
            1,
            [
                [3.0, 3.0, 5.0],
                [3.0, 7.0, 5.0],
                [3.0, 7.0, 11.0],
                [3.0, 3.0, 11.0],
            ],
            0.68 * 0.69,
            [[5.0, -3.0], [5.0, -7.0], [11.0, -7.0], [11.0, -3.0]],
        ),
        // Face 2 (NegY): U along +Z scaled by w, V along +X by h.
        (
            2,
            [
                [2.0, 3.0, 5.0],
                [2.0, 3.0, 9.0],
                [8.0, 3.0, 9.0],
                [8.0, 3.0, 5.0],
            ],
            0.50 * 0.38,
            [[5.0, 2.0], [9.0, 2.0], [9.0, 8.0], [5.0, 8.0]],
        ),
        (
            3,
            [
                [2.0, 4.0, 5.0],
                [2.0, 4.0, 9.0],
                [8.0, 4.0, 9.0],
                [8.0, 4.0, 5.0],
            ],
            1.00,
            [[5.0, 2.0], [9.0, 2.0], [9.0, 8.0], [5.0, 8.0]],
        ),
        // Face 4 (NegZ): U along +X scaled by w, V along +Y by h.
        (
            4,
            [
                [2.0, 3.0, 5.0],
                [6.0, 3.0, 5.0],
                [6.0, 9.0, 5.0],
                [2.0, 9.0, 5.0],
            ],
            0.84 * 0.69,
            [[2.0, -3.0], [6.0, -3.0], [6.0, -9.0], [2.0, -9.0]],
        ),
        (
            5,
            [
                [2.0, 3.0, 6.0],
                [6.0, 3.0, 6.0],
                [6.0, 9.0, 6.0],
                [2.0, 9.0, 6.0],
            ],
            0.84 * 0.69,
            [[2.0, -3.0], [6.0, -3.0], [6.0, -9.0], [2.0, -9.0]],
        ),
    ];
    for (face, positions, shade, uvs) in cases {
        let quad = decoded(TestQuad {
            x: 2,
            y: 3,
            z: 5,
            w: 4,
            h: 6,
            face,
            material: 0,
            ..TestQuad::default()
        });
        let expanded = expand(&quad);
        for index in 0..4 {
            assert_eq!(
                expanded.vertices[index].position, positions[index],
                "face {face} vertex {index} position"
            );
            assert_eq!(
                expanded.vertices[index].uv, uvs[index],
                "face {face} vertex {index} uv"
            );
            approx(expanded.vertices[index].shade, shade * 0.55);
        }
    }
}

#[test]
fn quad_decode_expands_both_plant_diagonals_with_back_flags() {
    let cases: [(u8, PositionTable); 2] = [
        (
            6,
            [
                [2.0, 3.0, 5.0],
                [3.0, 3.0, 6.0],
                [3.0, 4.0, 6.0],
                [2.0, 4.0, 5.0],
            ],
        ),
        (
            7,
            [
                [3.0, 3.0, 5.0],
                [2.0, 3.0, 6.0],
                [2.0, 4.0, 6.0],
                [3.0, 4.0, 5.0],
            ],
        ),
    ];
    for (face, positions) in cases {
        let front = TestQuad {
            x: 2,
            y: 3,
            z: 5,
            face,
            material: PLANT_MATERIAL_FIRST,
            ao: 0xE4,
            light: 0xA5,
            ..TestQuad::default()
        };
        let back = TestQuad {
            back: true,
            ..front
        };
        let section = decode_pilot_section(&[front.pack(), back.pack()]).unwrap();
        assert_eq!(section.cutout.vertices.len(), 8);
        let (front, back) = section.cutout.vertices.split_at(4);
        assert_eq!(front, back, "face {face}");
        assert_eq!(section.cutout.indices, [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
        for ((vertex, want), ao) in front.iter().zip(positions).zip([0.55, 0.70, 0.85, 1.00]) {
            assert_eq!(vertex.position, want, "face {face} vertex");
            assert_eq!(vertex.uv[0], want[0], "diagonal u is the local x");
            assert_eq!(vertex.uv[1], -want[1], "diagonal v is the negated local y");
            assert_eq!(vertex.layer, PLANT_MATERIAL_FIRST);
            assert_eq!((vertex.sky, vertex.block), (10, 5));
            approx(vertex.shade, 0.95 * ao);
        }
    }
}

#[test]
fn quad_decode_expands_water_corner_heights() {
    // A water top face with four distinct raw heights: the axis-face
    // position is computed first, then each nonzero corner lifts the
    // vertex to y + (raw + 1) / 16. Real height (8+1)/16 etc. is
    // exact in f32, so equality pinning is safe.
    let quad = decoded(TestQuad {
        x: 1,
        y: 2,
        z: 3,
        face: 3,
        material: WATER_MATERIAL,
        corners: [8, 12, 10, 15],
        ..TestQuad::default()
    });
    assert_eq!(
        quad.shape,
        Shape::CornerHeights {
            corners: [8, 12, 10, 15]
        }
    );
    let expanded = expand(&quad);
    let positions: [[f32; 3]; 4] = [
        [1.0, 2.0 + 9.0 / 16.0, 3.0],
        [1.0, 2.0 + 13.0 / 16.0, 4.0],
        [2.0, 2.0 + 11.0 / 16.0, 4.0],
        [2.0, 3.0, 3.0],
    ];
    let uvs: [[f32; 2]; 4] = [[3.0, 1.0], [4.0, 1.0], [4.0, 2.0], [3.0, 2.0]];
    for index in 0..4 {
        assert_eq!(expanded.vertices[index].position, positions[index]);
        assert_eq!(expanded.vertices[index].uv, uvs[index]);
        approx(expanded.vertices[index].shade, 0.55);
        assert_eq!(expanded.vertices[index].layer, WATER_MATERIAL);
    }
}

#[test]
fn quad_decode_expands_a_side_face_with_base_and_lifted_corners() {
    // A wall-side corner-height quad (torch-slab shape): the two top
    // corners carry raw heights while the two base corners stay at
    // the block bottom, pinning the lift's selective application.
    let quad = decoded(TestQuad {
        x: 4,
        y: 6,
        z: 8,
        face: 5,
        material: TORCH_MATERIAL,
        corners: [0, 0, 14, 14],
        ..TestQuad::default()
    });
    let expanded = expand(&quad);
    let positions: [[f32; 3]; 4] = [
        [4.0, 6.0, 9.0],
        [5.0, 6.0, 9.0],
        [5.0, 6.0 + 15.0 / 16.0, 9.0],
        [4.0, 6.0 + 15.0 / 16.0, 9.0],
    ];
    let uvs: [[f32; 2]; 4] = [
        [4.0, -6.0],
        [5.0, -6.0],
        [5.0, -(6.0 + 15.0 / 16.0)],
        [4.0, -(6.0 + 15.0 / 16.0)],
    ];
    for index in 0..4 {
        assert_eq!(expanded.vertices[index].position, positions[index]);
        assert_eq!(expanded.vertices[index].uv, uvs[index]);
        approx(expanded.vertices[index].shade, 0.84 * 0.69 * 0.55);
    }
}

#[test]
fn quad_decode_expands_farmland_constant_corners() {
    // Farmland lifts all four corners of its top face to the same raw
    // 14 (real height 15/16, the collision-box height).
    let quad = decoded(TestQuad {
        x: 9,
        y: 1,
        z: 2,
        face: 3,
        material: FARMLAND_MATERIAL_FIRST,
        corners: [14, 14, 14, 14],
        ..TestQuad::default()
    });
    let expanded = expand(&quad);
    let positions: PositionTable = [
        [9.0, 1.0 + 15.0 / 16.0, 2.0],
        [9.0, 1.0 + 15.0 / 16.0, 3.0],
        [10.0, 1.0 + 15.0 / 16.0, 3.0],
        [10.0, 1.0 + 15.0 / 16.0, 2.0],
    ];
    for (vertex, want) in expanded.vertices.iter().zip(positions) {
        assert_eq!(vertex.position, want);
    }
    // The wet variant takes the same corner path.
    assert_eq!(
        decoded(TestQuad {
            material: FARMLAND_MATERIAL_LAST,
            corners: [14, 14, 14, 14],
            ..TestQuad::default()
        })
        .shape,
        Shape::CornerHeights {
            corners: [14, 14, 14, 14]
        }
    );
}

#[test]
fn quad_decode_routes_structural_corner_heights_outside_the_material_sets() {
    // Bed side boards read the oak-planks layer the registry shares
    // with full blocks: the material gate cannot catch them, and the
    // corner-2 structural discriminator must. The geometry is the
    // 1x1 corner-height expansion, not a merged slab.
    let quad = decoded(TestQuad {
        x: 0,
        y: 0,
        z: 0,
        face: 3,
        material: 20,
        corners: [8, 8, 8, 8],
        ..TestQuad::default()
    });
    assert_eq!(
        quad.shape,
        Shape::CornerHeights {
            corners: [8, 8, 8, 8]
        }
    );
    let expanded = expand(&quad);
    for vertex in expanded.vertices {
        assert_eq!(vertex.position[1], 9.0 / 16.0);
    }
    // The bed surface layers route by material into the same path.
    assert_eq!(
        decoded(TestQuad {
            material: BED_MATERIAL_FIRST,
            corners: [8, 8, 8, 8],
            ..TestQuad::default()
        })
        .shape,
        Shape::CornerHeights {
            corners: [8, 8, 8, 8]
        }
    );
}

#[test]
fn quad_decode_keeps_merged_width_and_height_semantics() {
    // A 16x16 merged quad must not be mistaken for corner heights:
    // bits 12..19 read as w-1/h-1 with the corner-2 bits staying 0.
    let quad = decoded(TestQuad {
        w: 16,
        h: 16,
        face: 3,
        material: 0,
        ..TestQuad::default()
    });
    assert_eq!(quad.shape, Shape::Merged { w: 16, h: 16 });
    let expanded = expand(&quad);
    assert_eq!(
        expanded.vertices[2].position,
        [16.0, 1.0, 16.0],
        "the far corner of a 16x16 top face spans the section"
    );
}

// ------------------------------------------------------------------
// Classification and stream routing.
// ------------------------------------------------------------------

#[test]
fn quad_decode_classifies_stream_and_material_combinations() {
    let opaque = decoded(TestQuad {
        material: 0,
        ..TestQuad::default()
    });
    assert_eq!(classify(&opaque, QuadStream::Terrain), QuadClass::Opaque);
    // The door layer is named by the mesh contract but opaque.
    let door = decoded(TestQuad {
        material: DOOR_MATERIAL,
        ..TestQuad::default()
    });
    assert_eq!(classify(&door, QuadStream::Terrain), QuadClass::Opaque);
    for material in [
        CUTOUT_MATERIAL_LEAVES,
        CUTOUT_MATERIAL_GLASS,
        TORCH_MATERIAL,
        PLANT_MATERIAL_FIRST,
        PLANT_MATERIAL_SHORT_GRASS,
        PLANT_MATERIAL_SAPLING,
    ] {
        let cutout = decoded(TestQuad {
            material,
            face: if plant_material(material) { 6 } else { 3 },
            ..TestQuad::default()
        });
        assert_eq!(
            classify(&cutout, QuadStream::Terrain),
            QuadClass::Cutout,
            "material {material}"
        );
    }
    // Water comes from the stream origin, whatever the material.
    let surface = decoded(TestQuad {
        material: WATER_MATERIAL,
        corners: [15, 15, 15, 15],
        ..TestQuad::default()
    });
    assert_eq!(classify(&surface, QuadStream::Water), QuadClass::Water);
    // A water-layer quad on the terrain stream is a producer stream
    // violation that Go never re-validates; the decode classifies by
    // material set only, which yields opaque for the water layer.
    assert_eq!(classify(&surface, QuadStream::Terrain), QuadClass::Opaque);
}

#[test]
fn quad_decode_splits_the_combined_pilot_payload_by_material() {
    let terrain = TestQuad {
        material: 0,
        ..TestQuad::default()
    }
    .pack();
    let cutout = TestQuad {
        material: CUTOUT_MATERIAL_LEAVES,
        ..TestQuad::default()
    }
    .pack();
    let water = TestQuad {
        material: WATER_MATERIAL,
        corners: [8, 8, 8, 8],
        ..TestQuad::default()
    }
    .pack();
    assert_eq!(stream_of(terrain), QuadStream::Terrain);
    assert_eq!(stream_of(cutout), QuadStream::Terrain);
    assert_eq!(stream_of(water), QuadStream::Water);
    let geometry =
        decode_pilot_section(&[terrain, cutout, water]).expect("mixed payload must decode");
    assert_eq!(geometry.opaque.vertices.len(), 4);
    assert_eq!(geometry.opaque.indices, QUAD_INDICES);
    assert_eq!(geometry.cutout.vertices.len(), 4);
    assert_eq!(geometry.cutout.indices, QUAD_INDICES);
    assert_eq!(geometry.water.vertices.len(), 4);
    assert_eq!(geometry.water.indices, QUAD_INDICES);
}

#[test]
fn quad_decode_decodes_sections_per_stream() {
    let stone = TestQuad::default().pack();
    let leaves = TestQuad {
        material: CUTOUT_MATERIAL_LEAVES,
        w: 3,
        h: 2,
        ..TestQuad::default()
    }
    .pack();
    let geometry =
        decode_section(QuadStream::Terrain, &[stone, leaves]).expect("terrain stream must decode");
    assert_eq!(geometry.opaque.vertices.len(), 4);
    assert_eq!(geometry.cutout.vertices.len(), 4);
    assert!(geometry.water.vertices.is_empty());
    // Indices restart per surface class.
    assert_eq!(geometry.opaque.indices, QUAD_INDICES);
    assert_eq!(geometry.cutout.indices, QUAD_INDICES);

    let water = TestQuad {
        material: WATER_MATERIAL,
        corners: [7, 9, 11, 13],
        ..TestQuad::default()
    }
    .pack();
    let water_geometry =
        decode_section(QuadStream::Water, &[water, water]).expect("water stream must decode");
    assert_eq!(water_geometry.water.vertices.len(), 8);
    assert_eq!(
        water_geometry.water.indices,
        [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]
    );
    assert!(water_geometry.opaque.vertices.is_empty());
}

// ------------------------------------------------------------------
// Frozen-limit batch decode.
// ------------------------------------------------------------------

#[test]
fn quad_decode_decodes_a_maximum_section() {
    // The mesher worst case: six faces over 4096 blocks.
    let quads = vec![TestQuad::default().pack(); abi::MAX_SECTION_MESH_QUADS as usize];
    let geometry = decode_section(QuadStream::Terrain, &quads)
        .expect("a section at the frozen limit must decode");
    assert_eq!(
        geometry.opaque.vertices.len(),
        abi::MAX_SECTION_MESH_QUADS as usize * 4
    );
    // One quad past the limit is a contract violation.
    let over = vec![0u64; abi::MAX_SECTION_MESH_QUADS as usize + 1];
    assert_eq!(
        decode_section(QuadStream::Terrain, &over),
        Err(abi::STATUS_INTERNAL)
    );
}

#[test]
fn quad_decode_decodes_a_maximum_world_batch() {
    // 4096 sections carrying 128 quads each: the operation and packed
    // quad totals sit exactly on the frozen batch limits. Geometry is
    // held one section at a time, matching the worker's bounded
    // per-section expansion budget.
    let section: Vec<u64> = (0..128)
        .map(|index| {
            let material = match index % 4 {
                0 => 0,
                1 => CUTOUT_MATERIAL_LEAVES,
                2 => WATER_MATERIAL,
                _ => PLANT_MATERIAL_FIRST,
            };
            // Plant-set materials only ever travel on the cross
            // diagonals, exactly as the producer packs them.
            let face = if plant_material(material) {
                6 + (index % 2) as u8
            } else {
                (index % 6) as u8
            };
            TestQuad {
                x: (index % 16) as u8,
                y: ((index / 16) % 16) as u8,
                z: 0,
                w: ((index % 15) + 1) as u8,
                h: ((index % 13) + 1) as u8,
                face,
                material,
                ..TestQuad::default()
            }
            .pack()
        })
        .collect();
    let packed = section.clone();
    let terrain: Vec<u64> = packed
        .iter()
        .copied()
        .filter(|packed| stream_of(*packed) == QuadStream::Terrain)
        .collect();
    let water: Vec<u64> = packed
        .iter()
        .copied()
        .filter(|packed| stream_of(*packed) == QuadStream::Water)
        .collect();
    assert_eq!(
        check_world_batch(4096, 4096 * 128),
        Ok(()),
        "a batch exactly on both limits must pass"
    );
    let mut expanded = 0usize;
    for _ in 0..4096 {
        let geometry = decode_pilot_section(&section).expect("section must decode");
        expanded += geometry.opaque.vertices.len()
            + geometry.cutout.vertices.len()
            + geometry.water.vertices.len();
        assert_eq!(geometry.water.vertices.len(), water.len() * 4);
        assert_eq!(
            geometry.opaque.vertices.len() + geometry.cutout.vertices.len(),
            terrain.len() * 4
        );
    }
    assert_eq!(expanded, 524_288 * 4);
}

#[test]
fn quad_decode_rejects_batches_outside_the_frozen_limits() {
    assert_eq!(check_world_batch(0, 1), Err(abi::STATUS_INTERNAL));
    assert_eq!(
        check_world_batch(abi::MAX_WORLD_BATCH_OPERATIONS as usize + 1, 1),
        Err(abi::STATUS_INTERNAL)
    );
    assert_eq!(
        check_world_batch(1, abi::MAX_WORLD_BATCH_QUADS as usize + 1),
        Err(abi::STATUS_INTERNAL)
    );
    assert_eq!(
        check_world_batch(
            abi::MAX_WORLD_BATCH_OPERATIONS as usize,
            abi::MAX_WORLD_BATCH_QUADS as usize
        ),
        Ok(())
    );
}

// ------------------------------------------------------------------
// Fail-closed rejection of contract-forbidden bits.
// ------------------------------------------------------------------

#[test]
fn quad_decode_rejects_the_reserved_bit_63() {
    let valid = TestQuad::default().pack();
    assert_eq!(valid >> 63, 0);
    assert_eq!(decode_quad(valid), Ok(decoded(TestQuad::default())));
    assert_eq!(
        decode_quad(valid | 1 << 63),
        Err(abi::STATUS_INTERNAL),
        "bit 63 must stay clear so the quad stays eight bytes"
    );
    // Corner 3's field tops out at bit 62; setting its high bit lands
    // exactly on the reserved bit.
    let corner = TestQuad {
        corners: [0, 0, 1, 8],
        ..TestQuad::default()
    }
    .pack();
    assert_eq!(decode_quad(corner | 1 << 63), Err(abi::STATUS_INTERNAL));
}

#[test]
fn quad_decode_rejects_plant_materials_on_axial_faces() {
    for material in [
        PLANT_MATERIAL_FIRST,
        PLANT_MATERIAL_LAST,
        PLANT_MATERIAL_SHORT_GRASS,
        PLANT_MATERIAL_SAPLING,
    ] {
        for face in 0..6u8 {
            let packed = TestQuad {
                face,
                material,
                w: 5,
                h: 4,
                ..TestQuad::default()
            }
            .pack();
            assert_eq!(
                decode_quad(packed),
                Err(abi::STATUS_INTERNAL),
                "plant material {material} on face {face}"
            );
        }
        // The same materials are legal on the cross diagonals.
        for face in 6..8u8 {
            let packed = TestQuad {
                face,
                material,
                ..TestQuad::default()
            }
            .pack();
            assert!(
                decode_quad(packed).is_ok(),
                "plant material {material} on face {face}"
            );
        }
    }
}

#[test]
fn quad_decode_rejects_nonzero_plant_reserved_bits() {
    for (face, material) in [(6, PLANT_MATERIAL_FIRST), (7, PLANT_MATERIAL_SAPLING)] {
        for back in [false, true] {
            let packed = TestQuad {
                face,
                back,
                material,
                ..TestQuad::default()
            }
            .pack();
            let quad = decode_quad(packed).expect("diagonal must decode");
            assert_eq!(quad.shape, Shape::PlantDiagonal);
            for bit in 13..20 {
                assert_eq!(
                    decode_quad(packed | 1 << bit),
                    Err(abi::STATUS_INTERNAL),
                    "face {face} back {back} plant reserved bit {bit}"
                );
            }
            assert_eq!(
                decode_quad(packed | 0xFF << SHIFT_CORNER2),
                Ok(quad),
                "face {face} back {back} with bits 55..62 set"
            );
        }
    }
}

#[test]
fn quad_decode_rejects_a_whole_section_on_one_invalid_quad() {
    let good = TestQuad::default().pack();
    let bad = TestQuad::default().pack() | 1 << 63;
    assert_eq!(
        decode_section(QuadStream::Terrain, &[good, bad, good]),
        Err(abi::STATUS_INTERNAL)
    );
    assert_eq!(
        decode_pilot_section(&[good, bad]),
        Err(abi::STATUS_INTERNAL)
    );
    // The empty payload is not a section: the presentation contract
    // requires a drop instead.
    assert_eq!(
        decode_section(QuadStream::Terrain, &[]),
        Err(abi::STATUS_INTERNAL)
    );
    assert_eq!(
        decode_section(QuadStream::Water, &[]),
        Err(abi::STATUS_INTERNAL)
    );
}
