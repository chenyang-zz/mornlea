//! Crossed-plant geometry tests for greedy meshing.
//! Shared fixtures live in `greedy/support_tests.rs`.

use super::support_tests::{ENTRY_BYTES, REGISTRY_OFFSET, dark_light, parse, set_block};
use super::{MeshError, PLANT_QUADS, PLANT_QUADS_PER_CELL, mesh_section};
use crate::light::{LIGHT_VOLUME, LightScratch};
use crate::quad::{Face, PLANT_MATERIAL_FIRST, Quad};

// ---- Crossed-plant geometry ----------------------------------------
//
// Fixture registry: 0 = air, 1 = stone (also barrier), 20 = wheat (non-opaque,
// material in the plant set, non-fluid). Visibility bitmap: stone shows
// against air and wheat, while wheat has an all-zero row so all plant quads
// come from `mesh_plants`.

const PLANT_ENTRIES: usize = 3;
const WHEAT_ID: u16 = 20;
/// Fixture wheat material layer (first entry of the contiguous plant range).
const WHEAT_MATERIAL: u16 = PLANT_MATERIAL_FIRST;
/// Discrete short-grass material layer outside the contiguous crop range.
const SHORT_GRASS_MATERIAL: u16 = 68;

fn plant_input() -> Vec<u8> {
    plant_input_with_material(WHEAT_MATERIAL)
}

fn plant_input_with_material(material: u16) -> Vec<u8> {
    let mut bytes = vec![0; REGISTRY_OFFSET + PLANT_ENTRIES * ENTRY_BYTES + PLANT_ENTRIES * 8];
    bytes[0..4].copy_from_slice(b"MGM1");
    bytes[8..10].copy_from_slice(&(PLANT_ENTRIES as u16).to_le_bytes());
    bytes[10..12].copy_from_slice(&1_u16.to_le_bytes());
    bytes[12..14].copy_from_slice(&0_u16.to_le_bytes());
    bytes[14..16].copy_from_slice(&1_u16.to_le_bytes());

    let mut write_entry = |index: usize, id: u16, opaque: bool, material: u16| {
        let entry = REGISTRY_OFFSET + index * ENTRY_BYTES;
        bytes[entry..entry + 2].copy_from_slice(&id.to_le_bytes());
        bytes[entry + 2] = u8::from(opaque);
        for face in 0..6 {
            bytes[entry + 4 + face * 2..entry + 6 + face * 2]
                .copy_from_slice(&material.to_le_bytes());
        }
    };
    write_entry(0, 0, false, 0);
    write_entry(1, 1, true, 1);
    write_entry(2, WHEAT_ID, false, material);

    // Stone shows against air (col 0) and wheat (col 2); air and wheat rows are 0.
    for (index, row) in [0_u64, 1 | 1 << 2, 0].into_iter().enumerate() {
        let offset = REGISTRY_OFFSET + PLANT_ENTRIES * ENTRY_BYTES + index * 8;
        bytes[offset..offset + 8].copy_from_slice(&row.to_le_bytes());
    }
    bytes
}

/// Meshes a fixture with caller-supplied light levels and unpacks all emitted quads.
fn mesh_with_light(bytes: Vec<u8>, levels: Vec<u8>) -> Vec<Quad> {
    let input = parse(bytes);
    let light = LightScratch::new(
        Box::leak(levels.into_boxed_slice()),
        Box::leak(vec![0; LIGHT_VOLUME].into_boxed_slice()),
    );
    let mut output = vec![0; 6 * 4096];
    let count = mesh_section(&input, &light, &mut output).unwrap();
    output[..count].iter().copied().map(Quad::unpack).collect()
}

/// Meshes a plant fixture with zeroed lighting.
fn mesh_plant_fixture(bytes: Vec<u8>) -> Vec<Quad> {
    mesh_with_light(bytes, vec![0; LIGHT_VOLUME])
}

/// Mirrors `light::light_index` so fixtures can write individual light cells directly.
fn light_slot(x: i32, y: i32, z: i32) -> usize {
    ((x + 16) as usize * 48 + (y + 16) as usize) * 48 + (z + 16) as usize
}

/// An isolated plant emits exactly 4 crossed diagonal quads and no axial faces,
/// while adjacent stone still emits its face toward the non-opaque plant.
#[test]
fn isolated_plant_emits_four_cross_quads_and_no_axial_face() {
    let mut bytes = plant_input();
    set_block(&mut bytes, 8, 8, 8, WHEAT_ID);
    set_block(&mut bytes, 7, 8, 8, 1);
    let quads = mesh_plant_fixture(bytes);

    let plant: Vec<Quad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.material == WHEAT_MATERIAL)
        .collect();
    assert_eq!(plant.len(), PLANT_QUADS_PER_CELL, "每格必须恰好 4 条面实例");
    assert_eq!(
        plant
            .iter()
            .map(|quad| (quad.face, quad.back))
            .collect::<Vec<_>>(),
        PLANT_QUADS.to_vec(),
        "四条 quad 的对角线与正背次序必须固定"
    );
    for quad in &plant {
        assert_eq!((quad.x, quad.y, quad.z), (8, 8, 8));
        assert_eq!((quad.w, quad.h), (1, 1), "植物 quad 必须是 1×1");
        assert_eq!(quad.corners, [0; 4], "植物 quad 不带角高度");
        assert!(quad.face.plant(), "植物 quad 的 face 必须是 6 或 7");
    }
    // Control: adjacent stone emits its `+X` face toward the non-opaque plant.
    assert!(
        quads
            .iter()
            .any(|quad| quad.face == Face::PosX && quad.x == 7 && quad.material == 1),
        "夹具无效：作物旁的石头没有画出朝向作物的面，"
    );
}

