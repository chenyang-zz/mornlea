use super::*;
use crate::native::contracts::pathfind::{MAX_GRID_CELLS, PathBlockTable, PathType};

const AIR: u16 = 0;
const STONE: u16 = 2;
const WATER: u16 = 27;
const DOOR_CLOSED: u16 = 62;
const DOOR_OPEN: u16 = 63;
const DOOR_UPPER: u16 = 70;

fn cell(x: i32, y: i32, z: i32) -> PathCell {
    PathCell { x, y, z }
}

fn world_table() -> PathBlockTable {
    PathBlockTable::try_from_entries(&[
        (AIR, PathType::Open),
        (WATER, PathType::Water),
        (DOOR_CLOSED, PathType::DoorWoodClosed),
        (DOOR_OPEN, PathType::DoorOpen),
        (DOOR_UPPER, PathType::Open),
    ])
    .unwrap()
}

fn make_grid(
    origin: PathCell,
    size: [u32; 3],
    table: PathBlockTable,
    write: impl Fn(i32, i32, i32) -> u16,
) -> PathGrid {
    let total = size[0] as usize * size[1] as usize * size[2] as usize;
    let mut blocks = Vec::with_capacity(total);
    for x in 0..size[0] as i32 {
        for z in 0..size[2] as i32 {
            for y in 0..size[1] as i32 {
                blocks.push(write(origin.x + x, origin.y + y, origin.z + z));
            }
        }
    }
    PathGrid::try_new(origin, size, blocks.into_boxed_slice(), table, Vec::new()).unwrap()
}

fn run(grid: &PathGrid, start: PathCell, goal: PathCell) -> Result<PathResult, PathError> {
    let cells = grid.blocks.len();
    let mut scratch = PathScratch::try_with_capacity(cells).unwrap();
    find_path(grid, start, goal, &mut scratch)
}

#[test]
fn path_scratch_generation_wrap_retires_closed_cells() {
    let grid = PathGrid::try_new(
        cell(0, 0, 0),
        [2, 3, 1],
        vec![STONE, AIR, AIR, STONE, AIR, AIR].into_boxed_slice(),
        PathBlockTable::from_passable_ids(&[AIR]).unwrap(),
        Vec::new(),
    )
    .unwrap();
    let start = cell(0, 1, 0);
    let goal = cell(1, 1, 0);
    let mut scratch = PathScratch::try_with_capacity(6).unwrap();
    assert_eq!(scratch.capacity(), 6);
    let forward = find_path(&grid, start, goal, &mut scratch).unwrap();
    assert!(forward.reached());
    // Reusing generation one after wrap must not retain the first search's closed marks.
    scratch.space.current = u32::MAX;
    let reversed = find_path(&grid, goal, start, &mut scratch).unwrap();
    assert!(reversed.reached());
    assert_eq!(reversed.waypoints(), &[goal, start]);
}

#[test]
fn path_block_table_static_owned_equality_and_trimming() {
    static TYPES: [PathType; 90] = PathBlockTable::pack_table(&[
        (AIR, AIR, PathType::Open),
        (WATER, WATER, PathType::Water),
        (DOOR_CLOSED, DOOR_CLOSED, PathType::DoorWoodClosed),
        (DOOR_OPEN, DOOR_OPEN, PathType::DoorOpen),
        (DOOR_UPPER, DOOR_UPPER, PathType::Open),
    ]);
    let static_table = PathBlockTable::from_static(&TYPES);
    let owned_table = world_table();
    assert_eq!(static_table, owned_table);
    assert!(static_table.grid_has_water(&[WATER]));
    assert!(owned_table.grid_has_water(&[WATER]));

    let overridden = PathBlockTable::try_from_entries(&[
        (AIR, PathType::Open),
        (WATER, PathType::Water),
        (WATER, PathType::Blocked),
        (65535, PathType::Open),
        (65535, PathType::Blocked),
    ])
    .unwrap();
    let air_only = PathBlockTable::from_passable_ids(&[AIR]).unwrap();
    assert_eq!(overridden, air_only);
    assert!(!overridden.grid_has_water(&[WATER]));
    assert_eq!(static_table.path_type(DOOR_OPEN), PathType::DoorOpen);
    assert_eq!(
        static_table.path_type(DOOR_CLOSED),
        PathType::DoorWoodClosed
    );
    assert_eq!(static_table.path_type(90), PathType::Blocked);
    assert_eq!(static_table.path_type(u16::MAX), PathType::Blocked);
    assert!(static_table.is_passable(AIR));
    assert!(static_table.is_passable(WATER));
    assert!(static_table.is_passable(DOOR_OPEN));
    assert!(!static_table.is_passable(STONE));
    assert!(!static_table.is_passable(DOOR_CLOSED));
    assert!(!static_table.is_passable(u16::MAX));
}

