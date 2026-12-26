//! Finite-model torch geometry tests for greedy meshing.
//! Shared fixtures live in `greedy/support_tests.rs`; emitters live in `greedy/torch.rs`.

use super::support_tests::{ENTRY_BYTES, REGISTRY_OFFSET, parse, set_block};
use super::torch::{TORCH_WALL_TOP_FAR_RAW, TORCH_WALL_TOP_NEAR_RAW};
use super::{TORCH_QUADS_PER_STANDING_CELL, TORCH_QUADS_PER_WALL_CELL, mesh_section};
use crate::light::{LIGHT_VOLUME, LightScratch};
use crate::quad::{Face, Quad};

// ---- Torch finite models -------------------------------------------
//
// Fixture registry: 0 = air, 1 = stone (also barrier), 71..=75 = five torch
// variants (model tags 1..=5). Stone shows against air and all torches;
// torches have all-zero visibility rows so all torch quads come from `mesh_models`.

const TORCH_ENTRIES: usize = 7;
const TORCH_STANDING_ID: u16 = 71;
const TORCH_WALL_POS_X_ID: u16 = 72;
const TORCH_WALL_NEG_X_ID: u16 = 73;
const TORCH_WALL_POS_Z_ID: u16 = 74;
const TORCH_WALL_NEG_Z_ID: u16 = 75;
/// Torch material outside the plant/farmland ranges so dispatch is proven to
/// rely strictly on the registry model tag.
const TORCH_MATERIAL: u16 = 90;

/// Builds a mesh input with all five torch variants registered (model tags 1..=5).
fn torch_input() -> Vec<u8> {
    let mut bytes = vec![0; REGISTRY_OFFSET + TORCH_ENTRIES * ENTRY_BYTES + TORCH_ENTRIES * 8];
    bytes[0..4].copy_from_slice(b"MGM1");
    bytes[8..10].copy_from_slice(&(TORCH_ENTRIES as u16).to_le_bytes());
    bytes[10..12].copy_from_slice(&1_u16.to_le_bytes());
    bytes[12..14].copy_from_slice(&0_u16.to_le_bytes());
    bytes[14..16].copy_from_slice(&1_u16.to_le_bytes());

    let mut write_entry = |index: usize, id: u16, opaque: bool, material: u16, model: u8| {
        let entry = REGISTRY_OFFSET + index * ENTRY_BYTES;
        bytes[entry..entry + 2].copy_from_slice(&id.to_le_bytes());
        bytes[entry + 2] = u8::from(opaque);
        for face in 0..6 {
            bytes[entry + 4 + face * 2..entry + 6 + face * 2]
                .copy_from_slice(&material.to_le_bytes());
        }
        bytes[entry + 19] = model;
    };
    write_entry(0, 0, false, 0, 0);
    write_entry(1, 1, true, 1, 0);
    write_entry(2, TORCH_STANDING_ID, false, TORCH_MATERIAL, 1);
    write_entry(3, TORCH_WALL_POS_X_ID, false, TORCH_MATERIAL, 2);
    write_entry(4, TORCH_WALL_NEG_X_ID, false, TORCH_MATERIAL, 3);
    write_entry(5, TORCH_WALL_POS_Z_ID, false, TORCH_MATERIAL, 4);
    write_entry(6, TORCH_WALL_NEG_Z_ID, false, TORCH_MATERIAL, 5);

    // Stone shows against air (col 0) and all five torches (cols 2..=6); air/torch rows are 0.
    let stone_row: u64 = 1 | (0b011111 << 2);
    for index in 0..TORCH_ENTRIES {
        let row = if index == 1 { stone_row } else { 0 };
        let offset = REGISTRY_OFFSET + TORCH_ENTRIES * ENTRY_BYTES + index * 8;
        bytes[offset..offset + 8].copy_from_slice(&row.to_le_bytes());
    }
    bytes
}

/// Mirrors `light::light_index` so fixtures can write individual light cells directly.
fn light_slot(x: i32, y: i32, z: i32) -> usize {
    ((x + 16) as usize * 48 + (y + 16) as usize) * 48 + (z + 16) as usize
}

