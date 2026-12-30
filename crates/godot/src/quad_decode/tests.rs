use super::geometry::{face_shade, hemi_factor};
use super::{
    BED_MATERIAL_FIRST, BED_MATERIAL_LAST, CUTOUT_MATERIAL_GLASS, CUTOUT_MATERIAL_LEAVES,
    CUTOUT_MATERIAL_LEAVES_FIRST, CUTOUT_MATERIAL_LEAVES_LAST, DOOR_MATERIAL, DecodedQuad,
    FARMLAND_MATERIAL_FIRST, FARMLAND_MATERIAL_LAST, Face, PLANT_MATERIAL_FIRE,
    PLANT_MATERIAL_FIRST, PLANT_MATERIAL_FLORA_FIRST, PLANT_MATERIAL_FLORA_LAST,
    PLANT_MATERIAL_LAST, PLANT_MATERIAL_SAPLING, PLANT_MATERIAL_SHORT_GRASS,
    PLANT_MATERIAL_SOUL_FIRE, PLANT_RESERVED_MASK, QUAD_BYTES, QUAD_INDICES, QuadClass,
    REDSTONE_TORCH_MATERIAL, REDSTONE_TORCH_OFF_MATERIAL, SHIFT_AO, SHIFT_CORNER2, SHIFT_CORNER3,
    SHIFT_FACE, SHIFT_H, SHIFT_LIGHT, SHIFT_MAT, SHIFT_W, SHIFT_X, SHIFT_Y, SHIFT_Z,
    SOUL_TORCH_MATERIAL, Shape, TORCH_MATERIAL, TestQuad, WATER_MATERIAL, classify,
    corner_height_material, cutout_material, decode_quad, decode_section, expand, plant_material,
};
use crate::abi;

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
fn quad_decode_pins_corner_height_material_gates() {
    assert_eq!(FARMLAND_MATERIAL_FIRST, 29);
    assert_eq!(FARMLAND_MATERIAL_LAST, 30);
    assert_eq!(TORCH_MATERIAL, 59);
    assert_eq!(REDSTONE_TORCH_MATERIAL, 459);
    assert_eq!(REDSTONE_TORCH_OFF_MATERIAL, 460);
    assert_eq!(SOUL_TORCH_MATERIAL, 463);
    assert_eq!(BED_MATERIAL_FIRST, 60);
    assert_eq!(BED_MATERIAL_LAST, 67);
    assert!(corner_height_material(FARMLAND_MATERIAL_FIRST));
    assert!(corner_height_material(FARMLAND_MATERIAL_LAST));
    assert!(corner_height_material(TORCH_MATERIAL));
    assert!(corner_height_material(REDSTONE_TORCH_MATERIAL));
    assert!(corner_height_material(REDSTONE_TORCH_OFF_MATERIAL));
    assert!(corner_height_material(SOUL_TORCH_MATERIAL));
    assert!(corner_height_material(BED_MATERIAL_FIRST));
    assert!(corner_height_material(BED_MATERIAL_LAST));
    assert!(!corner_height_material(0));
    assert!(!corner_height_material(DOOR_MATERIAL));
}

#[test]
fn quad_decode_pins_shading_factors() {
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
    assert!(cutout_material(REDSTONE_TORCH_MATERIAL));
    assert!(cutout_material(REDSTONE_TORCH_OFF_MATERIAL));
    assert!(cutout_material(SOUL_TORCH_MATERIAL));
    assert!(cutout_material(PLANT_MATERIAL_FIRST));
    assert!(cutout_material(PLANT_MATERIAL_LAST));
    assert!(cutout_material(PLANT_MATERIAL_SHORT_GRASS));
    assert!(cutout_material(PLANT_MATERIAL_SAPLING));
    assert!(!cutout_material(DOOR_MATERIAL));
    assert!(!cutout_material(WATER_MATERIAL));
    assert!(!cutout_material(0));

    assert_eq!(QUAD_INDICES, [0, 1, 2, 0, 2, 3]);
    assert_eq!(abi::MAX_SECTION_MESH_QUADS, 6 * 16 * 16 * 16);
    assert_eq!(abi::MAX_WORLD_BATCH_QUADS, 4 * 1024 * 1024 / 8);
}