/// Discrete short-grass material follows the same 4x 8-byte crossed-quad path.
#[test]
fn short_grass_material_emits_four_eight_byte_instances() {
    let mut bytes = plant_input_with_material(SHORT_GRASS_MATERIAL);
    set_block(&mut bytes, 8, 8, 8, WHEAT_ID);
    let plant: Vec<Quad> = mesh_plant_fixture(bytes)
        .into_iter()
        .filter(|quad| quad.material == SHORT_GRASS_MATERIAL)
        .collect();
    assert_eq!(plant.len(), PLANT_QUADS_PER_CELL);
    assert!(
        plant
            .iter()
            .all(|quad| quad.face.plant() && quad.w == 1 && quad.h == 1)
    );
    assert_eq!(std::mem::size_of::<u64>(), 8);
    assert!(
        plant
            .iter()
            .all(|quad| quad.pack().to_le_bytes().len() == 8)
    );
}

/// Adjacent plants never merge: a 16x16 layer emits `256 * 4` `1x1` quads,
/// contrasted with a 16x16 stone layer that merges into a single top quad.
#[test]
fn adjacent_plants_never_merge() {
    let mut bytes = plant_input();
    for x in 0..16 {
        for z in 0..16 {
            set_block(&mut bytes, x, 8, z, WHEAT_ID);
        }
    }
    let quads = mesh_plant_fixture(bytes);
    let plant: Vec<Quad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.material == WHEAT_MATERIAL)
        .collect();
    assert_eq!(plant.len(), 256 * PLANT_QUADS_PER_CELL);
    assert!(plant.iter().all(|quad| quad.w == 1 && quad.h == 1));

    // Verify every individual cell received exactly `PLANT_QUADS_PER_CELL` quads.
    let mut per_cell = std::collections::BTreeMap::new();
    for quad in &plant {
        *per_cell.entry((quad.x, quad.y, quad.z)).or_insert(0_usize) += 1;
    }
    assert_eq!(per_cell.len(), 256, "植物 quad 没有铺满 256 格");
    assert!(
        per_cell.values().all(|&n| n == PLANT_QUADS_PER_CELL),
        "存在每格面实例数不等于 {PLANT_QUADS_PER_CELL} 的格子"
    );

    // Control: a 16x16 stone layer merges its top faces into 1 quad.
    let mut stone_bytes = plant_input();
    for x in 0..16 {
        for z in 0..16 {
            set_block(&mut stone_bytes, x, 8, z, 1);
        }
    }
    let stone_tops = mesh_plant_fixture(stone_bytes)
        .into_iter()
        .filter(|quad| quad.face == Face::PosY && quad.y == 8)
        .count();
    assert_eq!(
        stone_tops, 1,
        "对照组的石头顶面没有合并，整条断言失去分辨力"
    );
}

/// Plant lighting samples the cell directly above (`y + 1`) rather than self or
/// any other neighbor, checked with distinct light values on every neighbor.
#[test]
fn plant_light_is_sampled_from_the_cell_above() {
    let mut bytes = plant_input();
    set_block(&mut bytes, 8, 8, 8, WHEAT_ID);
    let mut levels = vec![0; LIGHT_VOLUME];
    levels[light_slot(8, 8, 8)] = 0x12;
    levels[light_slot(8, 9, 8)] = 0x9a;
    levels[light_slot(8, 7, 8)] = 0x34;
    levels[light_slot(7, 8, 8)] = 0x56;
    levels[light_slot(9, 8, 8)] = 0x78;
    levels[light_slot(8, 8, 7)] = 0xbc;
    levels[light_slot(8, 8, 9)] = 0xde;
    let quads = mesh_with_light(bytes, levels);

    let plant: Vec<Quad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.material == WHEAT_MATERIAL)
        .collect();
    assert_eq!(plant.len(), PLANT_QUADS_PER_CELL);
    assert!(
        plant.iter().all(|quad| quad.light == 0x9a),
        "植物 quad 的光照必须取上方格 0x9a，实测 {:?}",
        plant.iter().map(|quad| quad.light).collect::<Vec<_>>()
    );
}

/// Short output slices return `OutputOverflow` rather than truncating plant quads.
#[test]
fn plant_output_overflow_is_reported() {
    let mut bytes = plant_input();
    set_block(&mut bytes, 8, 8, 8, WHEAT_ID);
    let input = parse(bytes);
    let light = dark_light();
    let mut output = [0; PLANT_QUADS_PER_CELL - 1];
    assert_eq!(
        mesh_section(&input, &light, &mut output),
        Err(MeshError::OutputOverflow)
    );
}

/// A section completely filled with plants emits `4 * 4096` quads, staying
/// within the `6 * 4096` section output capacity bound.
#[test]
fn a_section_full_of_plants_stays_within_the_fixed_bound() {
    let mut bytes = plant_input();
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                set_block(&mut bytes, x, y, z, WHEAT_ID);
            }
        }
    }
    let input = parse(bytes);
    let light = dark_light();
    let mut output = vec![0; 6 * 4096];
    let count = mesh_section(&input, &light, &mut output).unwrap();
    assert_eq!(count, PLANT_QUADS_PER_CELL * 4096);
    assert!(
        count <= 6 * 4096,
        "植物的每格上界超过了普通方块的 6，Go 侧 maxNativeQuads 不再覆盖最坏情况"
    );
}