#[test]
fn packed_heap_entry_handles_maximum_cell_indices() {
    let width = (MAX_GRID_CELLS / 3) as u32;
    let mut blocks = Vec::with_capacity(width as usize * 3);
    for _ in 0..width {
        blocks.extend_from_slice(&[STONE, AIR, AIR]);
    }
    let grid = PathGrid::try_new(
        cell(0, 0, 0),
        [width, 3, 1],
        blocks.into_boxed_slice(),
        PathBlockTable::from_passable_ids(&[AIR]).unwrap(),
        Vec::new(),
    )
    .unwrap();
    let mut scratch = PathScratch::try_with_capacity(width as usize * 3).unwrap();
    let start = cell(width as i32 - 5, 1, 0);
    let goal = cell(width as i32 - 1, 1, 0);
    let result = find_path(&grid, start, goal, &mut scratch).unwrap();
    assert!(result.reached());
    assert_eq!(
        result.waypoints(),
        &[
            cell(width as i32 - 5, 1, 0),
            cell(width as i32 - 4, 1, 0),
            cell(width as i32 - 3, 1, 0),
            cell(width as i32 - 2, 1, 0),
            cell(width as i32 - 1, 1, 0),
        ]
    );
}

#[test]
fn drops_one_to_three_allowed_four_rejected_and_clearance_checked() {
    let table = PathBlockTable::from_passable_ids(&[AIR]).unwrap();
    for drop in 1..=3_i32 {
        let grid = make_grid(cell(0, 0, 0), [2, 8, 1], table.clone(), |x, y, _| {
            if (x == 0 && y == 4) || (x == 1 && y == 4 - drop) {
                STONE
            } else {
                AIR
            }
        });
        let res = run(&grid, cell(0, 5, 0), cell(1, 5 - drop, 0)).unwrap();
        assert!(res.reached(), "drop {drop} must reach");
        assert_eq!(res.waypoints(), &[cell(0, 5, 0), cell(1, 5 - drop, 0)]);
    }

    // Four-block drop exceeds MAX_FALL_DISTANCE and cannot make partial progress.
    let drop4 = make_grid(cell(0, 0, 0), [2, 8, 1], table.clone(), |x, y, _| {
        if (x == 0 && y == 4) || (x == 1 && y == 0) {
            STONE
        } else {
            AIR
        }
    });
    assert_eq!(
        run(&drop4, cell(0, 5, 0), cell(1, 1, 0)),
        Err(PathError::Unreachable)
    );

    // Low ceiling at destination head (ly + 1) blocks stepping off into a 2-block drop.
    let ceiling_blocked = make_grid(cell(0, 0, 0), [2, 8, 1], table.clone(), |x, y, _| {
        if (x == 0 && y == 4) || (x == 1 && y == 2) || (x == 1 && y == 6) {
            STONE
        } else {
            AIR
        }
    });
    assert_eq!(
        run(&ceiling_blocked, cell(0, 5, 0), cell(1, 3, 0)),
        Err(PathError::Unreachable)
    );

    // Mid-drop obstacle at y=4 stops a 3-block drop to y=2 even if y=5..6 are clear.
    let mid_blocked = make_grid(cell(0, 0, 0), [2, 8, 1], table, |x, y, _| {
        if (x == 0 && y == 4) || (x == 1 && y == 4) || (x == 1 && y == 1) {
            STONE
        } else {
            AIR
        }
    });
    let res = run(&mid_blocked, cell(0, 5, 0), cell(1, 2, 0)).unwrap();
    // Can step onto the ledge at (1, 5, 0), which is closer to (1, 2, 0) than (0, 5, 0).
    assert!(!res.reached());
    assert_eq!(res.waypoints(), &[cell(0, 5, 0), cell(1, 5, 0)]);
}

