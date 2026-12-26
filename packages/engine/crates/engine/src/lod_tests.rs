use super::{
    LOD_SHELL_INPUT_BYTES, LOD_SHELL_QUAD_BYTES, LodFace, LodQuad, LodShellRequest, LodWindow,
    WindowField, build_shell, clamp_window_to_sea_level, encode_shell, lod_shell, parse_lod_input,
    sample_field_into, sample_window,
};
use crate::worldgen::{Materials, SEA_LEVEL_Y, WORLD_MAX_Y, WorldgenParams};

/// Distinct test material IDs matching worldgen tests.
fn materials() -> Materials {
    materials_with_water(13)
}

/// Test material table with a configurable `water` ID (`0 == air` disables
/// fluid sea-level clamping; `short_grass = 14` is decoration-only and must
/// not affect LOD shells).
fn materials_with_water(water: u16) -> Materials {
    Materials {
        air: 0,
        stone: 1,
        dirt: 2,
        grass: 3,
        bedrock: 4,
        snow: 5,
        sand: 6,
        clay: 7,
        gravel: 8,
        iron_ore: 9,
        coal_ore: 10,
        oak_log: 11,
        leaves: 12,
        water,
        short_grass: 14,
    }
}

/// Worldgen parameters with an identity permutation table and fixed seed.
fn params(seed: i64) -> WorldgenParams {
    params_with_materials(seed, materials())
}

/// Worldgen parameters with an identity permutation table and caller-supplied materials.
fn params_with_materials(seed: i64, materials: Materials) -> WorldgenParams {
    let mut perm = [0u8; 512];
    for (i, entry) in perm.iter_mut().enumerate() {
        *entry = (i & 255) as u8;
    }
    WorldgenParams {
        preset: crate::worldgen::TerrainPreset::Base,
        seed,
        materials,
        perm,
    }
}

/// Builds a 582-byte layout-3 LOD shell input (15 materials ending with
/// `short_grass` at offset 52, `perm` at offset 54, 566-byte header).
fn lod_input(seed: i64, tile_x: i32, tile_z: i32, columns: u32, step: u32) -> Vec<u8> {
    assert_eq!(LOD_SHELL_INPUT_BYTES, 582);
    let mut bytes = vec![0u8; LOD_SHELL_INPUT_BYTES];
    bytes[0..4].copy_from_slice(b"MGW1");
    bytes[4..8].copy_from_slice(&3u32.to_le_bytes());
    bytes[8..16].copy_from_slice(&seed.to_le_bytes());
    bytes[16..20].copy_from_slice(&(-64i32).to_le_bytes());
    bytes[20..24].copy_from_slice(&320i32.to_le_bytes());
    for index in 0..15u16 {
        bytes[24 + 2 * index as usize..26 + 2 * index as usize]
            .copy_from_slice(&index.to_le_bytes());
    }
    for index in 0..512 {
        bytes[54 + index] = (index & 255) as u8;
    }
    bytes[566..570].copy_from_slice(&tile_x.to_le_bytes());
    bytes[570..574].copy_from_slice(&tile_z.to_le_bytes());
    bytes[574..578].copy_from_slice(&columns.to_le_bytes());
    bytes[578..582].copy_from_slice(&step.to_le_bytes());
    bytes
}

/// Build a synthetic window field (plus a one-window halo) from a closure over global window coordinates; window records go into the
/// caller buffer, and the returned field borrows that buffer.
fn field<'a>(
    step: i32,
    n: usize,
    base_x: i32,
    base_z: i32,
    cells: &'a mut Vec<[i32; 2]>,
    f: impl Fn(i32, i32) -> LodWindow,
) -> WindowField<'a> {
    cells.clear();
    for gj in -1..=(n as i32) {
        for gi in -1..=(n as i32) {
            let window = f(gi, gj);
            cells.push([window.top, i32::from(window.material)]);
        }
    }
    WindowField {
        step,
        base_x,
        base_z,
        n,
        cells: cells.as_slice(),
    }
}

