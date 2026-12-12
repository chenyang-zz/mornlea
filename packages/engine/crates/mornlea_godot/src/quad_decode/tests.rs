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

const QUAD_GO: &str = include_str!("../../../../../client/mesh/quad.go");
const ASSETS_GO: &str = include_str!("../../../../../client/assets/blocks.go");
const POS_GO: &str = include_str!("../../../../../shared/core/pos.go");
const PRESENTATION_GO: &str = include_str!("../../../../../client/presentation/world.go");
const CORE_WORLD_GO: &str = include_str!("../../../../../client/cmd/mornlea-godot-core/world.go");
const SCHEDULER_GO: &str = include_str!("../../../../../client/render/section_scheduler.go");
const TERRAIN_WGSL: &str = include_str!("../../../mornlea_client/shaders/terrain.wgsl");
const WATER_WGSL: &str = include_str!("../../../mornlea_client/shaders/water.wgsl");
const CULL_WGSL: &str = include_str!("../../../mornlea_client/shaders/cull.wgsl");
const RENDER_SETUP_RS: &str = include_str!("../../../mornlea_client/src/render/setup.rs");

/// Parse one Go const declaration whose value is a decimal literal,
/// typed (`Name uint16 = 31`) or untyped (`shiftX = 0`). Mirrors the
/// `status_decode` source-parsing pattern.
fn go_const(source: &str, name: &str) -> u32 {
    for raw in source.lines() {
        let Some((head, tail)) = raw.split_once('=') else {
            continue;
        };
        let mut parts = head.trim().trim_start_matches("const").split_whitespace();
        if parts.next() != Some(name) {
            continue;
        }
        let digits: String = tail
            .trim()
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect();
        assert!(!digits.is_empty(), "Go const {name} carries no literal");
        return digits.parse().expect("decimal Go const value");
    }
    panic!("Go const {name} was not found");
}

