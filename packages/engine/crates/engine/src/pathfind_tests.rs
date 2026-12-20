use super::*;
use crate::native::contracts::pathfind::PathBlockTable;

#[test]
fn path_scratch_generation_wrap_retires_closed_cells() {
    let grid = PathGrid::try_new(
        PathCell { x: 0, y: 0, z: 0 },
        [2, 3, 1],
        vec![2, 0, 0, 2, 0, 0].into_boxed_slice(),
        PathBlockTable::from_passable_ids(&[0]).unwrap(),
        Vec::new(),
    )
    .unwrap();
    let start = PathCell { x: 0, y: 1, z: 0 };
    let goal = PathCell { x: 1, y: 1, z: 0 };
    let mut scratch = PathScratch::try_with_capacity(6).unwrap();
    assert_eq!(scratch.capacity(), 6);
    find_path(&grid, start, goal, &mut scratch).unwrap();
    // Reusing generation one after wrap must not retain the first search's closed marks.
    scratch.space.current = u32::MAX;
    let reversed = find_path(&grid, goal, start, &mut scratch).unwrap();
    assert_eq!(reversed.waypoints(), &[goal, start]);
}

#[test]
fn passable_bitset_handles_word_boundaries_and_static_equality() {
    static WORDS: [u64; 1024] = PathBlockTable::pack_passable_ids(&[0, 63, 64, 89, 65535]);
    let static_table = PathBlockTable::from_static(&WORDS);
    let owned_table = PathBlockTable::from_passable_ids(&[0, 63, 64, 89, 65535]).unwrap();
    assert_eq!(static_table, owned_table);
    for id in [0u16, 63, 64, 89, 65535] {
        assert!(static_table.is_passable(id));
        assert!(owned_table.is_passable(id));
    }
    for id in [1u16, 62, 65, 88, 90, 65534] {
        assert!(!static_table.is_passable(id));
        assert!(!owned_table.is_passable(id));
    }
}

#[test]
fn packed_heap_entry_handles_maximum_cell_indices() {
    let width = (crate::native::contracts::pathfind::MAX_GRID_CELLS / 3) as u32;
    let mut blocks = Vec::with_capacity(width as usize * 3);
    for _ in 0..width {
        blocks.extend_from_slice(&[2, 0, 0]);
    }
    let grid = PathGrid::try_new(
        PathCell { x: 0, y: 0, z: 0 },
        [width, 3, 1],
        blocks.into_boxed_slice(),
        PathBlockTable::from_passable_ids(&[0]).unwrap(),
        Vec::new(),
    )
    .unwrap();
    let mut scratch = PathScratch::try_with_capacity(width as usize * 3).unwrap();
    let start = PathCell {
        x: width as i32 - 5,
        y: 1,
        z: 0,
    };
    let goal = PathCell {
        x: width as i32 - 1,
        y: 1,
        z: 0,
    };
    let result = find_path(&grid, start, goal, &mut scratch).unwrap();
    assert_eq!(
        result.waypoints(),
        &[
            start,
            PathCell {
                x: width as i32 - 3,
                y: 1,
                z: 0
            },
            goal,
        ]
    );
}