const GRASS: u16 = 3;
const AIR: u16 = 0;

fn grass(top: i32) -> LodWindow {
    LodWindow {
        top,
        material: GRASS,
    }
}

#[test]
fn empty_tile_produces_no_quads() {
    // All-air tile emits no quads and encodes to zero bytes.
    let mut cells = Vec::new();
    let air_field = field(4, 16, 0, 0, &mut cells, |_, _| LodWindow {
        top: 40,
        material: AIR,
    });
    assert!(build_shell(&air_field, AIR).is_empty());
    let mut encoded = Vec::new();
    encode_shell(&[], &mut encoded);
    assert!(encoded.is_empty());
}

#[test]
fn uniform_tile_merges_to_single_top_quad() {
    // Uniform height and material merges into one full-tile top quad with no skirts.
    let mut cells = Vec::new();
    let uniform = field(4, 16, 0, 0, &mut cells, |_, _| grass(70));
    let quads = build_shell(&uniform, AIR);
    assert_eq!(
        quads,
        vec![LodQuad {
            x: 0,
            z: 0,
            y: 70,
            w: 64,
            d: 64,
            face: LodFace::Top,
            material: GRASS,
            shade: 255,
        }]
    );
}

#[test]
fn height_step_generates_closing_skirt() {
    // Left column at y=80, right column at y=64 (`n=2, step=8`) with matching
    // halo heights to isolate the single internal step. Each row on the higher
    // side emits one `PosX` skirt bridging both surface planes.
    let mut cells = Vec::new();
    let stepped = field(8, 2, 0, 0, &mut cells, |gi, _| {
        let top = match gi {
            -1 => 80,
            0 => 80,
            _ => 64,
        };
        grass(top)
    });
    let quads = build_shell(&stepped, AIR);
    assert_eq!(quads.len(), 4, "{quads:?}");
    let tops: Vec<LodQuad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face == LodFace::Top)
        .collect();
    assert_eq!(
        tops,
        vec![
            LodQuad {
                x: 0,
                z: 0,
                y: 80,
                w: 8,
                d: 16,
                face: LodFace::Top,
                material: GRASS,
                shade: 255,
            },
            LodQuad {
                x: 8,
                z: 0,
                y: 64,
                w: 8,
                d: 16,
                face: LodFace::Top,
                material: GRASS,
                shade: 255,
            },
        ]
    );
    let skirts: Vec<LodQuad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face != LodFace::Top)
        .collect();
    let skirt = LodQuad {
        x: 7,
        z: 0,
        y: 65,
        w: 8,
        d: 16,
        face: LodFace::PosX,
        material: GRASS,
        shade: 153,
    };
    assert_eq!(skirts, vec![skirt, LodQuad { z: 8, ..skirt }]);
    // Watertight seam: skirt spans exactly `[lower_top + 1, higher_top + 1)`.
    assert_eq!(skirts[0].y, 64 + 1);
    assert_eq!(skirts[0].y + skirts[0].d as i32, 80 + 1);
}

#[test]
fn boundary_skirt_owned_by_taller_side() {
    // Lower west halo (64) triggers outward `NegX` skirts from this tile (80);
    // higher east halo (96) is owned by the east neighbor tile.
    let mut cells = Vec::new();
    let bounded = field(8, 2, 0, 0, &mut cells, |gi, _| {
        let top = match gi {
            -1 => 64,
            2 => 96,
            _ => 80,
        };
        grass(top)
    });
    let quads = build_shell(&bounded, AIR);
    let skirts: Vec<LodQuad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face != LodFace::Top)
        .collect();
    let skirt = LodQuad {
        x: 0,
        z: 0,
        y: 65,
        w: 8,
        d: 16,
        face: LodFace::NegX,
        material: GRASS,
        shade: 153,
    };
    // One outward skirt per west-border row; east border emits none here.
    assert_eq!(skirts, vec![skirt, LodQuad { z: 8, ..skirt }]);
    // Flat interior still merges into one top quad.
    assert_eq!(quads.len(), 3, "{quads:?}");
}

