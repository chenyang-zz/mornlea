//! Deterministic bounded pathfinding checks aligned with Horizon (`5c0aadc`):
//! 1-3 block drops, 4-way diagonals with anti-corner-cutting, partial frontier
//! paths, and typed `PathType` malus costs.

use engine::native::contracts::{
    PathBlockTable, PathCell, PathError, PathGrid, PathResult, PathRevision, PathScratch, PathType,
};
use engine::native::pathfind::{NativePathfind, block_at, find_path, is_standing};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    // Counting is scoped to one test thread so parallel family tests are excluded.
    static SEARCH_ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
    static SEARCH_FAIL_AFTER: Cell<Option<usize>> = const { Cell::new(None) };
}

struct SearchCountingAllocator;

fn record_search_allocation() {
    let _ = SEARCH_ALLOCATIONS.try_with(|count| {
        if let Some(value) = count.get() {
            count.set(Some(value + 1));
        }
    });
}

fn fail_search_allocation() -> bool {
    SEARCH_FAIL_AFTER
        .try_with(|remaining| match remaining.get() {
            Some(0) => {
                remaining.set(None);
                true
            }
            Some(count) => {
                remaining.set(Some(count - 1));
                false
            }
            None => false,
        })
        .unwrap_or(false)
}

unsafe impl GlobalAlloc for SearchCountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_search_allocation();
        if fail_search_allocation() {
            return std::ptr::null_mut();
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record_search_allocation();
        if fail_search_allocation() {
            return std::ptr::null_mut();
        }
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static SEARCH_ALLOCATOR: SearchCountingAllocator = SearchCountingAllocator;

const AIR: u16 = 0;
const STONE: u16 = 2;
const WATER: u16 = 27;
const DOOR_CLOSED: u16 = 62;
const DOOR_OPEN: u16 = 63;
const DOOR_UPPER: u16 = 70;
const BUDGET: usize = 4096;

fn cell(x: i32, y: i32, z: i32) -> PathCell {
    PathCell { x, y, z }
}

fn cells(points: &[(i32, i32, i32)]) -> Vec<PathCell> {
    points.iter().map(|&(x, y, z)| cell(x, y, z)).collect()
}

fn air_table() -> PathBlockTable {
    PathBlockTable::from_passable_ids(&[AIR]).expect("air-only table must build")
}

fn typed_table() -> PathBlockTable {
    PathBlockTable::try_from_entries(&[
        (AIR, PathType::Open),
        (WATER, PathType::Water),
        (DOOR_CLOSED, PathType::DoorWoodClosed),
        (DOOR_OPEN, PathType::DoorOpen),
        (DOOR_UPPER, PathType::Open),
    ])
    .expect("typed table must build")
}

fn build_with_table(
    origin: PathCell,
    size: [u32; 3],
    table: PathBlockTable,
    write: &dyn Fn(i32, i32, i32) -> u16,
    revisions: Vec<PathRevision>,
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
    PathGrid::try_new(origin, size, blocks.into_boxed_slice(), table, revisions)
        .expect("search fixture grid must build")
}

fn build(
    origin: PathCell,
    size: [u32; 3],
    write: &dyn Fn(i32, i32, i32) -> u16,
    revisions: Vec<PathRevision>,
) -> PathGrid {
    build_with_table(origin, size, air_table(), write, revisions)
}

fn flat_floor(origin: PathCell, size: [u32; 3], floor_y: i32) -> PathGrid {
    build(
        origin,
        size,
        &|_, y, _| if y == floor_y { STONE } else { AIR },
        Vec::new(),
    )
}

fn scratch_for(grid: &PathGrid) -> PathScratch {
    let [sx, sy, sz] = grid.size();
    let cells = sx as usize * sy as usize * sz as usize;
    PathScratch::try_with_capacity(cells).expect("scratch must fit the fixture grid")
}

fn search_result(
    grid: &PathGrid,
    start: PathCell,
    goal: PathCell,
) -> Result<PathResult, PathError> {
    let mut scratch = scratch_for(grid);
    find_path(grid, start, goal, &mut scratch)
}

fn assert_waypoints(got: &[PathCell], want: &[PathCell], scene: &str) {
    assert_eq!(
        got.len(),
        want.len(),
        "{scene}: waypoint count = {}, want {} (got {got:?})",
        got.len(),
        want.len(),
    );
    for (index, (g, w)) in got.iter().zip(want.iter()).enumerate() {
        assert_eq!(
            g, w,
            "{scene}: first differing waypoint at index {index}: got {g:?}, want {w:?} (got {got:?})"
        );
    }
}

fn assert_revisions_match_grid(result: &PathResult, grid: &PathGrid, scene: &str) {
    assert_eq!(
        result.revisions(),
        grid.revisions(),
        "{scene}: normalized revision identity must flow into the result"
    );
}

/// Straight corridor walks step by step with no 2-cell leap.
fn corridor() {
    let grid = flat_floor(cell(0, 63, 0), [5, 3, 1], 63);
    let res = search_result(&grid, cell(0, 64, 0), cell(4, 64, 0)).expect("corridor must succeed");
    assert!(res.reached());
    assert_waypoints(
        res.waypoints(),
        &cells(&[(0, 64, 0), (1, 64, 0), (2, 64, 0), (3, 64, 0), (4, 64, 0)]),
        "corridor",
    );
}

/// One-block step up requires headroom above the origin.
fn jump_up_and_headroom() {
    let open = build(
        cell(0, 63, 0),
        [2, 4, 1],
        &|x, y, _| {
            if (x == 0 && y == 63) || (x == 1 && y == 64) {
                STONE
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    let res = search_result(&open, cell(0, 64, 0), cell(1, 65, 0)).expect("jump must succeed");
    assert!(res.reached());
    assert_waypoints(
        res.waypoints(),
        &cells(&[(0, 64, 0), (1, 65, 0)]),
        "jump_up",
    );

    let blocked = build(
        cell(0, 63, 0),
        [2, 4, 1],
        &|x, y, _| {
            if (x == 0 && y == 63) || (x == 1 && y == 64) || (x == 0 && y == 66) {
                STONE
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    assert_eq!(
        search_result(&blocked, cell(0, 64, 0), cell(1, 65, 0)),
        Err(PathError::Unreachable),
        "blocked jump headroom must be unreachable"
    );
}

/// Horizon drop bounds: 1, 2, and 3 block drops succeed; 4-block drops and
/// obstructed drop clearances fail.
fn drops_and_clearances() {
    for drop in 1..=3_i32 {
        let grid = build(
            cell(0, 60, 0),
            [2, 8, 1],
            &|x, y, _| {
                if (x == 0 && y == 64) || (x == 1 && y == 64 - drop) {
                    STONE
                } else {
                    AIR
                }
            },
            Vec::new(),
        );
        let res = search_result(&grid, cell(0, 65, 0), cell(1, 65 - drop, 0))
            .expect("drop within 3 blocks must succeed");
        assert!(res.reached());
        assert_waypoints(
            res.waypoints(),
            &cells(&[(0, 65, 0), (1, 65 - drop, 0)]),
            "drop_within_3",
        );
    }

    let drop4 = build(
        cell(0, 60, 0),
        [2, 8, 1],
        &|x, y, _| {
            if (x == 0 && y == 64) || (x == 1 && y == 60) {
                STONE
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    assert_eq!(
        search_result(&drop4, cell(0, 65, 0), cell(1, 61, 0)),
        Err(PathError::Unreachable),
        "four-block drop must be rejected"
    );

    // Ceiling block at destination head (y=66) prevents stepping off into a 2-block drop.
    let head_blocked = build(
        cell(0, 60, 0),
        [2, 8, 1],
        &|x, y, _| {
            if (x == 0 && y == 64) || (x == 1 && y == 62) || (x == 1 && y == 66) {
                STONE
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    assert_eq!(
        search_result(&head_blocked, cell(0, 65, 0), cell(1, 63, 0)),
        Err(PathError::Unreachable),
        "drop with blocked destination head must be rejected"
    );

    // One-block gap cannot be crossed by a 2-cell leap.
    let gap = build(
        cell(0, 63, 0),
        [3, 3, 1],
        &|x, y, _| {
            if y == 63 && (x == 0 || x == 2) {
                STONE
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    assert_eq!(
        search_result(&gap, cell(0, 64, 0), cell(2, 64, 0)),
        Err(PathError::Unreachable),
        "one-cell gap must not leap"
    );
}

/// 4-way diagonals, anti-corner-cutting, diagonal climb, and diagonal drop.
fn diagonals_and_corners() {
    let open = flat_floor(cell(0, 63, 0), [3, 3, 3], 63);
    let diag = search_result(&open, cell(0, 64, 0), cell(2, 64, 2)).expect("diagonal must work");
    assert!(diag.reached());
    assert_waypoints(
        diag.waypoints(),
        &cells(&[(0, 64, 0), (1, 64, 1), (2, 64, 2)]),
        "open_diagonal",
    );

    // 1-block climbable shoulder blocks cutting across the corner diagonally.
    let corner_pillar = build(
        cell(0, 63, 0),
        [2, 4, 2],
        &|x, y, z| {
            if y == 63 || (x == 1 && z == 0 && y == 64) {
                STONE
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    let detour = search_result(&corner_pillar, cell(0, 64, 0), cell(1, 64, 1))
        .expect("corner detour must work");
    assert!(detour.reached());
    assert_waypoints(
        detour.waypoints(),
        &cells(&[(0, 64, 0), (0, 64, 1), (1, 64, 1)]),
        "anti_corner_cutting",
    );

    // Diagonal 1-block climb succeeds when both cardinal shoulders are flat.
    let diag_climb = build(
        cell(0, 63, 0),
        [2, 4, 2],
        &|x, y, z| {
            if y == 63 || (x == 1 && z == 1 && y == 64) {
                STONE
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    let climbed = search_result(&diag_climb, cell(0, 64, 0), cell(1, 65, 1))
        .expect("diagonal climb must work");
    assert!(climbed.reached());
    assert_waypoints(
        climbed.waypoints(),
        &cells(&[(0, 64, 0), (1, 65, 1)]),
        "diagonal_climb",
    );

    // Diagonal 3-block drop succeeds when both cardinal shoulders are passable without climbing.
    let diag_drop = build(
        cell(0, 60, 0),
        [2, 8, 2],
        &|x, y, z| {
            if (x == 1 && z == 1 && y == 60) || ((x != 1 || z != 1) && y == 63) {
                STONE
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    let dropped = search_result(&diag_drop, cell(0, 64, 0), cell(1, 61, 1))
        .expect("diagonal 3-block drop must work");
    assert!(dropped.reached());
    assert_waypoints(
        dropped.waypoints(),
        &cells(&[(0, 64, 0), (1, 61, 1)]),
        "diagonal_drop_3",
    );
}

/// Water and water-border malus (8.0) steer paths onto dry detours when cheaper,
/// while still permitting wading when water is the only route.
fn water_and_doors() {
    let pond = build_with_table(
        cell(0, 63, 0),
        [5, 3, 5],
        typed_table(),
        &|x, y, z| {
            if y == 63 {
                STONE
            } else if y == 64 && z == 0 && (1..=3).contains(&x) {
                WATER
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    let dry_detour = search_result(&pond, cell(0, 64, 0), cell(4, 64, 0))
        .expect("dry detour around pond must succeed");
    assert!(dry_detour.reached());
    assert!(
        dry_detour
            .waypoints()
            .iter()
            .all(|&wp| block_at(&pond, wp.x, wp.y, wp.z) != Some(WATER)),
        "expected dry detour instead of wading: {:?}",
        dry_detour.waypoints()
    );

    // Narrow channel filled with water forces wading.
    let channel = build_with_table(
        cell(0, 63, 0),
        [4, 3, 1],
        typed_table(),
        &|x, y, _| {
            if y == 63 {
                STONE
            } else if y == 64 && (1..=2).contains(&x) {
                WATER
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    assert!(is_standing(&channel, cell(1, 64, 0)));
    let wade = search_result(&channel, cell(0, 64, 0), cell(3, 64, 0))
        .expect("wading through water channel must succeed");
    assert!(wade.reached());
    assert_waypoints(
        wade.waypoints(),
        &cells(&[(0, 64, 0), (1, 64, 0), (2, 64, 0), (3, 64, 0)]),
        "water_wade",
    );

    // Open door admits passage; closed door blocks passage and yields a partial path.
    let open_door = build_with_table(
        cell(0, 63, 0),
        [4, 4, 1],
        typed_table(),
        &|x, y, _| {
            if y == 63 {
                STONE
            } else if x == 2 && y == 64 {
                DOOR_OPEN
            } else if x == 2 && y == 65 {
                DOOR_UPPER
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    let through = search_result(&open_door, cell(0, 64, 0), cell(3, 64, 0))
        .expect("open door must be passable");
    assert!(through.reached());
    assert_waypoints(
        through.waypoints(),
        &cells(&[(0, 64, 0), (1, 64, 0), (2, 64, 0), (3, 64, 0)]),
        "open_door",
    );

    let closed_door = build_with_table(
        cell(0, 63, 0),
        [4, 4, 1],
        typed_table(),
        &|x, y, _| {
            if y == 63 {
                STONE
            } else if x == 2 && y == 64 {
                DOOR_CLOSED
            } else if x == 2 && y == 65 {
                DOOR_UPPER
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    let stopped = search_result(&closed_door, cell(0, 64, 0), cell(3, 64, 0))
        .expect("closed door yields partial frontier path");
    assert!(!stopped.reached());
    assert_waypoints(
        stopped.waypoints(),
        &cells(&[(0, 64, 0), (1, 64, 0)]),
        "closed_door_partial",
    );
}

/// Equal-cost tie breaks deterministically by clockwise cardinal order (N before S).
fn deterministic_tie_and_decrease_key() {
    let diamond = build(
        cell(0, 63, 0),
        [3, 3, 3],
        &|x, y, z| {
            if y == 63 || (x == 1 && z == 1 && (y == 64 || y == 65)) {
                STONE
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    let res = search_result(&diamond, cell(0, 64, 1), cell(2, 64, 1)).expect("detour must work");
    assert!(res.reached());
    assert_waypoints(
        res.waypoints(),
        &cells(&[(0, 64, 1), (0, 64, 0), (1, 64, 0), (2, 64, 0), (2, 64, 1)]),
        "north_before_south_tie",
    );

    // Direct cell (1, 64, 1) is water; first seen via water (cost 9000) or dry detour
    // around z=2 improves queued cells via decrease-key.
    let decrease = build_with_table(
        cell(0, 63, 0),
        [5, 3, 4],
        typed_table(),
        &|x, y, z| {
            if y == 63 {
                STONE
            } else if y == 64 && x == 1 && z == 0 {
                WATER
            } else {
                AIR
            }
        },
        Vec::new(),
    );
    let improved = search_result(&decrease, cell(0, 64, 0), cell(4, 64, 0))
        .expect("decrease-key detour must succeed");
    assert!(improved.reached());
    assert!(
        improved
            .waypoints()
            .iter()
            .all(|&wp| block_at(&decrease, wp.x, wp.y, wp.z) != Some(WATER))
    );
}

/// Start equals goal on standing ground returns a complete single-cell path.
fn start_equals_goal() {
    let grid = build(
        cell(100, 63, -50),
        [3, 3, 1],
        &|_, y, _| if y == 63 { STONE } else { AIR },
        vec![
            PathRevision {
                chunk: [3, 1],
                revision: 9,
            },
            PathRevision {
                chunk: [1, 2],
                revision: 4,
            },
        ],
    );
    let start = cell(100, 64, -50);
    let mut scratch = scratch_for(&grid);
    let result = find_path(&grid, start, start, &mut scratch).expect("start==goal must succeed");
    assert!(result.reached());
    assert_waypoints(result.waypoints(), &[start], "start_equals_goal");
    assert_revisions_match_grid(&result, &grid, "start_equals_goal");
}

/// Non-standing start fails unreachable; unreachable, non-standing, and
/// out-of-grid goals yield partial paths when strict progress exists.
fn partial_and_unreachable_endpoints() {
    let grid = build(
        cell(0, 63, 0),
        [5, 3, 1],
        &|x, y, _| if y == 63 && x != 2 { STONE } else { AIR },
        Vec::new(),
    );
    assert_eq!(
        search_result(&grid, cell(2, 64, 0), cell(4, 64, 0)),
        Err(PathError::Unreachable),
        "non-standing start must be unreachable"
    );

    let nonstanding_goal = search_result(&grid, cell(0, 64, 0), cell(2, 64, 0))
        .expect("non-standing goal with closer standing cell yields partial path");
    assert!(!nonstanding_goal.reached());
    assert_waypoints(
        nonstanding_goal.waypoints(),
        &cells(&[(0, 64, 0), (1, 64, 0)]),
        "nonstanding_goal_partial",
    );

    let out_of_grid = search_result(&grid, cell(0, 64, 0), cell(40, 64, 0))
        .expect("out-of-grid goal yields partial path to nearest reachable cell");
    assert!(!out_of_grid.reached());
    assert_waypoints(
        out_of_grid.waypoints(),
        &cells(&[(0, 64, 0), (1, 64, 0)]),
        "out_of_grid_partial",
    );
}

/// Expansion budget: 4096-cell corridor reaches goal; 4097-cell corridor returns
/// partial path; budget exhaustion with no strict progress returns BudgetExceeded.
fn budget_boundary() {
    let corridor = |length: i32| {
        build(
            cell(0, 63, -1),
            [length as u32, 3, 3],
            &|_, y, z| if y == 63 && z == 0 { STONE } else { AIR },
            Vec::new(),
        )
    };
    let inside = corridor(BUDGET as i32);
    let ok = search_result(&inside, cell(0, 64, 0), cell(BUDGET as i32 - 1, 64, 0))
        .expect("4096-long corridor goal must succeed");
    assert!(ok.reached());
    assert_eq!(ok.waypoints().len(), BUDGET);

    let outside = corridor(BUDGET as i32 + 1);
    let partial = search_result(&outside, cell(0, 64, 0), cell(BUDGET as i32, 64, 0))
        .expect("4097-long corridor must yield partial path at budget");
    assert!(!partial.reached());
    assert_eq!(partial.waypoints().len(), BUDGET);
    assert_eq!(
        partial.waypoints().last(),
        Some(&cell(BUDGET as i32 - 1, 64, 0))
    );

    // Budget exhaustion without any cell strictly closer than start returns BudgetExceeded.
    let away = corridor(BUDGET as i32 + 2);
    assert_eq!(
        search_result(&away, cell(0, 64, 0), cell(-5, 64, 0)),
        Err(PathError::BudgetExceeded),
        "budget exhausted with no closer node must return BudgetExceeded"
    );
}

/// One scratch serves success, failure, success without corrupting retained results.
fn scratch_reuse_success_failure_success() {
    let grid = flat_floor(cell(0, 63, 0), [5, 3, 1], 63);
    let start = cell(0, 64, 0);
    let goal = cell(4, 64, 0);
    let want = cells(&[(0, 64, 0), (1, 64, 0), (2, 64, 0), (3, 64, 0), (4, 64, 0)]);
    let mut scratch = scratch_for(&grid);
    let first = find_path(&grid, start, goal, &mut scratch).expect("first must succeed");
    let first_kept = first.waypoints().to_vec();
    assert!(first.reached());
    assert_waypoints(&first_kept, &want, "reuse_first");
    assert_eq!(
        find_path(&grid, cell(0, 64, 0), cell(0, 63, 0), &mut scratch),
        Err(PathError::Unreachable),
        "middle failure must be unreachable"
    );
    let third = find_path(&grid, start, goal, &mut scratch).expect("reuse must succeed again");
    assert!(third.reached());
    assert_waypoints(third.waypoints(), &want, "reuse_third");
    assert_waypoints(&first_kept, &want, "retained_first");
    let mut fresh = scratch_for(&grid);
    let fresh_result = find_path(&grid, start, goal, &mut fresh).expect("fresh must succeed");
    assert_waypoints(
        third.waypoints(),
        fresh_result.waypoints(),
        "reuse_matches_fresh",
    );
}

/// The provider object serves the same search through the frozen trait.
fn provider_matches_free_search() {
    let grid = flat_floor(cell(0, 63, 0), [5, 3, 1], 63);
    let start = cell(0, 64, 0);
    let goal = cell(4, 64, 0);
    let provider = NativePathfind;
    let mut scratch = PathScratch::try_with_capacity(15).expect("scratch must build");
    let result = {
        use engine::native::contracts::PathfindOp;
        provider
            .find(&grid, start, goal, &mut scratch)
            .expect("provider must succeed")
    };
    assert!(result.reached());
    assert_waypoints(
        result.waypoints(),
        &cells(&[(0, 64, 0), (1, 64, 0), (2, 64, 0), (3, 64, 0), (4, 64, 0)]),
        "provider_search",
    );
    assert_revisions_match_grid(&result, &grid, "provider_search");
}

#[test]
fn path_search_transition_matrix() {
    corridor();
    jump_up_and_headroom();
    drops_and_clearances();
    diagonals_and_corners();
    water_and_doors();
    deterministic_tie_and_decrease_key();
    start_equals_goal();
    partial_and_unreachable_endpoints();
    budget_boundary();
    scratch_reuse_success_failure_success();
    provider_matches_free_search();
}

fn extreme_horizontal_path(axis: usize, maximum: bool) {
    let mut origin = cell(0, 0, 0);
    let base = if maximum { i32::MAX - 1 } else { i32::MIN };
    let (size, start, goal) = if axis == 0 {
        origin.x = base;
        ([2, 3, 1], cell(base, 1, 0), cell(base + 1, 1, 0))
    } else {
        origin.z = base;
        ([1, 3, 2], cell(0, 1, base), cell(0, 1, base + 1))
    };
    let grid = build(
        origin,
        size,
        &|_, y, _| if y == 0 { STONE } else { AIR },
        Vec::new(),
    );
    let mut scratch = scratch_for(&grid);
    let result =
        find_path(&grid, start, goal, &mut scratch).expect("boundary goal must be reachable");
    assert!(result.reached());
    assert_eq!(result.waypoints(), &[start, goal]);
    let reverse =
        find_path(&grid, goal, start, &mut scratch).expect("reverse boundary path must exist");
    assert!(reverse.reached());
    assert_eq!(reverse.waypoints(), &[goal, start]);
}

#[test]
fn path_search_x_minimum() {
    extreme_horizontal_path(0, false);
}

#[test]
fn path_search_x_maximum() {
    extreme_horizontal_path(0, true);
}

#[test]
fn path_search_z_minimum() {
    extreme_horizontal_path(2, false);
}

#[test]
fn path_search_z_maximum() {
    extreme_horizontal_path(2, true);
}

#[test]
fn path_search_warmed_unreachable_does_not_allocate() {
    let grid = build(
        cell(0, 0, 0),
        [3, 3, 1],
        &|x, y, _| if y == 0 || x == 1 { STONE } else { AIR },
        Vec::new(),
    );
    let start = cell(0, 1, 0);
    let goal = cell(2, 1, 0);
    let mut scratch = scratch_for(&grid);
    assert_eq!(
        find_path(&grid, start, goal, &mut scratch),
        Err(PathError::Unreachable)
    );
    SEARCH_ALLOCATIONS.with(|count| count.set(Some(0)));
    let result = find_path(&grid, start, goal, &mut scratch);
    let allocations = SEARCH_ALLOCATIONS.with(|count| count.replace(None).unwrap());
    assert_eq!(result, Err(PathError::Unreachable));
    assert_eq!(
        allocations, 0,
        "warmed failed searches must reuse their buffers"
    );
}

#[test]
fn path_search_result_retains_full_revisions_across_reuse() {
    let revisions = vec![
        PathRevision {
            chunk: [2, 3],
            revision: u64::MAX,
        },
        PathRevision {
            chunk: [-1, 4],
            revision: 23,
        },
        PathRevision {
            chunk: [2, 3],
            revision: u64::MAX,
        },
    ];
    let grid = build(
        cell(0, 0, 0),
        [3, 3, 1],
        &|_, y, _| if y == 0 { STONE } else { AIR },
        revisions,
    );
    let expected = [
        PathRevision {
            chunk: [-1, 4],
            revision: 23,
        },
        PathRevision {
            chunk: [2, 3],
            revision: u64::MAX,
        },
    ];
    let mut scratch = scratch_for(&grid);
    let first = find_path(&grid, cell(0, 1, 0), cell(2, 1, 0), &mut scratch).unwrap();
    assert!(first.reached());
    assert_eq!(first.revisions(), &expected);
    assert_eq!(
        find_path(&grid, cell(0, 0, 0), cell(2, 1, 0), &mut scratch),
        Err(PathError::Unreachable)
    );
    let trivial = find_path(&grid, cell(1, 1, 0), cell(1, 1, 0), &mut scratch).unwrap();
    assert!(trivial.reached());
    assert_eq!(trivial.revisions(), &expected);
    assert_eq!(trivial.waypoints(), &[cell(1, 1, 0)]);
    assert_eq!(first.revisions(), &expected);
    assert_eq!(
        first.waypoints(),
        &[cell(0, 1, 0), cell(1, 1, 0), cell(2, 1, 0)]
    );
}

fn with_failed_allocation<T>(index: usize, operation: impl FnOnce() -> T) -> T {
    SEARCH_FAIL_AFTER.with(|remaining| remaining.set(Some(index)));
    let result = operation();
    SEARCH_FAIL_AFTER.with(|remaining| remaining.set(None));
    result
}

#[test]
fn path_search_allocation_failures_are_typed() {
    assert_eq!(
        with_failed_allocation(0, || PathBlockTable::from_passable_ids(&[AIR])),
        Err(PathError::Allocation)
    );
    assert_eq!(
        with_failed_allocation(0, || {
            PathBlockTable::try_from_entries(&[(AIR, PathType::Open), (WATER, PathType::Water)])
        }),
        Err(PathError::Allocation)
    );
    // Trimming overridden trailing Blocked entries is also fallible.
    assert_eq!(
        with_failed_allocation(1, || {
            PathBlockTable::try_from_entries(&[
                (AIR, PathType::Open),
                (WATER, PathType::Water),
                (WATER, PathType::Blocked),
            ])
        }),
        Err(PathError::Allocation)
    );

    SEARCH_ALLOCATIONS.with(|count| count.set(Some(0)));
    let scratch = PathScratch::try_with_capacity(9).unwrap();
    let scratch_allocations = SEARCH_ALLOCATIONS.with(|count| count.replace(None).unwrap());
    drop(scratch);
    assert!(scratch_allocations > 0);
    for index in 0..scratch_allocations {
        let result = with_failed_allocation(index, || PathScratch::try_with_capacity(9));
        assert!(matches!(result, Err(PathError::Allocation)));
    }

    let grid = build(
        cell(0, 0, 0),
        [4, 3, 1],
        &|x, y, _| if y == 0 || x == 2 { STONE } else { AIR },
        vec![PathRevision {
            chunk: [0, 0],
            revision: u64::MAX,
        }],
    );
    let mut scratch = scratch_for(&grid);
    let start = cell(0, 1, 0);
    // Covers trivial complete, multi-step complete, and partial frontier results.
    for (goal, expect_reached) in [(start, true), (cell(1, 1, 0), true), (cell(3, 1, 0), false)] {
        SEARCH_ALLOCATIONS.with(|count| count.set(Some(0)));
        let first = find_path(&grid, start, goal, &mut scratch).unwrap();
        let result_allocations = SEARCH_ALLOCATIONS.with(|count| count.replace(None).unwrap());
        assert_eq!(first.reached(), expect_reached);
        assert_eq!(
            result_allocations, 2,
            "only the exact path and revisions allocate"
        );
        for index in 0..result_allocations {
            let rejected =
                with_failed_allocation(index, || find_path(&grid, start, goal, &mut scratch));
            assert_eq!(rejected, Err(PathError::Allocation));
            let retry = find_path(&grid, start, goal, &mut scratch).unwrap();
            assert_eq!(retry, first);
        }
    }
}

#[test]
fn path_search_scratch_capacity_failure_can_reuse_smaller_grid() {
    let larger = flat_floor(cell(0, 0, 0), [3, 3, 1], 0);
    let smaller = flat_floor(cell(0, 0, 0), [2, 3, 1], 0);
    let mut scratch = PathScratch::try_with_capacity(6).unwrap();
    assert_eq!(
        find_path(&larger, cell(0, 1, 0), cell(2, 1, 0), &mut scratch),
        Err(PathError::ScratchTooSmall)
    );
    let result = find_path(&smaller, cell(0, 1, 0), cell(1, 1, 0), &mut scratch).unwrap();
    assert!(result.reached());
    assert_eq!(result.waypoints(), &[cell(0, 1, 0), cell(1, 1, 0)]);
}
