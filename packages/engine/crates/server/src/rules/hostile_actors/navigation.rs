use super::*;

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
    if cells > 131072 {
        return Ok(None);
    }
    let table = crate::core::companion_runner::world_path_table();
    let mut blocks = vec![u16::MAX; cells];
    view.fill_block_box_y_fast(
        dimension,
        [origin.x, origin.y, origin.z],
        size,
        None,
        &mut blocks,
    );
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

#[derive(Clone, Copy, Debug)]
pub(super) struct MovementInput {
    pub(super) move_x: i8,
    pub(super) move_z: i8,
    pub(super) jump: bool,
    pub(super) yaw: f32,
}

pub(super) fn next_path_generation(entry: &HostileEntry, bump: bool) -> Result<u64, ServerError> {
    let previous = entry.path.as_ref().map_or(0, |path| path.generation);
    if bump {
        previous
            .checked_add(1)
            .ok_or(ServerError::InvalidInput { field: "actor" })
    } else {
        Ok(previous)
    }
}

pub(super) fn follow_path(
    view: &AuthorityReadView<'_>,
    entry: &mut HostileEntry,
    now: u64,
    replan_on_end: bool,
) -> Result<Option<MovementInput>, ServerError> {
    let mut path = entry.path.take();
    if let Some(cached) = &path
        && !path_revisions_current(view, entry.dimension, entry.body.position, cached)?
    {
        path = None;
        if replan_on_end {
            entry.body.next_repath_ticks = now.saturating_add(1);
        }
        entry.dirty = true;
    }
    let mut input = None;
    if let Some(active) = path.as_mut() {
        if consume_arrived(
            active,
            entry.body.position,
            entry.body.velocity,
            entry.body.on_ground,
        ) {
            entry.dirty = true;
        }
        if let Some(waypoint) = active.waypoints.get(active.cursor) {
            input = input_toward(
                entry.body.position,
                entry.body.velocity,
                entry.body.on_ground,
                *waypoint,
            )?;
        } else {
            if replan_on_end {
                entry.body.next_repath_ticks = now.saturating_add(1);
            }
            entry.dirty = true;
        }
    }
    if path
        .as_ref()
        .is_some_and(|active| active.cursor >= active.waypoints.len())
    {
        path = None;
    }
    entry.path = path;
    Ok(input)
}

pub(super) fn refresh_path_to(
    ctx: &TickContext<'_>,
    entry: &mut HostileEntry,
    raw_goal: BlockPos,
    generation: u64,
    now: u64,
    path_scratch: &mut Option<PathScratch>,
) -> Result<bool, ServerError> {
    let view = ctx.read();
    let start_cell = standing_cell(entry.body.position)?;
    let Some((grid, origin)) = build_path_grid(&view, entry.dimension, start_cell)? else {
        entry.path = None;
        entry.body.next_repath_ticks = now.saturating_add(1);
        entry.dirty = true;
        return Ok(false);
    };
    let Some(goal) = chase_goal(&grid, origin, raw_goal) else {
        entry.path = None;
        entry.body.next_repath_ticks = now.saturating_add(1);
        entry.dirty = true;
        return Ok(false);
    };
    let cells = grid.size()[0] as usize * grid.size()[1] as usize * grid.size()[2] as usize;
    let scratch = match path_scratch {
        Some(existing) if existing.capacity() >= cells => existing,
        slot => {
            *slot =
                Some(
                    PathScratch::try_with_capacity(cells).map_err(|_| ServerError::Internal {
                        invariant: "hostile path scratch",
                    })?,
                );
            slot.as_mut().expect("hostile path scratch initialized")
        }
    };
    match NativePathfind.find(&grid, start_cell, goal, scratch) {
        Ok(result)
            if !result.waypoints().is_empty()
                && (result.reached() || result.waypoints().len() >= 2) =>
        {
            entry.body.next_repath_ticks = now.saturating_add(REPATH_PERIOD_TICKS);
            entry.path = Some(PathState {
                generation,
                target: BlockPos::new(goal.x, goal.y, goal.z),
                revisions: result
                    .revisions()
                    .iter()
                    .map(|revision| {
                        (
                            ChunkKey {
                                dimension: entry.dimension,
                                pos: ChunkPos::new(revision.chunk[0], revision.chunk[1]),
                            },
                            revision.revision,
                        )
                    })
                    .collect(),
                waypoints: result
                    .waypoints()
                    .iter()
                    .map(|cell| BlockPos::new(cell.x, cell.y, cell.z))
                    .collect(),
                cursor: 0,
                next_repath_tick: entry.body.next_repath_ticks,
                reached: result.reached(),
            });
            entry.dirty = true;
            Ok(true)
        }
        Ok(_) | Err(_) => {
            entry.path = None;
            entry.body.next_repath_ticks = now.saturating_add(1);
            entry.dirty = true;
            Ok(false)
        }
    }
}

fn input_toward(
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
    waypoint: BlockPos,
) -> Result<Option<MovementInput>, ServerError> {
    let (dx, dz, jump) =
        match crate::core::companion_runner::descent_steer(position, velocity, on_ground, waypoint)
        {
            crate::core::companion_runner::DescentSteer::Hold => return Ok(None),
            crate::core::companion_runner::DescentSteer::Toward { dx, dz } => (dx, dz, false),
            crate::core::companion_runner::DescentSteer::NotDescending => (
                waypoint.x() as f32 + 0.5 - position[0],
                waypoint.z() as f32 + 0.5 - position[2],
                waypoint.y() > floor_to_i32(position[1])?,
            ),
        };
    let length = (f64::from(dx) * f64::from(dx) + f64::from(dz) * f64::from(dz)).sqrt();
    if length == 0.0 {
        return Ok(None);
    }
    let yaw = normalize_yaw(f32::atan2(
        (f64::from(-dx) / length) as f32,
        (f64::from(-dz) / length) as f32,
    ));
    Ok(Some(MovementInput {
        move_x: 0,
        move_z: 1,
        jump,
        yaw,
    }))
}

fn path_revisions_current(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
    path: &PathState,
) -> Result<bool, ServerError> {
    if path.cursor >= path.waypoints.len() || path.revisions.len() > 9 {
        return Ok(false);
    }
    let standing = standing_cell(position)?;
    let center = [standing.x >> 4, standing.z >> 4];
    Ok(path.revisions.iter().all(|(key, revision)| {
        key.dimension == dimension
            && (i64::from(key.pos.x()) - i64::from(center[0])).abs() <= 1
            && (i64::from(key.pos.z()) - i64::from(center[1])).abs() <= 1
            && view.ready_chunk_revision(*key) == Some(*revision)
    }))
}

fn consume_arrived(
    path: &mut PathState,
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
) -> bool {
    let mut consumed = false;
    while path.cursor < path.waypoints.len() {
        let waypoint = path.waypoints[path.cursor];
        if crate::core::companion_runner::waypoint_arrived(position, velocity, on_ground, waypoint)
        {
            path.cursor += 1;
            consumed = true;
        } else {
            break;
        }
    }
    consumed
}

fn standing_cell(position: [f32; 3]) -> Result<PathCell, ServerError> {
    let cell = block_pos_of(position)?;
    Ok(PathCell {
        x: cell.x(),
        y: cell.y(),
        z: cell.z(),
    })
}