/// Meshes a torch fixture with zeroed lighting and unpacks all emitted quads.
fn mesh_torch_fixture(bytes: Vec<u8>) -> Vec<Quad> {
    mesh_torch_with_light(bytes, vec![0; LIGHT_VOLUME])
}

/// Meshes a torch fixture with caller-supplied light levels and unpacks all emitted quads.
fn mesh_torch_with_light(bytes: Vec<u8>, levels: Vec<u8>) -> Vec<Quad> {
    let input = parse(bytes);
    let light = LightScratch::new(
        Box::leak(levels.into_boxed_slice()),
        Box::leak(vec![0; LIGHT_VOLUME].into_boxed_slice()),
    );
    let mut output = vec![0; 6 * 4096];
    let count = mesh_section(&input, &light, &mut output).unwrap();
    output[..count].iter().copied().map(Quad::unpack).collect()
}

/// Filters emitted quads down to `TORCH_MATERIAL`.
fn torch_quads(quads: &[Quad]) -> Vec<Quad> {
    quads
        .iter()
        .copied()
        .filter(|quad| quad.material == TORCH_MATERIAL)
        .collect()
}

/// Standing torches emit exactly 4 double-sided crossed quads (`1x1`, full AO,
/// inside the torch cell), while adjacent stone keeps its exposed face.
#[test]
fn standing_torch_emits_centered_double_sided_cross_quads() {
    let mut bytes = torch_input();
    set_block(&mut bytes, 8, 8, 8, TORCH_STANDING_ID);
    set_block(&mut bytes, 7, 8, 8, 1);
    let quads = mesh_torch_fixture(bytes);

    let torch = torch_quads(&quads);
    assert_eq!(
        torch.len(),
        TORCH_QUADS_PER_STANDING_CELL,
        "落地火把必须恰好 {TORCH_QUADS_PER_STANDING_CELL} 条面实例"
    );
    let want_faces = [
        (Face::PlantDiagA, false),
        (Face::PlantDiagA, true),
        (Face::PlantDiagB, false),
        (Face::PlantDiagB, true),
    ];
    assert_eq!(
        torch
            .iter()
            .map(|quad| (quad.face, quad.back))
            .collect::<Vec<_>>(),
        want_faces.to_vec(),
        "落地火把的对角线与正背次序必须固定"
    );
    for quad in &torch {
        assert_eq!((quad.x, quad.y, quad.z), (8, 8, 8), "坐标必须全在本格");
        assert_eq!((quad.w, quad.h), (1, 1), "火把 quad 必须是 1×1");
        assert_eq!(quad.corners, [0; 4], "落地火把不带角高度");
        assert_eq!(quad.material, TORCH_MATERIAL);
        assert_eq!(quad.ao, 0xff, "格内几何无共面邻居，AO 记满");
    }
    assert!(
        quads
            .iter()
            .any(|quad| quad.face == Face::PosX && quad.x == 7 && quad.material == 1),
        "夹具无效：火把旁的石头没有画出朝向火把的面"
    );
}

