//! Fluid corner-height tests (sloped water geometry) for greedy meshing.
//! Shared fixtures live in `greedy/support_tests.rs`.

use super::mesh_section;
use super::support_tests::{ENTRY_BYTES, REGISTRY_OFFSET, dark_light, parse, set_block};
use crate::quad::{Face, Quad};

// ---- Sloped water surface geometry ---------------------------------
//
// Fixture registry: 0 = air, 1 = stone (also barrier), 10..=17 = fluid
// levels 0..=7 with `fluid_height = 14 - level` (`h_raw`). Stone shows
// against air and all water levels; water shows only against air.

const WATER_COUNT: usize = 8;
const WATER_ENTRIES: usize = 2 + WATER_COUNT;
const WATER_BASE_ID: u16 = 10;

/// Returns the block ID for fluid `level` (`0..=7`).
fn water_id(level: u8) -> u16 {
    WATER_BASE_ID + u16::from(level)
}

/// Returns the isolated 4-bit raw height for `level`: source = 14, weakest = 7.
fn water_raw(level: u8) -> u8 {
    14 - level
}

fn water_input() -> Vec<u8> {
    let mut bytes = vec![0; REGISTRY_OFFSET + WATER_ENTRIES * ENTRY_BYTES + WATER_ENTRIES * 8];
    bytes[0..4].copy_from_slice(b"MGM1");
    bytes[8..10].copy_from_slice(&(WATER_ENTRIES as u16).to_le_bytes());
    bytes[10..12].copy_from_slice(&1_u16.to_le_bytes());
    bytes[12..14].copy_from_slice(&0_u16.to_le_bytes());
    bytes[14..16].copy_from_slice(&1_u16.to_le_bytes());

    let mut write_entry = |index: usize, id: u16, opaque: bool, fluid_height: u8| {
        let entry = REGISTRY_OFFSET + index * ENTRY_BYTES;
        bytes[entry..entry + 2].copy_from_slice(&id.to_le_bytes());
        bytes[entry + 2] = u8::from(opaque);
        for face in 0..6 {
            let material = if id == 1 { 1_u16 } else { 100 };
            bytes[entry + 4 + face * 2..entry + 6 + face * 2]
                .copy_from_slice(&material.to_le_bytes());
        }
        bytes[entry + 16] = fluid_height;
        bytes[entry + 17] = u8::from(fluid_height != 0);
    };
    write_entry(0, 0, false, 0);
    write_entry(1, 1, true, 0);
    for level in 0..WATER_COUNT {
        write_entry(
            2 + level,
            water_id(level as u8),
            false,
            water_raw(level as u8),
        );
    }

    // Visibility rows: stone vs air (col 0) and water (cols 2..=9); water vs air only.
    let stone_row: u64 = 1 | (((1_u64 << WATER_COUNT) - 1) << 2);
    for index in 0..WATER_ENTRIES {
        let row: u64 = match index {
            0 => 0,
            1 => stone_row,
            _ => 1,
        };
        let offset = REGISTRY_OFFSET + WATER_ENTRIES * ENTRY_BYTES + index * 8;
        bytes[offset..offset + 8].copy_from_slice(&row.to_le_bytes());
    }
    bytes
}

/// Meshes a water fixture and unpacks all emitted quads.
fn mesh_water(bytes: Vec<u8>) -> Vec<Quad> {
    let input = parse(bytes);
    let light = dark_light();
    let mut output = vec![0; 6 * 4096];
    let count = mesh_section(&input, &light, &mut output).unwrap();
    output[..count].iter().copied().map(Quad::unpack).collect()
}

/// Finds the `+Y` top quad at `(x, y, z)`.
fn top_face(quads: &[Quad], x: u8, y: u8, z: u8) -> Quad {
    *quads
        .iter()
        .find(|quad| quad.face == Face::PosY && quad.x == x && quad.y == y && quad.z == z)
        .unwrap_or_else(|| panic!("缺少 ({x},{y},{z}) 的顶面"))
}

