use super::*;

/// The passable-block table shared with companion pathing
/// (`productionCompanionPassableBlocks` in
/// `packages/server/server/companion_snapshot.go`): air, plants, snow
/// layers, the door upper half and torches pass; everything else blocks.
pub(super) fn passable_table() -> Result<PathBlockTable, ServerError> {
    let mut passable = Vec::new();
    passable.push(AIR);
    passable.extend(WHEAT_FIRST..=WHEAT_LAST);
    passable.extend(POTATO_FIRST..=POTATO_LAST);
    passable.extend(CARROT_FIRST..=CARROT_LAST);
    passable.push(SHORT_GRASS);
    passable.push(SAPLING);
    passable.extend(SNOW_FIRST..=SNOW_LAST);
    passable.push(DOOR_UPPER);
    passable.extend(TORCH_FIRST..=TORCH_LAST);
    PathBlockTable::from_passable_ids(&passable).map_err(|_| ServerError::Internal {
        invariant: "hostile path table",
    })
}
/// Validate both ends before any window offset or allocation can use them.
pub(super) fn window_bounds(
    center: [i32; 3],
    radius: [i32; 3],
) -> Result<([i32; 3], [i32; 3]), ServerError> {
    let mut minimum = [0; 3];
    let mut maximum = [0; 3];
    for axis in 0..3 {
        minimum[axis] = center[axis]
            .checked_sub(radius[axis])
            .ok_or(ServerError::InvalidInput { field: "actor" })?;
        maximum[axis] = center[axis]
            .checked_add(radius[axis])
            .ok_or(ServerError::InvalidInput { field: "actor" })?;
    }
    Ok((minimum, maximum))
}
/// Builds the chase window from exact Ready ownership and current cell data.
/// Missing coverage defers before grid allocation or observation scanning;
/// per-cell CAS counters never supply the saved chunk identities.
pub(super) fn build_path_grid(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    center: PathCell,
) -> Result<Option<(PathGrid, PathCell)>, ServerError> {
    let (minimum, maximum) = window_bounds(
        [center.x, center.y, center.z],
        [
            WINDOW_HORIZONTAL_RADIUS,
            WINDOW_VERTICAL_RADIUS,
            WINDOW_HORIZONTAL_RADIUS,
        ],
    )?;
    let low_y = minimum[1].max(WORLD_MIN_Y);
    let high_y = maximum[1].min(WORLD_MAX_Y - 1);
    if high_y < low_y {
        return Ok(None);
    }
    let origin = PathCell {
        x: minimum[0],
        y: low_y,
        z: minimum[2],
    };
    let size = [
        (2 * WINDOW_HORIZONTAL_RADIUS + 1) as u32,
        u32::try_from(high_y - low_y + 1).map_err(|_| ServerError::Internal {
            invariant: "hostile path window",
        })?,
        (2 * WINDOW_HORIZONTAL_RADIUS + 1) as u32,
    ];
    let chunk_origin = [minimum[0] >> 4, minimum[2] >> 4];
    let chunk_end = [maximum[0] >> 4, maximum[2] >> 4];
    let mut revisions = Vec::with_capacity(9);
    for z in chunk_origin[1]..=chunk_end[1] {
        for x in chunk_origin[0]..=chunk_end[0] {
            let key = ChunkKey {
                dimension,
                pos: domain::ChunkPos::new(x, z),
            };
            let Some(revision) = view.ready_chunk_revision(key) else {
                return Ok(None);
            };
            revisions.push(PathRevision {
                chunk: [x, z],
                revision,
            });
        }
    }
    let cells = size[0] as usize * size[1] as usize * size[2] as usize;
    // The search cap (`PathGrid::try_new` rejects grids above 131072
    // cells); the 33x9x33 window always fits.
    if cells > 131072 {
        return Ok(None);
    }
    let table = passable_table()?;
    let mut blocks = vec![u16::MAX; cells];
    // Fill in the kernel's `flat_index` order (x-outer, z-middle, y-inner)
    // so every staged cell lands on the slot `block_at` reads back.
    for lx in 0..size[0] as i32 {
        for lz in 0..size[2] as i32 {
            for ly in 0..size[1] as i32 {
                let pos = BlockPos::new(origin.x + lx, origin.y + ly, origin.z + lz);
                let Some(observed) = view.observation(dimension, pos) else {
                    continue;
                };
                let index =
                    (lx as usize * size[2] as usize + lz as usize) * size[1] as usize + ly as usize;
                blocks[index] = observed.block;
            }
        }
    }
    let grid = PathGrid::try_new(origin, size, blocks.into_boxed_slice(), table, revisions)
        .map_err(|_| ServerError::Internal {
            invariant: "hostile path grid",
        })?;
    Ok(Some((grid, origin)))
}
/// Resolves the chase goal: clamp the target's standing cell into the
/// window, then pick the standable cell in that column closest to the
/// target's own y, keeping the lower cell on a tie (`chaseGoal` in
/// `hostile_manager.go` with `hostileStandable`; the standing rule is the
/// kernel's `is_standing`, the same oracle the search validates endpoints
/// against).
pub(super) fn chase_goal(grid: &PathGrid, origin: PathCell, raw: BlockPos) -> Option<PathCell> {
    // The checked grid owns the proven endpoints; do not reconstruct radii.
    let size = grid.size();
    let goal_x = raw.x().clamp(origin.x, origin.x + (size[0] as i32 - 1));
    let goal_z = raw.z().clamp(origin.z, origin.z + (size[2] as i32 - 1));
    let mut best: Option<PathCell> = None;
    let mut best_distance = 0i64;
    for y in origin.y..origin.y + size[1] as i32 {
        let candidate = PathCell {
            x: goal_x,
            y,
            z: goal_z,
        };
        if !is_standing(grid, candidate) {
            continue;
        }
        let distance = (i64::from(candidate.y) - i64::from(raw.y())).abs();
        if best.is_none() || distance < best_distance {
            best = Some(candidate);
            best_distance = distance;
        }
    }
    best
}