#[test]
fn window_33x9x33_vertical_drop_boundaries() {
    let table = PathBlockTable::from_passable_ids(&[AIR]).unwrap();
    // From middle ly=4, a 3-block drop lands at ly=1 with support at ly=0.
    let drop_from_mid = make_grid(cell(0, 0, 0), [33, 9, 33], table.clone(), |x, y, z| {
        if z == 16 && ((x == 16 && y == 3) || (x == 17 && y == 0)) {
            STONE
        } else {
            AIR
        }
    });
    let ok = run(&drop_from_mid, cell(16, 4, 16), cell(17, 1, 16)).unwrap();
    assert!(ok.reached());
    assert_eq!(ok.waypoints(), &[cell(16, 4, 16), cell(17, 1, 16)]);

    // From ly=3, a 3-block drop would land at ly=0 which has no support cell in-grid.
    let drop_to_ly0 = make_grid(cell(0, 0, 0), [33, 9, 33], table.clone(), |x, y, z| {
        if z == 16 && x == 16 && y == 2 {
            STONE
        } else {
            AIR
        }
    });
    assert_eq!(
        run(&drop_to_ly0, cell(16, 3, 16), cell(17, 0, 16)),
        Err(PathError::Unreachable)
    );

    // From ly=5, dropping to ly=1 is 4 blocks and rejected.
    let drop4 = make_grid(cell(0, 0, 0), [33, 9, 33], table, |x, y, z| {
        if z == 16 && ((x == 16 && y == 4) || (x == 17 && y == 0)) {
            STONE
        } else {
            AIR
        }
    });
    assert_eq!(
        run(&drop4, cell(16, 5, 16), cell(17, 1, 16)),
        Err(PathError::Unreachable)
    );
}

#[test]
fn diagonals_anti_corner_cutting_and_no_two_cell_leap() {
    let table = PathBlockTable::from_passable_ids(&[AIR]).unwrap();
    // Open 3x3 floor: direct diagonal step to all four diagonal corners.
    let open = make_grid(cell(0, 0, 0), [3, 3, 3], table.clone(), |_, y, _| {
        if y == 0 { STONE } else { AIR }
    });
    for (gx, gz) in [(2, 2), (2, 0), (0, 2), (0, 0)] {
        let res = run(&open, cell(1, 1, 1), cell(gx, 1, gz)).unwrap();
        assert!(res.reached());
        assert_eq!(res.waypoints(), &[cell(1, 1, 1), cell(gx, 1, gz)]);
    }

    // Pillar at (1, 1, 0) blocks diagonal NE from (0, 1, 0) to (1, 1, 1) even though climbable.
    let corner_step = make_grid(cell(0, 0, 0), [2, 4, 2], table.clone(), |x, y, z| {
        if y == 0 || (x == 1 && z == 0 && y == 1) {
            STONE
        } else {
            AIR
        }
    });
    let around = run(&corner_step, cell(0, 1, 0), cell(1, 1, 1)).unwrap();
    assert!(around.reached());
    assert_eq!(
        around.waypoints(),
        &[cell(0, 1, 0), cell(0, 1, 1), cell(1, 1, 1)]
    );

    // One-cell gap has no 2-cell leap transition.
    let gap = make_grid(cell(0, 0, 0), [3, 3, 1], table, |x, y, _| {
        if y == 0 && (x == 0 || x == 2) {
            STONE
        } else {
            AIR
        }
    });
    assert_eq!(
        run(&gap, cell(0, 1, 0), cell(2, 1, 0)),
        Err(PathError::Unreachable)
    );
}