#[test]
fn parse_rejects_invalid_lod_input() {
    let valid = lod_input(42, -3, 2, 64, 4);
    assert!(parse_lod_input(&valid).is_some());
    // Exact byte length required.
    let mut long = valid.clone();
    long.push(0);
    assert!(parse_lod_input(&long).is_none());
    assert!(parse_lod_input(&valid[..valid.len() - 1]).is_none());
    // Header validation delegates to worldgen (e.g. magic check).
    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';
    assert!(parse_lod_input(&bad_magic).is_none());
    // Columns must equal 64.
    assert!(parse_lod_input(&lod_input(42, 0, 0, 63, 4)).is_none());
    assert!(parse_lod_input(&lod_input(42, 0, 0, 128, 4)).is_none());
    // Step must be 2, 4, or 8.
    for step in [0u32, 1, 3, 5, 6, 7, 16, 64] {
        assert!(parse_lod_input(&lod_input(42, 0, 0, 64, step)).is_none());
    }
    // Tile origin * 64 overflows `i32`.
    assert!(parse_lod_input(&lod_input(42, i32::MAX, 0, 64, 4)).is_none());
    assert!(parse_lod_input(&lod_input(42, 0, i32::MIN, 64, 4)).is_none());
}

/// Extreme tile bounds: window sampling accesses `[base - 8, base + 64 + step - 1]`,
/// so validation must keep the entire halo inside `i32` without debug panic or
/// release wraparound.
#[test]
fn parse_rejects_extreme_tiles_at_i32_boundary() {
    // Positive bound: 33554430 is the max valid tile; 33554431 overflows at `base + 64`.
    assert!(parse_lod_input(&lod_input(42, 33554430, 0, 64, 8)).is_some());
    assert!(parse_lod_input(&lod_input(42, 33554431, 0, 64, 4)).is_none());
    assert!(parse_lod_input(&lod_input(42, 0, 33554431, 64, 2)).is_none());
    // Negative bound: -33554431 is valid; -33554432 underflows on the `-8` halo.
    assert!(parse_lod_input(&lod_input(42, -33554431, 0, 64, 8)).is_some());
    assert!(parse_lod_input(&lod_input(42, -33554432, 0, 64, 2)).is_none());
    assert!(parse_lod_input(&lod_input(42, 0, -33554432, 64, 8)).is_none());
    // Valid extreme tile must generate and encode without panicking.
    let request = parse_lod_input(&lod_input(42, -33554431, 33554430, 64, 8)).unwrap();
    let mut encoded = Vec::new();
    encode_shell(&lod_shell(&request), &mut encoded);
    assert_eq!(encoded.len() % LOD_SHELL_QUAD_BYTES, 0);
}

#[test]
fn parse_accepts_valid_request_fields() {
    let request = parse_lod_input(&lod_input(-7, -3, 2, 64, 8)).unwrap();
    assert_eq!(request.params.seed, -7);
    assert_eq!((request.tile_x, request.tile_z), (-3, 2));
    assert_eq!(request.step, 8);
}

#[test]
fn window_aggregates_match_worldgen() {
    // Window `top` equals the max clamped column height and `material` equals
    // the surface block of the first highest column in Z-outer / X-inner order.
    let p = params(11);
    let mut sample_cells = [[0i32; 2]; 1156];
    let field = sample_field_into(&p, -1, -1, 8, &mut sample_cells);
    for (gi, gj) in [(0, 0), (3, 5), (7, 7), (-1, 0), (5, -1)] {
        let base_x = -64 + gi * 8;
        let base_z = -64 + gj * 8;
        let mut expected = LodWindow {
            top: i32::MIN,
            material: AIR,
        };
        for lz in 0..8 {
            for lx in 0..8 {
                let mut height = p.height_at(base_x + lx, base_z + lz);
                if height >= WORLD_MAX_Y {
                    height = WORLD_MAX_Y - 1;
                }
                if height > expected.top {
                    expected = LodWindow {
                        top: height,
                        material: p.terrain_block_at(base_x + lx, height, base_z + lz),
                    };
                }
            }
        }
        // Apply the same sea-level clamp so basin windows match as well.
        expected = clamp_window_to_sea_level(&p, expected);
        assert_eq!(
            sample_window(&p, base_x, base_z, 8),
            expected,
            "({gi},{gj})"
        );
        assert_eq!(field.window(gi, gj), expected, "({gi},{gj})");
    }
}