/// Wall torches emit exactly 3 quads per cell: two tilted axial plates leaning
/// away from the supporting wall (`far > near`) plus one flush cap on the wall side.
#[test]
fn wall_torches_hug_support_and_lean_away() {
    // `(torch_id, tilted_plate_faces, wall_cap_face, tilted_plate_corners)`.
    let near = TORCH_WALL_TOP_NEAR_RAW;
    let far = TORCH_WALL_TOP_FAR_RAW;
    let cases: [(u16, [Face; 2], Face, [u8; 4]); 4] = [
        // Wall `+X`: mounted on `-X`, plates on `+/-Z`, higher corner at `x + 1` (corner 2).
        (
            TORCH_WALL_POS_X_ID,
            [Face::NegZ, Face::PosZ],
            Face::NegX,
            [0, 0, far, near],
        ),
        // Wall `-X`: mounted on `+X`, higher corner at `x + 0` (corner 3).
        (
            TORCH_WALL_NEG_X_ID,
            [Face::NegZ, Face::PosZ],
            Face::PosX,
            [0, 0, near, far],
        ),
        // Wall `+Z`: mounted on `-Z`, plates on `+/-X`, higher corner at `z + 1` (corner 2).
        (
            TORCH_WALL_POS_Z_ID,
            [Face::NegX, Face::PosX],
            Face::NegZ,
            [0, near, far, 0],
        ),
        // Wall `-Z`: mounted on `+Z`, higher corner at `z + 0` (corner 1).
        (
            TORCH_WALL_NEG_Z_ID,
            [Face::NegX, Face::PosX],
            Face::PosZ,
            [0, far, near, 0],
        ),
    ];
    for (id, plates, cap, corners) in cases {
        let mut bytes = torch_input();
        set_block(&mut bytes, 8, 8, 8, id);
        let quads = mesh_torch_fixture(bytes);

        let torch = torch_quads(&quads);
        assert_eq!(
            torch.len(),
            TORCH_QUADS_PER_WALL_CELL,
            "墙面火把（id={id}）必须恰好 {TORCH_QUADS_PER_WALL_CELL} 条面实例"
        );
        assert_eq!(
            torch.iter().map(|quad| quad.face).collect::<Vec<_>>()[..2],
            plates,
            "墙面火把（id={id}）的斜板 face 次序必须固定"
        );
        for quad in torch.iter().take(2) {
            assert_eq!((quad.x, quad.y, quad.z), (8, 8, 8), "坐标必须全在本格");
            assert_eq!((quad.w, quad.h), (1, 1), "火把 quad 必须是 1×1");
            assert_eq!(quad.corners, corners, "墙面火把（id={id}）斜板角高度错误");
            assert_eq!(quad.material, TORCH_MATERIAL);
            assert!(!quad.back, "轴向斜板不得设置正背位");
        }
        let cap_quad = &torch[2];
        assert_eq!(cap_quad.face, cap, "墙面火把（id={id}）的贴面帽 face 错误");
        assert_eq!(cap_quad.corners, [0; 4], "贴面帽是平面，不带角高度");
        assert_eq!((cap_quad.w, cap_quad.h), (1, 1));
        assert_eq!(cap_quad.material, TORCH_MATERIAL);
    }
}

/// Packed quads for all five torch variants stay 8 bytes with bit 63 clear,
/// remain inside their cell coordinates, and keep corner heights `<= 14`.
#[test]
fn torch_quads_stay_eight_bytes_and_inside_their_cell() {
    for id in [
        TORCH_STANDING_ID,
        TORCH_WALL_POS_X_ID,
        TORCH_WALL_NEG_X_ID,
        TORCH_WALL_POS_Z_ID,
        TORCH_WALL_NEG_Z_ID,
    ] {
        let mut bytes = torch_input();
        set_block(&mut bytes, 11, 9, 5, id);
        let input = parse(bytes);
        let light = super::support_tests::dark_light();
        let mut output = vec![0; 6 * 4096];
        let count = mesh_section(&input, &light, &mut output).unwrap();
        for packed in &output[..count] {
            assert_eq!(packed >> 63, 0, "火把 quad（id={id}）占用了 bit 63");
            let quad = Quad::unpack(*packed);
            assert_eq!(
                (quad.x, quad.y, quad.z),
                (11, 9, 5),
                "火把 quad（id={id}）坐标必须全在本格"
            );
            assert!(quad.corners.iter().all(|&corner| corner <= 14));
        }
    }
}