/// Look up one material layer's value in the Go asset registry's
/// layer enumeration. The enumeration is a plain `iota` ladder from
/// `LayerStone`; every frozen terrain layer name is a bare member
/// before the first explicitly valued line, so the parser covers
/// exactly that prefix and stops at the first `=` line.
fn go_layer(source: &str, name: &str) -> u16 {
    let mut value: u16 = 1;
    let mut in_enum = false;
    for raw in source.lines() {
        let line = raw.trim();
        if !in_enum {
            if line.starts_with("LayerStone uint16 = iota") {
                // The seed line itself consumes iota value 0.
                in_enum = true;
                if name == "LayerStone" {
                    return 0;
                }
            }
            continue;
        }
        if line == ")" {
            break;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.contains('=') {
            // Explicitly valued members end the plain-iota prefix this
            // parser can evaluate.
            break;
        }
        let member = line.split_whitespace().next().expect("layer member");
        if member == name {
            return value;
        }
        value += 1;
    }
    panic!("layer {name} is not a plain member of the enumeration");
}

/// Collapse runs of whitespace so `contains` pins survive formatting.
fn normalized(source: &str) -> String {
    source.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn approx(got: f32, want: f32) {
    assert!(
        (got - want).abs() < 1e-6,
        "value {got:.9} is not within 1e-6 of {want:.9}"
    );
}

/// Hand-computed per-corner position and UV tables for the geometry
/// pinning tests.
type PositionTable = [[f32; 3]; 4];
type UvTable = [[f32; 2]; 4];

fn decoded(test: TestQuad) -> DecodedQuad {
    decode_quad(test.pack()).expect("fixture quad must decode")
}

// ------------------------------------------------------------------
// Source pins: bit layout, material sets, limits, and semantics.
// ------------------------------------------------------------------

#[test]
fn quad_decode_pins_the_bit_layout_against_quad_go() {
    for (name, value) in [
        ("shiftX", SHIFT_X),
        ("shiftY", SHIFT_Y),
        ("shiftZ", SHIFT_Z),
        ("shiftW", SHIFT_W),
        ("shiftH", SHIFT_H),
        ("shiftFace", SHIFT_FACE),
        ("shiftMat", SHIFT_MAT),
        ("shiftAO", SHIFT_AO),
        ("shiftLight", SHIFT_LIGHT),
        ("shiftCorner2", SHIFT_CORNER2),
        ("shiftCorner3", SHIFT_CORNER3),
    ] {
        assert_eq!(go_const(QUAD_GO, name), value, "bit offset {name}");
    }
    // The plant back flag borrows the width byte, and the reserved
    // mask is exactly the width byte minus that one bit.
    let quad_go = normalized(QUAD_GO);
    assert!(quad_go.contains("shiftPlantBack = shiftW"));
    assert!(quad_go.contains("plantReservedMask = 0xFF<<shiftW ^ 1<<shiftPlantBack"));
    assert_eq!(PLANT_RESERVED_MASK, 0xFF << SHIFT_W ^ 1 << SHIFT_W);
    // The packed element stays eight bytes on the wire.
    assert_eq!(QUAD_BYTES, 8);
    assert!(normalized(CORE_WORLD_GO).contains("packedQuads*8"));
}

#[test]
fn quad_decode_pins_the_plant_and_door_sets_against_quad_go() {
    for (name, value) in [
        ("PlantMaterialFirst", u32::from(PLANT_MATERIAL_FIRST)),
        ("PlantMaterialLast", u32::from(PLANT_MATERIAL_LAST)),
        (
            "PlantMaterialShortGrass",
            u32::from(PLANT_MATERIAL_SHORT_GRASS),
        ),
        ("PlantMaterialSapling", u32::from(PLANT_MATERIAL_SAPLING)),
        ("DoorMaterial", u32::from(DOOR_MATERIAL)),
    ] {
        assert_eq!(go_const(QUAD_GO, name), value, "material set {name}");
    }
    // The set is discontinuous: the crop range, then two discrete
    // points after the door, workbench, torch, and bed layers.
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
fn quad_decode_pins_layer_numbers_against_the_go_asset_registry() {
    for (name, value) in [
        ("LayerLeaves", u32::from(CUTOUT_MATERIAL_LEAVES)),
        ("LayerGlass", u32::from(CUTOUT_MATERIAL_GLASS)),
        ("LayerWater", u32::from(WATER_MATERIAL)),
        ("LayerFarmlandDry", u32::from(FARMLAND_MATERIAL_FIRST)),
        ("LayerFarmlandWet", u32::from(FARMLAND_MATERIAL_LAST)),
        ("LayerDoor", u32::from(DOOR_MATERIAL)),
        ("LayerTorch", u32::from(TORCH_MATERIAL)),
        ("LayerBedFootSouth", u32::from(BED_MATERIAL_FIRST)),
        ("LayerBedHeadEast", u32::from(BED_MATERIAL_LAST)),
        ("LayerShortGrass", u32::from(PLANT_MATERIAL_SHORT_GRASS)),
    ] {
        assert_eq!(u32::from(go_layer(ASSETS_GO, name)), value, "layer {name}");
    }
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
fn quad_decode_pins_the_cutout_set_against_the_go_registry() {
    // The Go registry owns the cutout classification for terrain
    // materials: exactly the layers `isCutoutLayer` lists that can
    // appear as quad materials are cutout here. The door layer is the
    // documented counter-example: it is named by the mesh contract but
    // its texture is fully opaque, so Go does not list it and this
    // decode classifies it as opaque.
    let assets = normalized(ASSETS_GO);
    for member in [
        "int(LayerLeaves)",
        "int(LayerGlass)",
        "int(LayerWheat0)",
        "int(LayerCarrot7)",
        "int(LayerTorch)",
        "int(LayerShortGrass)",
        "int(LayerSapling)",
    ] {
        assert!(assets.contains(member), "cutout set is missing {member}");
    }
    assert!(
        !assets.contains("int(LayerDoor)"),
        "the door layer is not a cutout material"
    );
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
}

#[test]
fn quad_decode_pins_the_water_split_against_the_go_scheduler() {
    // The producer's two-stream split is exactly the water layer: the
    // render scheduler routes on the material, and the pilot's
    // combined payload re-runs that same split with `stream_of`.
    assert!(SCHEDULER_GO.contains("q.Mat == assets.LayerWater"));
    assert_eq!(WATER_MATERIAL, 28);
}

#[test]
fn quad_decode_pins_winding_and_diagonal_normals_against_the_wgpu_client() {
    // The shared quad index buffer of the terrain and water passes
    // fixes the winding this expansion must reproduce.
    assert!(RENDER_SETUP_RS.contains("u32s_to_bytes(&[0, 1, 2, 0, 2, 3])"));
    assert_eq!(QUAD_INDICES, [0, 1, 2, 0, 2, 3]);
    // Cross-diagonal normals and the back-flag negation come from the
    // GPU cull pass, the only consumer of face normals today.
    assert!(CULL_WGSL.contains("var n = vec3f(1.0, 0.0, -1.0);"));
    assert!(CULL_WGSL.contains("n = vec3f(1.0, 0.0, 1.0);"));
    assert!(CULL_WGSL.contains("if (((lo >> 12u) & 1u) == 1u) {"));
}

#[test]
fn quad_decode_pins_the_frozen_batch_limits_against_presentation_go() {
    let presentation = normalized(PRESENTATION_GO);
    let core = normalized(POS_GO);
    assert!(presentation.contains("MaxSectionMeshQuads = 6 * core.BlocksPerSection"));
    assert!(core.contains("SectionSize = 16"));
    assert!(core.contains("BlocksPerSection = SectionSize * SectionSize * SectionSize"));
    assert_eq!(
        abi::MAX_SECTION_MESH_QUADS,
        6 * 16 * 16 * 16,
        "section quad limit must stay the mesher worst case"
    );
    assert_eq!(go_const(PRESENTATION_GO, "MaxWorldBatchOperations"), 4096);
    assert_eq!(abi::MAX_WORLD_BATCH_OPERATIONS, 4096);
    assert!(presentation.contains("MaxWorldBatchMeshBytes = 4 * 1024 * 1024"));
    assert!(presentation.contains("MaxWorldBatchPackedQuads = MaxWorldBatchMeshBytes / 8"));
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
            ao: value,
            light: value,
            ..TestQuad::default()
        });
        assert_eq!(quad.ao, value);
        assert_eq!(quad.light, value);
        let expanded = expand(&quad);
        for (index, vertex) in expanded.vertices.iter().enumerate() {
            let level = f32::from((value >> (index * 2)) & 0x3);
            approx(vertex.ao_factor, 0.55 + 0.45 * (level / 3.0));
            assert_eq!(vertex.sky, value >> 4);
            assert_eq!(vertex.block, value & 0xF);
        }
    }
    // One patterned byte pins each two-bit slot and each nibble.
    let quad = decoded(TestQuad {
        ao: 0xE4,
        light: 0xA5,
        ..TestQuad::default()
    });
    let expanded = expand(&quad);
    let levels: [f32; 4] = expanded.vertices.map(|vertex| vertex.ao_factor);
    approx(levels[0], 0.55);
    approx(levels[1], 0.55 + 0.45 * (1.0 / 3.0));
    approx(levels[2], 0.55 + 0.45 * (2.0 / 3.0));
    approx(levels[3], 1.00);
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
    let cases: [(u8, PositionTable, [f32; 3], UvTable); 6] = [
        // Face 0 (NegX): U along +Y scaled by w, V along +Z by h.
        (
            0,
            [
                [2.0, 3.0, 5.0],
                [2.0, 7.0, 5.0],
                [2.0, 7.0, 11.0],
                [2.0, 3.0, 11.0],
            ],
            [-1.0, 0.0, 0.0],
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
            [1.0, 0.0, 0.0],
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
            [0.0, -1.0, 0.0],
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
            [0.0, 1.0, 0.0],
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
            [0.0, 0.0, -1.0],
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
            [0.0, 0.0, 1.0],
            [[2.0, -3.0], [6.0, -3.0], [6.0, -9.0], [2.0, -9.0]],
        ),
    ];
    for (face, positions, normal, uvs) in cases {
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
                expanded.vertices[index].normal, normal,
                "face {face} vertex {index} normal"
            );
            assert_eq!(
                expanded.vertices[index].uv, uvs[index],
                "face {face} vertex {index} uv"
            );
            approx(
                expanded.vertices[index].shade,
                face_shade(quad.face) * expanded.vertices[index].ao_factor * hemi_factor(quad.face),
            );
        }
    }
}