/// Finds a `step x step` basin window whose max solid height sits below
/// `SEA_LEVEL_Y`, returning `(base_x, base_z, max_solid_top)`.
fn find_basin_window(params: &WorldgenParams, step: i32) -> (i32, i32, i32) {
    for gj in -40..40i32 {
        for gi in -40..40i32 {
            let (base_x, base_z) = (gi * step, gj * step);
            let mut top = i32::MIN;
            for lz in 0..step {
                for lx in 0..step {
                    let mut height = params.height_at(base_x + lx, base_z + lz);
                    if height >= WORLD_MAX_Y {
                        height = WORLD_MAX_Y - 1;
                    }
                    top = top.max(height);
                }
            }
            if top < SEA_LEVEL_Y {
                return (base_x, base_z, top);
            }
        }
    }
    panic!("测试夹具失效:seed 42 + 恒等 perm 的地形中找不到海盆窗");
}

#[test]
fn sea_level_clamp_replaces_basin_with_water_surface() {
    // With fluids enabled (`water != air`), basin windows below `SEA_LEVEL_Y`
    // clamp to `SEA_LEVEL_Y` with the water material.
    let p = params(42);
    assert_ne!(p.materials.water, p.materials.air, "夹具必须启用流体");
    let (base_x, base_z, top) = find_basin_window(&p, 8);
    assert!(top < SEA_LEVEL_Y);
    assert_eq!(
        sample_window(&p, base_x, base_z, 8),
        LodWindow {
            top: SEA_LEVEL_Y,
            material: p.materials.water,
        }
    );
}

#[test]
fn sea_level_clamp_skipped_when_fluid_gated_off() {
    // When fluids are gated off (`water == air`), clamping is skipped so basins
    // keep their solid terrain heights.
    let p = params_with_materials(42, materials_with_water(0));
    assert_eq!(p.materials.water, p.materials.air);
    let (base_x, base_z, _) = find_basin_window(&params(42), 8);
    let window = sample_window(&p, base_x, base_z, 8);
    assert!(
        window.top < SEA_LEVEL_Y,
        "门控关闭时海盆窗不得被钳制: {window:?}"
    );
    assert_ne!(window.material, p.materials.air);
}

#[test]
fn sea_level_clamp_keeps_empty_windows_empty() {
    // Empty windows (`top == i32::MIN`) must remain empty rather than clamping to water.
    let p = params(42);
    let empty = LodWindow {
        top: i32::MIN,
        material: p.materials.air,
    };
    assert_eq!(clamp_window_to_sea_level(&p, empty), empty);
}