/// Finds the `-X` side quad at `(x, y, z)`.
fn neg_x_face(quads: &[Quad], x: u8, y: u8, z: u8) -> Quad {
    *quads
        .iter()
        .find(|quad| quad.face == Face::NegX && quad.x == x && quad.y == y && quad.z == z)
        .unwrap_or_else(|| panic!("缺少 ({x},{y},{z}) 的 -X 侧面"))
}

/// Exhaustively verifies all 8 fluid levels: an isolated cell sets all four
/// top corners to `h_raw = 14 - level` on a `1x1` quad.
#[test]
fn isolated_cell_height_is_fourteen_minus_level() {
    for level in 0..8_u8 {
        let mut bytes = water_input();
        set_block(&mut bytes, 8, 8, 8, water_id(level));
        let quads = mesh_water(bytes);
        let top = top_face(&quads, 8, 8, 8);
        assert_eq!(
            top.corners,
            [water_raw(level); 4],
            "level={level} 的孤立水格四角应全为 h_raw"
        );
        assert_eq!((top.w, top.h), (1, 1), "水面必须按 1×1 出面");
    }
    // Weakest level still renders at half-cell height (`7` -> `8/16`), non-degenerate.
    assert_eq!(water_raw(7), 7);
}

/// Fluid cells directly beneath another fluid cell suppress their top face and
/// promote side upper corners to full-cell height `15` for seamless columns.
#[test]
fn water_column_interior_is_full_height() {
    let mut bytes = water_input();
    // Use level 7 so missing full-height promotion would visibly drop to 7.
    set_block(&mut bytes, 8, 8, 8, water_id(7));
    set_block(&mut bytes, 8, 9, 8, water_id(7));
    let quads = mesh_water(bytes);

    let side = neg_x_face(&quads, 8, 8, 8);
    assert_eq!(side.corners, [0, 15, 15, 0], "水柱内部侧面上沿应满格");
    assert!(
        !quads
            .iter()
            .any(|quad| quad.face == Face::PosY && quad.y == 8),
        "水柱内部不应出顶面"
    );

    // Control: the top cell has air above and returns to `h_raw = 7`.
    assert_eq!(top_face(&quads, 8, 9, 8).corners, [7; 4]);
}

/// Across all 56 ordered distinct level pairs, adjacent water cells share equal
/// corner heights along their shared edge with `weak <= shared < strong`:
/// strict upper bound rules out max-based height rules while `>=` accommodates
/// adjacent levels differing by 1 (`floor((a + b) / 2) == weak`).
#[test]
fn adjacent_levels_share_one_continuous_edge_height() {
    let mut checked = 0;
    let mut strictly_above_weak = 0;
    for a in 0..8_u8 {
        for b in 0..8_u8 {
            if a == b {
                continue;
            }
            let mut bytes = water_input();
            set_block(&mut bytes, 8, 8, 8, water_id(a));
            set_block(&mut bytes, 9, 8, 8, water_id(b));
            let quads = mesh_water(bytes);

            let left = top_face(&quads, 8, 8, 8);
            let right = top_face(&quads, 9, 8, 8);
            // For `PosY` (`u = z, v = x`), corners 3 and 2 of the left cell
            // (`dx = 1`) match corners 0 and 1 of the right cell (`dx = 0`).
            assert_eq!(
                left.corners[3], right.corners[0],
                "共享边端点必须同高 (a={a}, b={b})"
            );
            assert_eq!(
                left.corners[2], right.corners[1],
                "共享边端点必须同高 (a={a}, b={b})"
            );

            let shared = left.corners[3];
            let (weak, strong) = (
                water_raw(a).min(water_raw(b)),
                water_raw(a).max(water_raw(b)),
            );
            assert!(
                shared >= weak,
                "共享边高度 {shared} 低于较低的孤立高度 {weak} (a={a}, b={b})"
            );
            assert!(
                shared < strong,
                "共享边高度 {shared} 未严格低于较高的孤立高度 {strong} (a={a}, b={b})"
            );
            // Outer corners stay at each cell's isolated height, proving an actual slope.
            assert_eq!(left.corners[0], water_raw(a), "(a={a}, b={b})");
            assert_eq!(right.corners[2], water_raw(b), "(a={a}, b={b})");

            checked += 1;
            if shared > weak {
                strictly_above_weak += 1;
            }
        }
    }
    assert_eq!(checked, 56, "必须遍历全部有序等级对");
    // 42 pairs with `|a - b| >= 2` are strictly above `weak`; 14 pairs with `|a - b| == 1` equal `weak`.
    assert_eq!(
        strictly_above_weak, 42,
        "严格高于较低孤立高度的等级对数不对，斜面分布已退化"
    );
}

