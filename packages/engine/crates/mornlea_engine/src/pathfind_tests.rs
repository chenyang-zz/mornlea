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
    find_path(&grid, start, goal, &mut scratch).unwrap();
    // Reusing generation one after wrap must not retain the first search's closed marks.
    scratch.space.current = u32::MAX;
    let reversed = find_path(&grid, goal, start, &mut scratch).unwrap();
    assert_eq!(reversed.waypoints(), &[goal, start]);
}
