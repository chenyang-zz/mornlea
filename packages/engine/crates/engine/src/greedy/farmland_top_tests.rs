//! Short-block constant top-height tests (farmland geometry) for greedy meshing.
//! Shared fixtures live in `greedy/support_tests.rs`.

use super::mesh_section;
use super::support_tests::{ENTRY_BYTES, REGISTRY_OFFSET, STONE_ID, dark_light, parse, set_block};
use crate::quad::{Face, Quad};

// ---- Constant short-block geometry (farmland) ----------------------
//
// Fixture registry: 0 = air, 1 = stone (also barrier), 10 = dry farmland,
// 11 = wet farmland, 20 = water. Farmland uses `block_top_raw = 14`
// (`(14 + 1) / 16 = 15/16`, matching farmland collision height 0.9375);
// water carries `fluid_height = 9` with `block_top_raw = 0` (mutually exclusive).
// Visibility: stone shows against air/farmland/water; opaque farmland shows
// against air/water; water shows only against air.

const FARMLAND_ENTRIES: usize = 5;
const DRY_ID: u16 = 10;
const WET_ID: u16 = 11;
const WATER_ID: u16 = 20;
/// Isolated fluid `h_raw` for fixture water (level 5 -> 9, distinct from farmland 14).
const WATER_RAW: u8 = 9;
/// Shared raw top height for dry/wet farmland (`14` -> `15/16` rendered height).
const FARMLAND_TOP_RAW: u8 = 14;

fn farmland_input() -> Vec<u8> {
    let mut bytes =
        vec![0; REGISTRY_OFFSET + FARMLAND_ENTRIES * ENTRY_BYTES + FARMLAND_ENTRIES * 8];
    bytes[0..4].copy_from_slice(b"MGM1");
    bytes[8..10].copy_from_slice(&(FARMLAND_ENTRIES as u16).to_le_bytes());
    bytes[10..12].copy_from_slice(&1_u16.to_le_bytes());
    bytes[12..14].copy_from_slice(&0_u16.to_le_bytes());
    bytes[14..16].copy_from_slice(&1_u16.to_le_bytes());

    let mut write_entry =
        |index: usize, id: u16, opaque: bool, fluid_height: u8, block_top_raw: u8| {
            let entry = REGISTRY_OFFSET + index * ENTRY_BYTES;
            bytes[entry..entry + 2].copy_from_slice(&id.to_le_bytes());
            bytes[entry + 2] = u8::from(opaque);
            for face in 0..6 {
                // Use material 100 outside the plant range so farmland stays on the axial path.
                let material = if id == 1 { 1_u16 } else { 100 };
                bytes[entry + 4 + face * 2..entry + 6 + face * 2]
                    .copy_from_slice(&material.to_le_bytes());
            }
            // Bytes 16..18: `fluid_height`, `light_attenuation`, and `block_top_raw` (mutually exclusive).
            bytes[entry + 16] = fluid_height;
            bytes[entry + 17] = u8::from(fluid_height != 0);
            bytes[entry + 18] = block_top_raw;
        };
    write_entry(0, 0, false, 0, 0);
    write_entry(1, 1, true, 0, 0);
    write_entry(2, DRY_ID, true, 0, FARMLAND_TOP_RAW);
    write_entry(3, WET_ID, true, 0, FARMLAND_TOP_RAW);
    write_entry(4, WATER_ID, false, WATER_RAW, 0);

    // Visibility rows: stone vs air/farmland/water; farmland vs air/water; water vs air only.
    for index in 0..FARMLAND_ENTRIES {
        let row: u64 = match index {
            0 => 0,
            1 => 0b1101 | 1 << 4,
            2 | 3 => 1 | 1 << 4,
            _ => 1,
        };
        let offset = REGISTRY_OFFSET + FARMLAND_ENTRIES * ENTRY_BYTES + index * 8;
        bytes[offset..offset + 8].copy_from_slice(&row.to_le_bytes());
    }
    bytes
}

/// Meshes a farmland fixture and unpacks all emitted quads.
fn mesh_farmland(bytes: Vec<u8>) -> Vec<Quad> {
    let input = parse(bytes);
    let light = dark_light();
    let mut output = vec![0; 6 * 4096];
    let count = mesh_section(&input, &light, &mut output).unwrap();
    output[..count].iter().copied().map(Quad::unpack).collect()
}

/// Finds the quad at `(x, y, z)` facing `face`.
fn face_at(quads: &[Quad], face: Face, x: u8, y: u8, z: u8) -> Quad {
    *quads
        .iter()
        .find(|quad| quad.face == face && quad.x == x && quad.y == y && quad.z == z)
        .unwrap_or_else(|| panic!("缺少 ({x},{y},{z}) 的 {face:?} 面"))
}