#[test]
fn quad_decode_expands_both_plant_diagonals_with_back_flags() {
    // Diagonal A walks (x, z) -> (x+1, z+1); diagonal B walks
    // (x+1, z) -> (x, z+1); the back flag never changes geometry,
    // only the normal's sign. The diagonals' normals are the cull
    // pass's raw directions scaled to unit length.
    let unit = std::f32::consts::FRAC_1_SQRT_2;
    let cases: [(u8, bool, PositionTable, [f32; 3]); 4] = [
        (
            6,
            false,
            [
                [2.0, 3.0, 5.0],
                [3.0, 3.0, 6.0],
                [3.0, 4.0, 6.0],
                [2.0, 4.0, 5.0],
            ],
            [unit, 0.0, -unit],
        ),
        (
            6,
            true,
            [
                [2.0, 3.0, 5.0],
                [3.0, 3.0, 6.0],
                [3.0, 4.0, 6.0],
                [2.0, 4.0, 5.0],
            ],
            [-unit, 0.0, unit],
        ),
        (
            7,
            false,
            [
                [3.0, 3.0, 5.0],
                [2.0, 3.0, 6.0],
                [2.0, 4.0, 6.0],
                [3.0, 4.0, 5.0],
            ],
            [unit, 0.0, unit],
        ),
        (
            7,
            true,
            [
                [3.0, 3.0, 5.0],
                [2.0, 3.0, 6.0],
                [2.0, 4.0, 6.0],
                [3.0, 4.0, 5.0],
            ],
            [-unit, 0.0, -unit],
        ),
    ];
    for (face, back, positions, normal) in cases {
        let quad = decoded(TestQuad {
            x: 2,
            y: 3,
            z: 5,
            face,
            back,
            material: PLANT_MATERIAL_FIRST,
            ..TestQuad::default()
        });
        assert_eq!(
            quad.shape,
            Shape::PlantDiagonal { back },
            "face {face} back {back}"
        );
        let expanded = expand(&quad);
        for (vertex, want) in expanded.vertices.iter().zip(positions) {
            assert_eq!(vertex.position, want, "face {face} back {back} vertex");
            assert_eq!(vertex.normal, normal);
            // Cross diagonals pin the wgpu UV override (world.x,
            // -world.y) rather than the axial face_uv projection.
            assert_eq!(vertex.uv[0], want[0], "diagonal u is the local x");
            assert_eq!(vertex.uv[1], -want[1], "diagonal v is the negated local y");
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
        assert_eq!(expanded.vertices[index].normal, [0.0, 1.0, 0.0]);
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
        assert_eq!(expanded.vertices[index].normal, [0.0, 0.0, 1.0]);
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
    for bit in 13..20u32 {
        let packed = TestQuad {
            face: 6,
            material: PLANT_MATERIAL_FIRST,
            ..TestQuad::default()
        }
        .pack()
            | 1 << bit;
        assert_eq!(
            decode_quad(packed),
            Err(abi::STATUS_INTERNAL),
            "plant reserved bit {bit}"
        );
    }
    // Both the front and the back flag forms stay legal, and the
    // corner-2 area is tolerated on cross diagonals to keep this
    // decode's acceptance domain identical to Go's boundary.
    for back in [false, true] {
        let packed = TestQuad {
            face: 7,
            back,
            material: PLANT_MATERIAL_SAPLING,
            ..TestQuad::default()
        }
        .pack();
        assert_eq!(
            decode_quad(packed).expect("diagonal must decode").shape,
            Shape::PlantDiagonal { back }
        );
        assert_eq!(
            decode_quad(packed | 1 << SHIFT_CORNER2),
            decode_quad(packed),
            "bits 55..62 are don't-care on cross diagonals, as in Go"
        );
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
