use super::*;

pub(super) fn within_chase_stop(entry: &HostileEntry, fact: &PlayerFact) -> bool {
    let boundary = if entry.kind() == HURLER {
        HURLER_APPROACH_DISTANCE_SQ
    } else {
        ATTACK_RANGE * ATTACK_RANGE
    };
    horizontal_distance_sq(entry.body.position, fact.position) <= boundary
}
/// Advances one hostile body by one fixed physics step. The per-tick input
/// resets to neutral (own yaw only) and only a live chase path converts it
/// into a forward step toward the first waypoint not yet reached. The working
/// copy remains private until the whole batch is ready to publish.
pub(super) fn advance_movement(
    ctx: &TickContext<'_>,
    environment: &EnvironmentState,
    entry: &mut HostileEntry,
    path_scratch: &mut Option<PathScratch>,
) -> Result<(), ServerError> {
    let now = environment.world_time;
    let view = ctx.read();
    let tunables = environment.tunables;

    // Dispatch follows the durable calendar deadline before selecting another
    // UUID. A resolved goal and the absence of a transient path do not change
    // the target identity or pull a restored deadline forward.
    if now >= entry.body.next_repath_ticks {
        match nearest_target(&view, entry.dimension, entry.body.position)? {
            Some(fact) => {
                let changed = !entry.body.has_target || entry.body.player_id.to_bytes() != fact.id;
                let previous_generation = entry.path.as_ref().map_or(0, |path| path.generation);
                let generation = if changed {
                    previous_generation
                        .checked_add(1)
                        .ok_or(ServerError::InvalidInput { field: "actor" })?
                } else {
                    previous_generation
                };
                if changed {
                    entry.path = None;
                }
                entry.body.has_target = true;
                entry.body.player_id = PlayerId::from_bytes(fact.id);
                if within_chase_stop(entry, &fact) {
                    entry.body.next_repath_ticks = now.saturating_add(1);
                    entry.dirty = true;
                } else {
                    let raw_goal = block_pos_of(fact.position)?;
                    refresh_path(ctx, entry, &fact, raw_goal, generation, now, path_scratch)?;
                }
            }
            None if entry.body.has_target => {
                entry.body.has_target = false;
                entry.body.player_id = PlayerId::from_bytes([0u8; 16]);
                entry.path = None;
                entry.body.next_repath_ticks = now.saturating_add(1);
                entry.dirty = true;
            }
            None => {}
        }
    }

    // Between dispatches, live positions update movement bands for the owned
    // UUID only. A missing owner does not retire the existing path early.
    let target = owned_target(&view, entry)?;
    let hurler_retreat = entry.kind() == HURLER
        && matches!(target.as_ref(), Some(fact)
            if horizontal_distance_sq(entry.body.position, fact.position)
                < HURLER_RETREAT_DISTANCE_SQ);
    let within_attack = target
        .as_ref()
        .is_some_and(|fact| within_chase_stop(entry, fact));

    // Movement input: inside the attack boundary the body holds position
    // (`advanceRunners` stop rule); a retreating hurler steps straight away
    // from the target without pathfinding; with a live path the body walks
    // toward the first waypoint not yet reached; otherwise it advances
    // neutrally on its own yaw (`applyHostileActions` neutral reset).
    let mut move_input = MovementInput {
        move_x: 0,
        move_z: 0,
        jump: false,
        yaw: entry.body.yaw,
    };
    if hurler_retreat {
        // Straight-line retreat along the hostile-minus-target horizontal
        // line (`advanceHurlerBand` retreat band): the world-axis intent
        // folds into a facing plus a forward step, exactly like the
        // waypoint conversion below. A coincident target has no retreat
        // direction, so the body holds.
        if let Some(fact) = target.as_ref() {
            let dx = entry.body.position[0] - fact.position[0];
            let dz = entry.body.position[2] - fact.position[2];
            let length = f64::from(dx * dx + dz * dz).sqrt() as f32;
            if length != 0.0 {
                // The world-axis intent folds into a facing plus a forward
                // step (`applyHostileActions` folds `MoveX`/`MoveZ` through
                // `normalizeYaw(atan2(-x, -z))` with a forward stride).
                let move_x = dx / length;
                let move_z = dz / length;
                move_input = MovementInput {
                    move_x: 0,
                    move_z: 1,
                    jump: false,
                    yaw: normalize_yaw(f64::from(-move_x).atan2(f64::from(-move_z)) as f32),
                };
            }
        }
    } else if entry.body.has_target && !within_attack {
        let mut path = entry.path.take();
        if let Some(cached) = &path
            && !path_revisions_current(&view, entry.dimension, entry.body.position, cached)?
        {
            // Holds and retreat bypass this check, as `advanceRunners`
            // does. Invalid approach paths retry next calendar tick.
            path = None;
            entry.body.next_repath_ticks = now.saturating_add(1);
            entry.dirty = true;
        }
        if let Some(path) = path.as_mut() {
            if consume_arrived(
                path,
                entry.body.position,
                entry.body.velocity,
                entry.body.on_ground,
            ) {
                entry.dirty = true;
            }
            if let Some(waypoint) = path.waypoints.get(path.cursor) {
                if let Some(input) = input_toward(
                    entry.body.position,
                    entry.body.velocity,
                    entry.body.on_ground,
                    *waypoint,
                )? {
                    move_input = input;
                }
            } else {
                // The path is exhausted: replan against the target's
                // current cell on the next tick.
                entry.body.next_repath_ticks = now.saturating_add(1);
                entry.dirty = true;
            }
        }
        if path
            .as_ref()
            .is_some_and(|path| path.cursor >= path.waypoints.len())
        {
            path = None;
        }
        entry.path = path;
    }

    // One authoritative physics step through the F1 kernels, identical to
    // the player advance: unobserved cells block, staged blocks collide,
    // tunables come from the tick-start snapshot.
    let tuning: PhysicsTuning = tunables.physics();
    let position = entry.body.position;
    let velocity = entry.body.velocity;
    let on_ground = entry.body.on_ground;
    if !position
        .iter()
        .chain(velocity.iter())
        .all(|v| v.is_finite())
    {
        // A distorted body has no respawn path; it is removed deterministically.
        entry.remove();
        return Ok(());
    }
    let view = ctx.read();
    let body_in_fluid = submersion_body(&view, entry.dimension, position)?;
    let step = PhysicsControls {
        move_x: move_input.move_x,
        move_z: move_input.move_z,
        jump: move_input.jump,
        yaw_sin: f64::from(move_input.yaw).sin() as f32,
        yaw_cos: f64::from(move_input.yaw).cos() as f32,
        body_in_fluid,
        sprinting: false,
        sneaking: false,
    };
    let stepped = Body::Hostile.advance(
        &view,
        entry.dimension,
        PhysicsState {
            position,
            velocity,
            on_ground,
        },
        step,
        tuning,
    )?;

    // Invalid or fallen-out-of-world bodies are removed (`Y < MinY`); they
    // cannot persist or respawn.
    if !stepped
        .state
        .position
        .iter()
        .chain(stepped.state.velocity.iter())
        .all(|v| v.is_finite())
        || stepped.state.position[1] < WORLD_MIN_Y as f32
    {
        entry.remove();
        return Ok(());
    }
    entry.body.position = stepped.state.position;
    entry.body.velocity = stepped.state.velocity;
    entry.body.on_ground = stepped.state.on_ground;
    // A directed step also turns the body (`applyHostileActions` keeps the
    // facing on move intents); a neutral step keeps the current yaw.
    if move_input.move_z != 0 || move_input.move_x != 0 {
        entry.body.yaw = move_input.yaw;
    }
    entry.dirty = true;

    // The shoot cooldown drains every movement tick (`applyHostileActions`
    // decrements before physics); refiring belongs to the projectile node.
    if entry.shoot_cooldown > 0 {
        entry.shoot_cooldown -= 1;
        entry.dirty = true;
    }

    Ok(())
}
/// Resolves the chase path for one hostile through the F1 pathfinding
/// kernel over a staged-observation window (`buildChaseGrid` in
/// `hostile_manager.go`). A successful search stores the waypoints, the
/// covered-chunk revisions and the 20-tick replan tick in the runtime path;
/// a failure clears the path and retries next tick.
pub(super) fn refresh_path(
    ctx: &TickContext<'_>,
    entry: &mut HostileEntry,
    fact: &PlayerFact,
    raw_goal: BlockPos,
    generation: u64,
    now: u64,
    path_scratch: &mut Option<PathScratch>,
) -> Result<(), ServerError> {
    let view = ctx.read();
    let start_cell = standing_cell(entry.body.position)?;
    let window = build_path_grid(&view, entry.dimension, start_cell)?;
    let Some((grid, origin)) = window else {
        // An uncovered window defers without spending the attempt (Go
        // defers the snapshot; the retry is implicit on the next tick).
        entry.path = None;
        entry.body.has_target = true;
        entry.body.player_id = PlayerId::from_bytes(fact.id);
        entry.body.next_repath_ticks = now.saturating_add(1);
        entry.dirty = true;
        return Ok(());
    };
    let Some(goal) = chase_goal(&grid, origin, raw_goal) else {
        entry.path = None;
        entry.body.has_target = true;
        entry.body.player_id = PlayerId::from_bytes(fact.id);
        entry.body.next_repath_ticks = now.saturating_add(1);
        entry.dirty = true;
        return Ok(());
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
            entry.body.has_target = true;
            entry.body.player_id = PlayerId::from_bytes(fact.id);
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
                                pos: domain::ChunkPos::new(revision.chunk[0], revision.chunk[1]),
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
        }
        Ok(_) | Err(_) => {
            entry.path = None;
            entry.body.has_target = true;
            entry.body.player_id = PlayerId::from_bytes(fact.id);
            entry.body.next_repath_ticks = now.saturating_add(1);
            entry.dirty = true;
        }
    }
    Ok(())
}
/// Converts the position toward one waypoint into the canonical hostile move
/// input: forward charge with the body facing the waypoint
/// (`movementInputToward` in `companion_manager.go` via
/// `applyHostileActions`), jumping when the waypoint sits a full block or
/// more above the feet.
pub(super) fn input_toward(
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
/// Pure bounded reuse check against the standing cell's radius-one Ready
/// view (`chunkRevisionsAround` / `PathPolicy.ShouldUse`). Saved identities
/// cannot authorize another dimension or a chunk outside the current view.
pub(super) fn path_revisions_current(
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
/// Consumes waypoints already reached by the body within the horizontal and
/// vertical arrival bounds while not still falling through the waypoint.
/// Returns whether any waypoint was consumed.
pub(super) fn consume_arrived(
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
/// The resolved movement decision for one tick.
#[derive(Clone, Copy, Debug)]
pub(super) struct MovementInput {
    move_x: i8,
    move_z: i8,
    jump: bool,
    yaw: f32,
}
/// Floor-to-cell mirror (`blockPosOf` in `hostile.go`).
pub(super) fn block_pos_of(position: [f32; 3]) -> Result<BlockPos, ServerError> {
    Ok(BlockPos::new(
        floor_to_i32(position[0])?,
        floor_to_i32(position[1])?,
        floor_to_i32(position[2])?,
    ))
}
/// The standing cell of a body (`standingCellOf` in
/// `hostile_manager.go`): the feet cell.
pub(super) fn standing_cell(position: [f32; 3]) -> Result<PathCell, ServerError> {
    let cell = block_pos_of(position)?;
    Ok(PathCell {
        x: cell.x(),
        y: cell.y(),
        z: cell.z(),
    })
}
/// Checked floor into i32; positions outside the int32 domain cannot name a
/// cell and refuse (`collisionCheckedFloor`).
pub(super) fn floor_to_i32(value: f32) -> Result<i32, ServerError> {
    checked_floor(value)
}
/// Yaw normalization mirror (`normalizeYaw` in
/// `packages/server/sim/entity/placement.go`): into [-pi, pi).
pub(super) fn normalize_yaw(yaw: f32) -> f32 {
    let mut normalized = (f64::from(yaw) + std::f64::consts::PI) % (2.0 * std::f64::consts::PI);
    if normalized < 0.0 {
        normalized += 2.0 * std::f64::consts::PI;
    }
    (normalized - std::f64::consts::PI) as f32
}