#[test]
fn sea_level_clamped_water_windows_emit_no_skirts_but_land_does() {
    // Clamped water windows share `SEA_LEVEL_Y` and emit no skirts between
    // them; land above `SEA_LEVEL_Y` emits skirts spanning `[64 + 1, land + 1)`.
    // Halo is set to grass(80) so west-border skirts belong to the west tile,
    // isolating the single interior water/land step at `g = 1`.
    let water = LodWindow {
        top: SEA_LEVEL_Y,
        material: 13,
    };
    let mut cells = Vec::new();
    let bounded = field(8, 3, 0, 0, &mut cells, |gi, _| {
        if (0..2).contains(&gi) {
            water
        } else {
            grass(80)
        }
    });
    let quads = build_shell(&bounded, AIR);
    // Top quads: adjacent water windows merge into one quad, land into another.
    let tops: Vec<LodQuad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face == LodFace::Top)
        .collect();
    assert_eq!(
        tops,
        vec![
            LodQuad {
                x: 0,
                z: 0,
                y: SEA_LEVEL_Y,
                w: 16,
                d: 24,
                face: LodFace::Top,
                material: 13,
                shade: 255,
            },
            LodQuad {
                x: 16,
                z: 0,
                y: 80,
                w: 8,
                d: 24,
                face: LodFace::Top,
                material: GRASS,
                shade: 255,
            },
        ]
    );
    // Only the interior water-to-land step (`g = 1`) emits `NegX` skirts from land.
    let skirts: Vec<LodQuad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face != LodFace::Top)
        .collect();
    let skirt = LodQuad {
        x: 16,
        z: 0,
        y: SEA_LEVEL_Y + 1,
        w: 8,
        d: 16,
        face: LodFace::NegX,
        material: GRASS,
        shade: 153,
    };
    assert_eq!(
        skirts,
        vec![skirt, LodQuad { z: 8, ..skirt }, LodQuad { z: 16, ..skirt }]
    );
    // Skirt spans `[65, 81)`: clamped water plane to land top plane.
    assert_eq!(skirts[0].y, 64 + 1);
    assert_eq!(skirts[0].y + skirts[0].d as i32, 80 + 1);
}

#[test]
fn all_steps_generate_deterministic_nonempty_shells() {
    // All three valid steps produce non-empty, byte-for-byte deterministic shells.
    for step in [2u32, 4, 8] {
        let request = LodShellRequest {
            params: params(42),
            tile_x: -3,
            tile_z: 2,
            step,
        };
        let mut first = Vec::new();
        encode_shell(&lod_shell(&request), &mut first);
        assert!(!first.is_empty());
        assert_eq!(first.len() % LOD_SHELL_QUAD_BYTES, 0);
        let mut second = Vec::new();
        encode_shell(&lod_shell(&request), &mut second);
        assert_eq!(first, second);
    }
}

#[test]
fn golden_shell_bytes_are_stable() {
    // Deterministic golden byte snapshot for fixed `(perm, seed, tile, step)`.
    // Stored as a binary fixture to avoid embedding large byte arrays inline;
    // adding decoration blocks such as short grass must not alter the shell.
    let request = parse_lod_input(&lod_input(42, -3, 2, 64, 4)).unwrap();
    let mut encoded = Vec::new();
    encode_shell(&lod_shell(&request), &mut encoded);
    assert_eq!(encoded.len(), GOLDEN_SHELL_BYTES.len());
    assert_eq!(encoded, GOLDEN_SHELL_BYTES);
    assert_eq!(GOLDEN_SHELL_BYTES.len() % LOD_SHELL_QUAD_BYTES, 0);
}

#[test]
fn lod_shell_ignores_short_grass_decoration() {
    // Changing `short_grass` (header offset 52) must produce identical shell
    // bytes because distant LOD renders terrain surfaces only.
    let base = lod_input(42, -3, 2, 64, 4);
    let mut altered = base.clone();
    altered[52..54].copy_from_slice(&15u16.to_le_bytes());
    let first = parse_lod_input(&base).unwrap();
    let second = parse_lod_input(&altered).unwrap();
    let mut a = Vec::new();
    let mut b = Vec::new();
    encode_shell(&lod_shell(&first), &mut a);
    encode_shell(&lod_shell(&second), &mut b);
    assert_eq!(a, b, "short_grass 编号不得影响壳输出");

    // Emitted shell quads must never carry the decoration `short_grass` ID (14).
    for quad in lod_shell(&first) {
        assert_ne!(quad.material, 14, "LOD quad 出现装饰短草材质");
    }
}

/// Binary golden shell snapshot for seed 42, identity `perm`, `water = 13`,
/// `tile = (-3, 2)`, and `step = 4` (with sea-level clamping enabled).
/// Regenerate by writing `encoded` from `golden_shell_bytes_are_stable` to disk.
const GOLDEN_SHELL_BYTES: &[u8] = include_bytes!("../testdata/lod-shell-seed42-step4-v2.bin");