#[test]
fn quad_decode_decodes_one_merged_quad_bit_exactly() {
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

#[test]
fn quad_decode_expands_every_axial_face() {
    let cases: [(u8, PositionTable, f32, UvTable); 6] = [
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
        let section = decode_section(&[front.pack(), back.pack()]).unwrap();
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

#[test]
fn quad_decode_classifies_material_combinations() {
    let opaque = decoded(TestQuad {
        material: 0,
        ..TestQuad::default()
    });
    assert_eq!(classify(&opaque), QuadClass::Opaque);
    let door = decoded(TestQuad {
        material: DOOR_MATERIAL,
        ..TestQuad::default()
    });
    assert_eq!(classify(&door), QuadClass::Opaque);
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
        assert_eq!(classify(&cutout), QuadClass::Cutout, "material {material}");
    }
    let surface = decoded(TestQuad {
        material: WATER_MATERIAL,
        corners: [15, 15, 15, 15],
        ..TestQuad::default()
    });
    assert_eq!(classify(&surface), QuadClass::Water);
}

#[test]
fn quad_decode_splits_mixed_section_payload_by_material() {
    let terrain = TestQuad {
        material: 0,
        ..TestQuad::default()
    }
    .pack();
    let cutout = TestQuad {
        material: CUTOUT_MATERIAL_LEAVES,
        w: 3,
        h: 2,
        ..TestQuad::default()
    }
    .pack();
    let water = TestQuad {
        material: WATER_MATERIAL,
        corners: [8, 8, 8, 8],
        ..TestQuad::default()
    }
    .pack();
    let geometry = decode_section(&[terrain, cutout, water]).expect("mixed payload must decode");
    assert_eq!(geometry.opaque.vertices.len(), 4);
    assert_eq!(geometry.opaque.indices, QUAD_INDICES);
    assert_eq!(geometry.cutout.vertices.len(), 4);
    assert_eq!(geometry.cutout.indices, QUAD_INDICES);
    assert_eq!(geometry.water.vertices.len(), 4);
    assert_eq!(geometry.water.indices, QUAD_INDICES);

    let water_only = decode_section(&[water, water]).expect("water-only payload must decode");
    assert_eq!(water_only.water.vertices.len(), 8);
    assert_eq!(
        water_only.water.indices,
        [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]
    );
    assert!(water_only.opaque.vertices.is_empty());
    assert!(water_only.cutout.vertices.is_empty());
}

#[test]
fn quad_decode_decodes_a_maximum_section() {
    let quads = vec![TestQuad::default().pack(); abi::MAX_SECTION_MESH_QUADS as usize];
    let geometry = decode_section(&quads).expect("a section at the frozen limit must decode");
    assert_eq!(
        geometry.opaque.vertices.len(),
        abi::MAX_SECTION_MESH_QUADS as usize * 4
    );
    let over = vec![0u64; abi::MAX_SECTION_MESH_QUADS as usize + 1];
    assert_eq!(decode_section(&over), Err(abi::STATUS_INTERNAL));
}

#[test]
fn quad_decode_decodes_a_maximum_world_batch() {
    let section: Vec<u64> = (0..128)
        .map(|index| {
            let material = match index % 4 {
                0 => 0,
                1 => CUTOUT_MATERIAL_LEAVES,
                2 => WATER_MATERIAL,
                _ => PLANT_MATERIAL_FIRST,
            };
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
    let mut expanded = 0usize;
    for _ in 0..4096 {
        let geometry = decode_section(&section).expect("section must decode");
        expanded += geometry.opaque.vertices.len()
            + geometry.cutout.vertices.len()
            + geometry.water.vertices.len();
        assert_eq!(geometry.water.vertices.len(), 32 * 4);
        assert_eq!(geometry.opaque.vertices.len(), 32 * 4);
        assert_eq!(geometry.cutout.vertices.len(), 64 * 4);
    }
    assert_eq!(expanded, 524_288 * 4);
}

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
fn quad_decode_classifies_multi_species_leaves_flora_and_opaque_blocks() {
    assert_eq!(
        (
            CUTOUT_MATERIAL_LEAVES_FIRST,
            CUTOUT_MATERIAL_LEAVES_LAST,
            PLANT_MATERIAL_FLORA_FIRST,
            PLANT_MATERIAL_FLORA_LAST,
        ),
        (222, 225, 226, 245)
    );

    for material in CUTOUT_MATERIAL_LEAVES_FIRST..=CUTOUT_MATERIAL_LEAVES_LAST {
        assert!(
            cutout_material(material),
            "leaves {material} must be cutout"
        );
        assert!(
            !plant_material(material),
            "leaves {material} must not be plant"
        );
        let quad = decoded(TestQuad {
            face: 3,
            material,
            ..TestQuad::default()
        });
        assert_eq!(classify(&quad), QuadClass::Cutout, "leaves {material}");
    }

    for material in PLANT_MATERIAL_FLORA_FIRST..=PLANT_MATERIAL_FLORA_LAST {
        assert!(plant_material(material), "flora {material} must be plant");
        assert!(cutout_material(material), "flora {material} must be cutout");
        for face in 0..6u8 {
            let axial = TestQuad {
                face,
                material,
                ..TestQuad::default()
            }
            .pack();
            assert_eq!(
                decode_quad(axial),
                Err(abi::STATUS_INTERNAL),
                "flora {material} on axial face {face}"
            );
        }
        for face in 6..8u8 {
            let quad = decoded(TestQuad {
                face,
                material,
                ..TestQuad::default()
            });
            assert_eq!(classify(&quad), QuadClass::Cutout, "flora {material}");
        }
    }

    for material in (204..=221).chain([246]) {
        assert!(
            !plant_material(material),
            "material {material} must not be plant"
        );
        assert!(
            !cutout_material(material),
            "material {material} must not be cutout"
        );
        let quad = decoded(TestQuad {
            face: 3,
            material,
            ..TestQuad::default()
        });
        assert_eq!(classify(&quad), QuadClass::Opaque, "material {material}");
    }

    assert_eq!(PLANT_MATERIAL_FIRE, 255);
    assert_eq!(PLANT_MATERIAL_SOUL_FIRE, 452);
    for material in [PLANT_MATERIAL_FIRE, PLANT_MATERIAL_SOUL_FIRE] {
        assert!(plant_material(material));
        assert!(cutout_material(material));
        for face in 0..6u8 {
            let axial = TestQuad {
                face,
                material,
                ..TestQuad::default()
            }
            .pack();
            assert_eq!(
                decode_quad(axial),
                Err(abi::STATUS_INTERNAL),
                "fire material {material} on axial face {face}"
            );
        }
        for face in 6..8u8 {
            let quad = decoded(TestQuad {
                face,
                material,
                ..TestQuad::default()
            });
            assert_eq!(
                classify(&quad),
                QuadClass::Cutout,
                "fire material {material} diagonal {face}"
            );
        }
    }
    for material in (250..=254u16).chain([453]) {
        assert!(!plant_material(material));
        assert!(!cutout_material(material));
        let quad = decoded(TestQuad {
            face: 3,
            material,
            ..TestQuad::default()
        });
        assert_eq!(classify(&quad), QuadClass::Opaque, "material {material}");
    }

    for material in [
        REDSTONE_TORCH_MATERIAL,
        REDSTONE_TORCH_OFF_MATERIAL,
        SOUL_TORCH_MATERIAL,
    ] {
        assert!(!plant_material(material));
        assert!(cutout_material(material));
        assert!(corner_height_material(material));
        let wall_torch = decoded(TestQuad {
            face: 5,
            material,
            corners: [0, 0, 14, 14],
            ..TestQuad::default()
        });
        assert_eq!(
            classify(&wall_torch),
            QuadClass::Cutout,
            "luminous torch {material}"
        );
    }
    for material in [461u16, 462, 464, 465, 466, 467, 468, 469, 470] {
        assert!(!plant_material(material));
        assert!(!cutout_material(material));
        assert!(!corner_height_material(material));
        let quad = decoded(TestQuad {
            face: 3,
            material,
            ..TestQuad::default()
        });
        assert_eq!(
            classify(&quad),
            QuadClass::Opaque,
            "luminous block {material}"
        );
    }
}

#[test]
fn quad_decode_rejects_a_whole_section_on_one_invalid_quad() {
    let good = TestQuad::default().pack();
    let bad = TestQuad::default().pack() | 1 << 63;
    assert_eq!(
        decode_section(&[good, bad, good]),
        Err(abi::STATUS_INTERNAL)
    );
    assert_eq!(decode_section(&[]), Err(abi::STATUS_INTERNAL));
}

#[test]
fn quad_decode_sub_boxes_expand_bounds_classify_arch_cutouts_and_reject_invalid() {
    use super::{
        CUTOUT_MATERIAL_ARCH_FIRST, CUTOUT_MATERIAL_ARCH_LAST, SUB_BOX_QUAD_BYTES,
        SectionQuadBatch, SubBoxQuad, decode_section_batch, decode_sub_box,
    };

    for material in CUTOUT_MATERIAL_ARCH_FIRST..=CUTOUT_MATERIAL_ARCH_LAST {
        assert!(!plant_material(material));
        assert!(cutout_material(material));
        let sub = SubBoxQuad {
            x: 2,
            y: 3,
            z: 4,
            face: 3,
            material,
            ao: 0,
            light: 0,
            bounds: [2, 4, 14, 12, 8],
        };
        let quad = decode_sub_box(sub).expect("valid sub-box must decode");
        assert_eq!(classify(&quad), QuadClass::Cutout);
        let expanded = expand(&quad);
        approx(expanded.vertices[0].position[1], 3.5);
        approx(expanded.vertices[0].position[2], 4.0 + 2.0 / 16.0);
        approx(expanded.vertices[0].position[0], 2.0 + 4.0 / 16.0);
        approx(expanded.vertices[2].position[2], 4.0 + 14.0 / 16.0);
        approx(expanded.vertices[2].position[0], 2.0 + 12.0 / 16.0);

        let batch = SectionQuadBatch {
            packed: vec![TestQuad::default().pack()],
            sub_boxes: vec![sub],
        };
        assert_eq!(batch.byte_len(), QUAD_BYTES + SUB_BOX_QUAD_BYTES);
        assert!(SUB_BOX_QUAD_BYTES > QUAD_BYTES);
        let geometry = decode_section_batch(&batch).expect("sub-box batch must decode");
        assert_eq!(geometry.cutout.vertices.len(), 4);
        assert_eq!(geometry.opaque.vertices.len(), 4);
        assert!(geometry.water.vertices.is_empty());
    }

    let valid = SubBoxQuad {
        x: 0,
        y: 0,
        z: 0,
        face: 3,
        material: 0,
        ao: 0,
        light: 0,
        bounds: [0, 0, 16, 16, 8],
    };
    for bad_bounds in [
        [8, 0, 8, 16, 16],
        [0, 10, 16, 10, 8],
        [0, 0, 17, 16, 8],
        [0, 0, 16, 17, 8],
        [0, 0, 16, 16, 17],
    ] {
        assert_eq!(
            decode_sub_box(SubBoxQuad {
                bounds: bad_bounds,
                ..valid
            }),
            Err(abi::STATUS_INTERNAL)
        );
    }
    for bad in [
        SubBoxQuad { face: 6, ..valid },
        SubBoxQuad { x: 16, ..valid },
        SubBoxQuad { y: 16, ..valid },
        SubBoxQuad { z: 16, ..valid },
        SubBoxQuad {
            material: PLANT_MATERIAL_FIRST,
            ..valid
        },
    ] {
        assert_eq!(decode_sub_box(bad), Err(abi::STATUS_INTERNAL));
    }
}