#[test]
fn partial_paths_for_wall_out_of_grid_and_budget() {
    let table = PathBlockTable::from_passable_ids(&[AIR]).unwrap();
    // Wall splits grid: reaches frontier cell (2, 1, 0) with reached == false.
    let walled = make_grid(cell(0, 0, 0), [6, 3, 1], table.clone(), |x, y, _| {
        if y == 0 || x == 3 { STONE } else { AIR }
    });
    let partial = run(&walled, cell(0, 1, 0), cell(5, 1, 0)).unwrap();
    assert!(!partial.reached());
    assert_eq!(
        partial.waypoints(),
        &[cell(0, 1, 0), cell(1, 1, 0), cell(2, 1, 0)]
    );

    // Out-of-grid goal walks to nearest grid edge with reached == false.
    let edge = run(&walled, cell(0, 1, 0), cell(100, 1, 0)).unwrap();
    assert!(!edge.reached());
    assert_eq!(edge.waypoints().last(), Some(&cell(2, 1, 0)));

    // Corridor of 4097 cells: budget exhausts after 4096 pops and returns partial path to x=4095.
    let long = make_grid(
        cell(0, 0, 0),
        [MAX_EXPANSIONS as u32 + 1, 3, 1],
        table.clone(),
        |_, y, _| if y == 0 { STONE } else { AIR },
    );
    let partial_budget = run(&long, cell(0, 1, 0), cell(MAX_EXPANSIONS as i32, 1, 0)).unwrap();
    assert!(!partial_budget.reached());
    assert_eq!(
        partial_budget.waypoints().last(),
        Some(&cell(MAX_EXPANSIONS as i32 - 1, 1, 0))
    );

    // Budget exhausted with no node strictly closer than start returns Err(BudgetExceeded).
    // Start at x=0, goal at x=-10 (outside grid on -X side), only +X corridor exists.
    let away = make_grid(
        cell(0, 0, 0),
        [MAX_EXPANSIONS as u32 + 2, 3, 1],
        table,
        |_, y, _| if y == 0 { STONE } else { AIR },
    );
    assert_eq!(
        run(&away, cell(0, 1, 0), cell(-10, 1, 0)),
        Err(PathError::BudgetExceeded)
    );
}

#[test]
fn path_type_malus_water_doors_and_dry_fast_path() {
    assert_eq!(PathType::Blocked.malus(), -1.0);
    assert_eq!(PathType::DoorWoodClosed.malus(), -1.0);
    assert_eq!(PathType::Water.malus(), 8.0);
    assert_eq!(PathType::WaterBorder.malus(), 8.0);
    assert_eq!(PathType::Open.malus(), 0.0);
    assert_eq!(PathType::Walkable.malus(), 0.0);
    assert_eq!(PathType::DoorOpen.malus(), 0.0);

    // Dry grid sets has_water == false even when table includes Water.
    let dry = make_grid(cell(0, 0, 0), [3, 3, 1], world_table(), |_, y, _| {
        if y == 0 { STONE } else { AIR }
    });
    assert!(!dry.has_water);
    assert_eq!(node_path_type(&dry, cell(1, 1, 0)), PathType::Walkable);

    // Water pond with dry detour around z=2..3 avoids water (malus 8.0) and WaterBorder (malus 8.0).
    let pond = make_grid(cell(0, 0, 0), [5, 3, 5], world_table(), |x, y, z| {
        if y == 0 {
            STONE
        } else if y == 1 && z == 0 && (1..=3).contains(&x) {
            WATER
        } else {
            AIR
        }
    });
    assert!(pond.has_water);
    assert_eq!(node_path_type(&pond, cell(2, 1, 0)), PathType::Water);
    assert_eq!(node_path_type(&pond, cell(2, 1, 1)), PathType::WaterBorder);
    assert_eq!(node_path_type(&pond, cell(2, 1, 2)), PathType::Walkable);
    let detour = run(&pond, cell(0, 1, 0), cell(4, 1, 0)).unwrap();
    assert!(detour.reached());
    assert!(
        detour
            .waypoints()
            .iter()
            .all(|&wp| block_at(&pond, wp.x, wp.y, wp.z) != Some(WATER)),
        "dry detour must avoid wading through water: {:?}",
        detour.waypoints()
    );

    // Open door lets actor walk through; closed door blocks and cannot be stood on.
    let doors = make_grid(cell(0, 0, 0), [3, 5, 2], world_table(), |x, y, z| {
        if y == 0 {
            STONE
        } else if x == 1 && y == 1 {
            if z == 0 { DOOR_OPEN } else { DOOR_CLOSED }
        } else if x == 1 && y == 2 {
            DOOR_UPPER
        } else {
            AIR
        }
    });
    assert_eq!(node_path_type(&doors, cell(1, 1, 0)), PathType::DoorOpen);
    assert!(is_standing(&doors, cell(1, 1, 0)));
    assert_eq!(
        node_path_type(&doors, cell(1, 1, 1)),
        PathType::DoorWoodClosed
    );
    assert!(!is_standing(&doors, cell(1, 1, 1)));
    // Cannot stand on top of either an open or closed door leaf.
    assert_eq!(node_path_type(&doors, cell(1, 2, 0)), PathType::Open);
    assert_eq!(node_path_type(&doors, cell(1, 2, 1)), PathType::Open);
    assert!(!is_standing(&doors, cell(1, 2, 0)));
    assert!(!is_standing(&doors, cell(1, 2, 1)));
    let through_open = run(&doors, cell(0, 1, 0), cell(2, 1, 0)).unwrap();
    assert!(through_open.reached());
    assert_eq!(
        through_open.waypoints(),
        &[cell(0, 1, 0), cell(1, 1, 0), cell(2, 1, 0)]
    );
    // In a 1-wide closed-door corridor, cannot pass or climb over the closed door.
    let closed_only = make_grid(cell(0, 0, 0), [3, 5, 1], world_table(), |x, y, _| {
        if y == 0 {
            STONE
        } else if x == 1 && y == 1 {
            DOOR_CLOSED
        } else if x == 1 && y == 2 {
            DOOR_UPPER
        } else {
            AIR
        }
    });
    assert_eq!(
        run(&closed_only, cell(0, 1, 0), cell(2, 1, 0)),
        Err(PathError::Unreachable)
    );
}