/// Higher fluid levels are monotonically no taller than lower levels, with
/// level 0 (source) strictly tallest.
#[test]
fn weaker_levels_are_never_higher() {
    let mut bytes = water_input();
    for level in 0..8_u8 {
        set_block(&mut bytes, i32::from(level) * 2, 8, 8, water_id(level));
    }
    let quads = mesh_water(bytes);

    let mut previous = None;
    let mut source_height = 0;
    for level in 0..8_u8 {
        let top = top_face(&quads, level * 2, 8, 8);
        let height = top.corners[0];
        assert!(
            top.corners.iter().all(|&corner| corner == height),
            "孤立格四角应相等"
        );
        if let Some(previous) = previous {
            assert!(height <= previous, "level={level} 的高度反而升高了");
        }
        if level == 0 {
            source_height = height;
        }
        assert!(height <= source_height, "源方块必须是最高的");
        previous = Some(height);
    }
    assert!(
        source_height > top_face(&quads, 14, 8, 8).corners[0],
        "源与最弱等级必须真的不同高，否则单调性断言是恒真的"
    );
}

/// Corner heights are deterministic across repeated meshing runs.
#[test]
fn corner_heights_are_deterministic_across_runs() {
    let mut bytes = water_input();
    // Mixed fluid levels exercise multi-column integer averaging at most corners.
    for x in 0..12 {
        for z in 0..12 {
            let level = ((x * 5 + z * 3) % 8) as u8;
            set_block(&mut bytes, x, 8, z, water_id(level));
        }
    }
    set_block(&mut bytes, 4, 9, 4, water_id(0));

    let first = mesh_water(bytes.clone());
    let second = mesh_water(bytes);
    assert_eq!(first.len(), second.len());
    assert!(
        first
            .iter()
            .zip(&second)
            .all(|(a, b)| a.corners == b.corners),
        "重复生成的角高度必须逐次相同"
    );
    // Ensure the fixture actually exercised multiple distinct corner heights.
    let mut seen: Vec<u8> = first
        .iter()
        .filter(|quad| quad.face == Face::PosY)
        .map(|quad| quad.corners[0])
        .collect();
    seen.sort_unstable();
    seen.dedup();
    assert!(
        seen.len() >= 3,
        "夹具退化：只出现了 {} 种角高度",
        seen.len()
    );
}

/// Flat water surfaces never greedy-merge: a 16x16 layer emits 256 `1x1` top quads.
#[test]
fn flat_water_surface_emits_unit_quads() {
    let mut bytes = water_input();
    for x in 0..16 {
        for z in 0..16 {
            set_block(&mut bytes, x, 8, z, water_id(0));
        }
    }
    let quads = mesh_water(bytes);
    let tops: Vec<Quad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face == Face::PosY && quad.y == 8)
        .collect();
    assert_eq!(tops.len(), 256);
    assert!(tops.iter().all(|quad| quad.w == 1 && quad.h == 1));
    assert!(tops.iter().all(|quad| quad.corners == [14; 4]));
}