/// Adjacent torches never greedy-merge, contrasted with a 16x16 stone layer
/// that merges into one top quad.
#[test]
fn adjacent_torches_never_merge() {
    let mut bytes = torch_input();
    set_block(&mut bytes, 8, 8, 8, TORCH_STANDING_ID);
    set_block(&mut bytes, 9, 8, 8, TORCH_STANDING_ID);
    let quads = mesh_torch_fixture(bytes);

    let torch = torch_quads(&quads);
    assert_eq!(torch.len(), 2 * TORCH_QUADS_PER_STANDING_CELL);
    assert!(torch.iter().all(|quad| quad.w == 1 && quad.h == 1));
    let mut per_cell = std::collections::BTreeMap::new();
    for quad in &torch {
        *per_cell.entry((quad.x, quad.y, quad.z)).or_insert(0_usize) += 1;
    }
    assert_eq!(per_cell.len(), 2, "火把 quad 没有分布在两格上");
    assert!(
        per_cell
            .values()
            .all(|&n| n == TORCH_QUADS_PER_STANDING_CELL),
        "存在每格面实例数不等于 {TORCH_QUADS_PER_STANDING_CELL} 的格子"
    );

    let mut stone_bytes = torch_input();
    for x in 0..16 {
        for z in 0..16 {
            set_block(&mut stone_bytes, x, 8, z, 1);
        }
    }
    let stone_tops = mesh_torch_fixture(stone_bytes)
        .into_iter()
        .filter(|quad| quad.face == Face::PosY && quad.y == 8)
        .count();
    assert_eq!(
        stone_tops, 1,
        "对照组的石头顶面没有合并，整条断言失去分辨力"
    );
}

/// Both standing and wall torches sample lighting from the cell directly above
/// (`y + 1`) with full AO.
#[test]
fn torch_light_is_sampled_from_the_cell_above() {
    let mut bytes = torch_input();
    set_block(&mut bytes, 8, 8, 8, TORCH_STANDING_ID);
    set_block(&mut bytes, 4, 8, 8, TORCH_WALL_POS_X_ID);
    let mut levels = vec![0; LIGHT_VOLUME];
    levels[light_slot(8, 8, 8)] = 0x12;
    levels[light_slot(8, 9, 8)] = 0x9a;
    levels[light_slot(8, 7, 8)] = 0x34;
    levels[light_slot(4, 8, 8)] = 0x56;
    levels[light_slot(4, 9, 8)] = 0x78;
    levels[light_slot(3, 8, 8)] = 0xbc;
    let quads = mesh_torch_with_light(bytes, levels);

    let standing: Vec<&Quad> = quads
        .iter()
        .filter(|quad| quad.material == TORCH_MATERIAL && quad.x == 8)
        .collect();
    assert_eq!(standing.len(), TORCH_QUADS_PER_STANDING_CELL);
    assert!(
        standing.iter().all(|quad| quad.light == 0x9a),
        "落地火把光照必须取上方格 0x9a，实测 {:?}",
        standing.iter().map(|quad| quad.light).collect::<Vec<_>>()
    );
    let wall: Vec<&Quad> = quads
        .iter()
        .filter(|quad| quad.material == TORCH_MATERIAL && quad.x == 4)
        .collect();
    assert_eq!(wall.len(), TORCH_QUADS_PER_WALL_CELL);
    assert!(
        wall.iter().all(|quad| quad.light == 0x78),
        "墙面火把光照必须取上方格 0x78，实测 {:?}",
        wall.iter().map(|quad| quad.light).collect::<Vec<_>>()
    );
}

/// A section full of standing torches emits `4 * 4096` quads, staying within
/// the `6 * 4096` section output capacity bound.
#[test]
fn a_section_full_of_torches_stays_within_the_fixed_bound() {
    let mut bytes = torch_input();
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                set_block(&mut bytes, x, y, z, TORCH_STANDING_ID);
            }
        }
    }
    let input = parse(bytes);
    let light = super::support_tests::dark_light();
    let mut output = vec![0; 6 * 4096];
    let count = mesh_section(&input, &light, &mut output).unwrap();
    assert_eq!(count, TORCH_QUADS_PER_STANDING_CELL * 4096);
    assert!(
        count <= 6 * 4096,
        "火把的每格上界超过了普通方块的 6，Go 侧 maxNativeQuads 不再覆盖最坏情况"
    );
}