#[test]
fn water_scan_range_boundaries_and_non_contiguous_table() {
    let range_table = PathBlockTable::try_from_entries(&[
        (0, PathType::Open),
        (3, PathType::Water),
        (4, PathType::Water),
        (5, PathType::Water),
    ])
    .unwrap();
    for (id, expected) in [(2, false), (3, true), (4, true), (5, true), (6, false)] {
        let grid = make_grid(cell(0, 0, 0), [1, 1, 1], range_table.clone(), |_, _, _| id);
        assert_eq!(grid.has_water, expected, "range id {id}");
    }

    let split_table = PathBlockTable::try_from_entries(&[
        (0, PathType::Open),
        (2, PathType::Water),
        (5, PathType::Water),
    ])
    .unwrap();
    for (id, expected) in [(1, false), (2, true), (3, false), (4, false), (5, true)] {
        let grid = make_grid(cell(0, 0, 0), [1, 1, 1], split_table.clone(), |_, _, _| id);
        assert_eq!(grid.has_water, expected, "non-contiguous id {id}");
    }
}

#[test]
fn oriented_open_door_panels_block_panel_edges_and_diagonals() {
    const POS_X: u16 = 63;
    const POS_Z: u16 = 65;
    const NEG_X: u16 = 67;
    const NEG_Z: u16 = 69;
    let table = PathBlockTable::try_from_entries(&[
        (AIR, PathType::Open),
        (POS_X, PathType::DoorOpenPosX),
        (POS_Z, PathType::DoorOpenPosZ),
        (NEG_X, PathType::DoorOpenNegX),
        (NEG_Z, PathType::DoorOpenNegZ),
        (DOOR_UPPER, PathType::Open),
    ])
    .unwrap();

    for (door, expect) in [
        (POS_Z, Some((true, cell(2, 1, 1)))),
        (NEG_Z, Some((true, cell(2, 1, 1)))),
        (POS_X, Some((false, cell(1, 1, 1)))),
        (NEG_X, None),
    ] {
        let grid = make_grid(cell(0, 0, 0), [3, 5, 3], table.clone(), |x, y, z| {
            if y == 0 {
                STONE
            } else if x == 1 && z == 1 && y == 1 {
                door
            } else if x == 1 && z == 1 && y == 2 {
                DOOR_UPPER
            } else if x == 1 {
                STONE
            } else {
                AIR
            }
        });
        match expect {
            Some((expect_reached, expect_last)) => {
                let result = run(&grid, cell(0, 1, 1), cell(2, 1, 1)).unwrap();
                assert_eq!(result.reached(), expect_reached, "door={door}");
                assert_eq!(result.waypoints().last(), Some(&expect_last), "door={door}");
            }
            None => {
                assert_eq!(
                    run(&grid, cell(0, 1, 1), cell(2, 1, 1)),
                    Err(PathError::Unreachable),
                    "door={door}"
                );
            }
        }
    }

    // No diagonal corner cut past an open door panel in an open flat room.
    let flat_door = make_grid(cell(0, 0, 0), [3, 5, 3], table.clone(), |x, y, z| {
        if y == 0 {
            STONE
        } else if x == 1 && z == 0 && y == 1 {
            POS_X
        } else if x == 1 && z == 0 && y == 2 {
            DOOR_UPPER
        } else {
            AIR
        }
    });
    let around = run(&flat_door, cell(0, 1, 0), cell(1, 1, 1)).unwrap();
    assert!(around.reached());
    assert!(
        around
            .waypoints()
            .windows(2)
            .all(|pair| !(pair[0] == cell(0, 1, 0) && pair[1] == cell(1, 1, 1))),
        "must not cut diagonally past door panel: {:?}",
        around.waypoints()
    );
    assert_eq!(around.waypoints().len(), 3, "{:?}", around.waypoints());
    assert!(
        around.waypoints()[1] == cell(0, 1, 1) || around.waypoints()[1] == cell(1, 1, 0),
        "must detour cardinally past door panel: {:?}",
        around.waypoints()
    );

    // Dropping into a door cell rejects an entry-face panel and allows a side panel.
    for (door, expect_reached) in [(NEG_X, false), (POS_Z, true)] {
        let drop_grid = make_grid(cell(0, 0, 0), [2, 6, 1], table.clone(), |x, y, _| {
            if y == 0 || (x == 0 && y == 1) {
                STONE
            } else if x == 1 && y == 1 {
                door
            } else if x == 1 && y == 2 {
                DOOR_UPPER
            } else {
                AIR
            }
        });
        let drop = run(&drop_grid, cell(0, 2, 0), cell(1, 1, 0));
        if expect_reached {
            assert!(drop.unwrap().reached(), "drop door={door}");
        } else {
            assert_eq!(drop, Err(PathError::Unreachable), "drop door={door}");
        }
    }
}

