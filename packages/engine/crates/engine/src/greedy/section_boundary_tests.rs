//! 3x3x3 section-neighborhood boundary tests for greedy meshing, verifying
//! that border blocks cull faces against adjacent sections. Shared fixtures
//! live in `greedy/support_tests.rs`.

use super::mesh_section;
use super::support_tests::{STONE_ID, base_input, dark_light, parse, set_block};

#[test]
fn missing_neighbor_blocks_the_boundary_face() {
    let mut bytes = base_input();
    set_block(&mut bytes, 0, 8, 8, STONE_ID);
    set_block(&mut bytes, -1, 8, 8, STONE_ID);
    let input = parse(bytes);
    let light = dark_light();
    let mut output = [0; 6];
    let count = mesh_section(&input, &light, &mut output).unwrap();

    assert_eq!(count, 5);
    assert!(
        !output[..count]
            .iter()
            .any(|packed| packed & 0xf == 0 && (packed >> 20) & 7 == 0)
    );
}