/// Isolated dry/wet farmland lowers all four top corners to constant 14 as a
/// `1x1` quad; stone in the same fixture remains a plain full cube (`[0; 4]`).
#[test]
fn farmland_top_face_sinks_to_registry_constant() {
    for id in [DRY_ID, WET_ID] {
        let mut bytes = farmland_input();
        set_block(&mut bytes, 8, 8, 8, id);
        let quads = mesh_farmland(bytes);
        let top = face_at(&quads, Face::PosY, 8, 8, 8);
        assert_eq!(
            top.corners, [FARMLAND_TOP_RAW; 4],
            "id={id} 的耕地顶面四角应全为常量 14"
        );
        assert_eq!((top.w, top.h), (1, 1), "短方块顶面必须 1×1 出面");
    }

    // Control: stone without `block_top_raw` remains a plain full-cube quad.
    let mut bytes = farmland_input();
    set_block(&mut bytes, 8, 8, 8, 1);
    let quads = mesh_farmland(bytes);
    assert_eq!(face_at(&quads, Face::PosY, 8, 8, 8).corners, [0; 4]);
}

/// Side faces lower only their upper two vertices (`y == p[1] + 1`) while the
/// bottom face stays at `[0; 4]` (X faces: `[0, h, h, 0]`; Z faces: `[0, 0, h, h]`).
#[test]
fn farmland_side_upper_edges_sink_and_bottom_stays_flat() {
    let mut bytes = farmland_input();
    set_block(&mut bytes, 8, 8, 8, DRY_ID);
    let quads = mesh_farmland(bytes);

    assert_eq!(
        face_at(&quads, Face::NegX, 8, 8, 8).corners,
        [0, FARMLAND_TOP_RAW, FARMLAND_TOP_RAW, 0]
    );
    assert_eq!(
        face_at(&quads, Face::PosX, 8, 8, 8).corners,
        [0, FARMLAND_TOP_RAW, FARMLAND_TOP_RAW, 0]
    );
    assert_eq!(
        face_at(&quads, Face::NegZ, 8, 8, 8).corners,
        [0, 0, FARMLAND_TOP_RAW, FARMLAND_TOP_RAW]
    );
    assert_eq!(
        face_at(&quads, Face::PosZ, 8, 8, 8).corners,
        [0, 0, FARMLAND_TOP_RAW, FARMLAND_TOP_RAW]
    );
    assert_eq!(
        face_at(&quads, Face::NegY, 8, 8, 8).corners,
        [0; 4],
        "底面必须保持整格边界"
    );
}

/// Adjacent identical farmland cells must emit separate `1x1` top quads rather
/// than greedy-merging across cells.
#[test]
fn adjacent_farmland_cells_do_not_merge() {
    let mut bytes = farmland_input();
    set_block(&mut bytes, 8, 8, 8, DRY_ID);
    set_block(&mut bytes, 9, 8, 8, DRY_ID);
    let quads = mesh_farmland(bytes);

    let tops: Vec<Quad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face == Face::PosY && quad.y == 8)
        .collect();
    assert_eq!(tops.len(), 2, "相邻耕地必须逐格出顶面，不得合并");
    assert!(tops.iter().all(|quad| quad.w == 1 && quad.h == 1));
    assert!(
        tops.iter()
            .all(|quad| quad.corners == [FARMLAND_TOP_RAW; 4])
    );
}

/// Farmland covered by a solid block suppresses its top face while its side
/// upper edges stay at constant 14 rather than saturating to full-height 15.
#[test]
fn covered_farmland_keeps_constant_edge_without_saturation() {
    let mut bytes = farmland_input();
    set_block(&mut bytes, 8, 8, 8, DRY_ID);
    set_block(&mut bytes, 8, 9, 8, STONE_ID);
    let quads = mesh_farmland(bytes);

    // Solid stone above hides the farmland top face.
    assert!(
        !quads
            .iter()
            .any(|quad| quad.face == Face::PosY && quad.x == 8 && quad.y == 8 && quad.z == 8),
        "被实心方块压住的耕地不应出顶面"
    );
    // Side upper edges remain at constant 14, never promoted to 15.
    assert_eq!(
        face_at(&quads, Face::NegX, 8, 8, 8).corners,
        [0, FARMLAND_TOP_RAW, FARMLAND_TOP_RAW, 0],
        "贴着上方方块的耕地上缘不得被拉平到 15"
    );
    assert_eq!(
        face_at(&quads, Face::NegZ, 8, 8, 8).corners,
        [0, 0, FARMLAND_TOP_RAW, FARMLAND_TOP_RAW]
    );
}

/// Farmland directly beneath water keeps its constant top height (14) instead
/// of inheriting the fluid-above full-cell promotion rule (15).
#[test]
fn farmland_under_fluid_keeps_constant_top() {
    let mut bytes = farmland_input();
    set_block(&mut bytes, 8, 8, 8, DRY_ID);
    set_block(&mut bytes, 8, 9, 8, WATER_ID);
    let quads = mesh_farmland(bytes);

    // Non-opaque water above leaves the farmland top visible at constant 14.
    let top = face_at(&quads, Face::PosY, 8, 8, 8);
    assert_eq!(
        top.corners, [FARMLAND_TOP_RAW; 4],
        "水下耕地的顶面四角应保持常量 14"
    );
    assert_eq!((top.w, top.h), (1, 1), "短方块顶面必须 1×1 出面");
}