#[test]
fn rising_diagonal_rejects_low_side_ceilings_and_detours() {
    let table = world_table();

    // Both side ceilings at local y=3 block the direct diagonal climb from (0,1,0) to (1,2,1),
    // so the search detours through the outer corridor at x=2.
    let detour_grid = make_grid(cell(0, 0, 0), [3, 5, 2], table.clone(), |x, y, z| {
        if y == 0 || (x == 1 && y == 1 && z == 1) {
            STONE
        } else if y == 3 && ((x == 1 && z == 0) || (x == 0 && z == 1)) {
            STONE
        } else {
            AIR
        }
    });
    let detour = run(&detour_grid, cell(0, 1, 0), cell(1, 2, 1)).unwrap();
    assert!(detour.reached());
    assert!(
        detour.waypoints().windows(2).all(|pair| {
            let dx = (pair[1].x - pair[0].x).abs();
            let dz = (pair[1].z - pair[0].z).abs();
            let dy = pair[1].y - pair[0].y;
            !(dx == 1 && dz == 1 && dy == 1)
        }),
        "must not climb diagonally past low side ceilings: {:?}",
        detour.waypoints()
    );
    assert!(detour.waypoints().contains(&cell(2, 1, 1)));

    // A single low side ceiling at (1,3,0) still forbids the direct diagonal and uses (0,1,1).
    let one_ceiling = make_grid(cell(0, 0, 0), [2, 5, 2], table.clone(), |x, y, z| {
        if y == 0 || (x == 1 && y == 1 && z == 1) || (x == 1 && y == 3 && z == 0) {
            STONE
        } else {
            AIR
        }
    });
    let single = run(&one_ceiling, cell(0, 1, 0), cell(1, 2, 1)).unwrap();
    assert!(single.reached());
    assert!(
        single
            .waypoints()
            .windows(2)
            .all(|pair| !(pair[0] == cell(0, 1, 0) && pair[1] == cell(1, 2, 1))),
        "single low side ceiling must block rising diagonal: {:?}",
        single.waypoints()
    );
    assert!(single.waypoints().contains(&cell(0, 1, 1)));

    // Tight 2x5x2 grid with both low side ceilings cannot reach the raised corner at all.
    let blocked = make_grid(cell(0, 0, 0), [2, 5, 2], table, |x, y, z| {
        if y == 0 || (x == 1 && y == 1 && z == 1) {
            STONE
        } else if y == 3 && ((x == 1 && z == 0) || (x == 0 && z == 1)) {
            STONE
        } else {
            AIR
        }
    });
    let res = run(&blocked, cell(0, 1, 0), cell(1, 2, 1)).unwrap();
    assert!(!res.reached());
    assert!(res.waypoints().last() != Some(&cell(1, 2, 1)));
}
