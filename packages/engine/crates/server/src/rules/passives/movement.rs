use super::*;

/// One resident's live pose; the body yaw rides beside the physics state the
/// same way `passiveState` carries `yaw` next to `state`.
#[derive(Clone, Copy)]
pub(super) struct Pose {
    pub(super) position: [f32; 3],
    pub(super) velocity: [f32; 3],
    pub(super) on_ground: bool,
    pub(super) yaw: f32,
}
/// The transient lanes the priority chain reads and mutates.
pub(super) struct ChainLane {
    flee_ticks: u16,
    flee_from: Option<FiniteVec3>,
    graze_ticks: u16,
    yaw: f32,
}
/// One movement pass. The newborn clears its skip flag without integrating; a
/// submerged cow cancels the graze event like effective damage; a grazing cow
/// freezes; everyone else derives the chain input and advances once through
/// the F1 physics kernel, with the home-neighborhood rollback and the
/// deterministic fall-out removal (`advancePassiveMovement`).
pub(super) fn advance_movement(
    ctx: &mut TickContext<'_>,
    key: ActorKey,
    environment: &EnvironmentState,
    report: &mut PhaseReport,
    snow: Option<&mut PassiveSnowBook>,
) -> Result<(), ServerError> {
    let Some(record) = ctx.read().actor(key).cloned() else {
        return Ok(());
    };
    let Some(runtime) = ctx.read().runtime(key).cloned() else {
        return Ok(());
    };
    let ActorAux::Passive {
        home,
        flee_ticks,
        flee_from,
        graze_ticks: runtime_graze_ticks,
        graze_at: runtime_graze_at,
        fresh,
    } = runtime.aux
    else {
        return Err(ServerError::Internal {
            invariant: "passive lifecycle aux",
        });
    };
    if fresh {
        stage_runtime(
            ctx,
            key,
            ActorAux::Passive {
                home,
                flee_ticks,
                flee_from,
                graze_ticks: runtime_graze_ticks,
                graze_at: runtime_graze_at,
                fresh: false,
            },
        )?;
        report.applied += 1;
        return Ok(());
    }
    let tuning = environment.tunables.physics();
    let pose = Pose {
        position: record.motion.position().get(),
        velocity: record.motion.velocity().get(),
        on_ground: record.motion.on_ground(),
        yaw: record.look.yaw(),
    };
    let (body_in_fluid, _eye_in_fluid) = {
        let view = ctx.read();
        submersion_flags(
            &view,
            record.dimension,
            pose.position,
            environment.tunables.eye_height(),
        )?
    };
    let mut graze_ticks = runtime_graze_ticks;
    let mut graze_at = runtime_graze_at;
    if body_in_fluid && graze_ticks > 0 {
        // Body submersion cancels the event like effective damage; only the
        // transient lane changes, no block is written, and the cow integrates
        // this same tick into the submerged escape (`advancePassiveMovement`).
        graze_ticks = 0;
        graze_at = None;
    }
    if graze_ticks > 0 {
        // Frozen with the head down: neutral input, no integration, no facing
        // update; effective damage and submersion have already cancelled.
        return Ok(());
    }
    let mut lane = ChainLane {
        flee_ticks,
        flee_from,
        graze_ticks,
        yaw: pose.yaw,
    };
    let (move_z, jump) = step_input(
        ctx,
        key,
        record.dimension,
        pose.position,
        &mut lane,
        body_in_fluid,
        environment,
    )?;
    let step = PhysicsControls {
        move_x: 0,
        move_z,
        jump,
        yaw_sin: f64::from(lane.yaw).sin() as f32,
        yaw_cos: f64::from(lane.yaw).cos() as f32,
        body_in_fluid,
        sprinting: false,
        sneaking: false,
    };
    let stepped = Body::Passive.advance(
        &ctx.read(),
        record.dimension,
        PhysicsState {
            position: pose.position,
            velocity: pose.velocity,
            on_ground: pose.on_ground,
        },
        step,
        tuning,
    )?;
    let next = stepped.state;
    let finite = next
        .position
        .iter()
        .chain(next.velocity.iter())
        .all(|component| component.is_finite());
    if !finite || next.position[1] < MIN_Y as f32 {
        // A cow that fell out of the world or state-distorted is removed
        // deterministically with no drops and no half-removed state
        // (`advancePassiveMovement` removal threshold). This quiet
        // termination is not death settlement, so it records the tick-local
        // quiet marker for the vanished reason after staging succeeds.
        stage_dead(ctx, &record)?;
        if let ActorKey::Passive(id) = key {
            ctx.record_passive_quiet_removal(id);
        }
        report.applied += 1;
        return Ok(());
    }
    let mut settled = Pose {
        position: next.position,
        velocity: next.velocity,
        on_ground: next.on_ground,
        yaw: lane.yaw,
    };
    if outside_home_neighborhood(home, settled.position) {
        // No path leads out of the birth neighborhood: roll back to the
        // step-start pose, the deterministic stop form (`passive.go`).
        settled = pose;
    }
    let changed = settled.position != pose.position
        || settled.velocity != pose.velocity
        || settled.on_ground != pose.on_ground
        || settled.yaw != pose.yaw
        || lane.flee_ticks != flee_ticks
        || graze_ticks != runtime_graze_ticks
        || graze_at != runtime_graze_at;
    if changed {
        stage_passive(
            ctx,
            &record,
            settled,
            ActorAux::Passive {
                home,
                flee_ticks: lane.flee_ticks,
                flee_from: lane.flee_from,
                graze_ticks,
                graze_at,
                fresh: false,
            },
        )?;
        report.applied += 1;
    }
    // Capture runs after the valid native step, the home rollback and the
    // staging, and before the batch's death settlement. Quiet invalid and
    // fall-out removals returned above, so every pose here is a live step.
    if let Some(book) = snow
        && let ActorKey::Passive(id) = key
    {
        capture_passive_snow(
            book,
            record.dimension,
            id,
            pose.position,
            settled.position,
            settled.on_ground,
        )?;
    }
    Ok(())
}
/// The frozen priority chain: submerged dry-turn, shoreline avoidance, flee,
/// graze, temptation, idle look, wander (`passiveStepInput`). Inputs stay pure
/// derivations over the staged world with no global randomness or map order.
pub(super) fn step_input(
    ctx: &TickContext<'_>,
    key: ActorKey,
    dimension: Dimension,
    position: [f32; 3],
    lane: &mut ChainLane,
    body_in_fluid: bool,
    environment: &EnvironmentState,
) -> Result<(i8, bool), ServerError> {
    if body_in_fluid {
        // In water continuous lift plus a bounded turn toward the first dry
        // second-block probe; an all-wet probe window keeps the current
        // heading so the cow drifts toward shore instead of floating forever.
        if let Some((dx, dz)) = first_dry_direction(ctx, dimension, position) {
            lane.yaw = turn_yaw_toward(lane.yaw, yaw_toward(dx as f32, dz as f32), MAX_TURN);
        }
        return Ok((1, true));
    }
    let near_fluid = adjacent_fluid_flags(ctx, dimension, position);
    let stops = heading_enters_fluid(ctx, dimension, position, lane.yaw)
        || near_fluid
            .iter()
            .zip(DRY_PROBE_OFFSETS)
            .any(|(fluid, (ox, oz))| {
                let (forward_x, forward_z) = forward(lane.yaw);
                *fluid && forward_x * ox as f32 + forward_z * oz as f32 >= 0.0
            });
    if stops {
        return Ok(shore_input(ctx, dimension, position, lane, near_fluid));
    }
    if lane.flee_ticks > 0 {
        lane.flee_ticks -= 1;
        if let Some(from) = lane.flee_from {
            let origin = from.get();
            let dx = position[0] - origin[0];
            let dz = position[2] - origin[2];
            if dx != 0.0 || dz != 0.0 {
                lane.yaw = yaw_toward(dx, dz);
                return Ok((1, false));
            }
        }
    }
    if lane.graze_ticks > 0 {
        // Defensive neutral statement: movement is already frozen upstream.
        return Ok((0, false));
    }
    let view = ctx.read();
    if let Some(target) = tempt_target(&view, dimension, position) {
        let dx = target[0] - position[0];
        let dz = target[2] - position[2];
        let want = yaw_toward(dx, dz);
        if dx * dx + dz * dz > TEMPT_STOP_SQ {
            lane.yaw = turn_yaw_toward(lane.yaw, want, MAX_TURN);
            return Ok((1, false));
        }
        // The stop distance freezes displacement but never the facing.
        lane.yaw = turn_yaw_toward(lane.yaw, want, MAX_TURN);
        return Ok((0, false));
    }
    if let Some(target) = idle_target(&view, dimension, position) {
        let dx = target[0] - position[0];
        let dz = target[2] - position[2];
        if dx != 0.0 || dz != 0.0 {
            lane.yaw = turn_yaw_toward(lane.yaw, yaw_toward(dx, dz), MAX_TURN);
        }
        // Idle look never closes distance; only wheat does.
        return Ok((0, false));
    }
    let ActorKey::Passive(id) = key else {
        return Err(ServerError::Internal {
            invariant: "passive lifecycle aux",
        });
    };
    let segment = ctx.read().tick() / WANDER_SEGMENT_TICKS;
    let base = splitmix64((environment.seed as u64) ^ segment ^ id.get());
    let want = normalize_yaw(
        (base & 0xFF_FFFF) as f32 * ((2.0 * std::f64::consts::PI / 16_777_216.0) as f32),
    );
    lane.yaw = turn_yaw_toward(lane.yaw, want, MAX_TURN);
    Ok((1, false))
}
/// First dry second-block probe in the fixed offset order; unready cells count
/// as dry so the authority neither invents water nor triggers loading
/// (`passiveFirstDryDirection`).
pub(super) fn first_dry_direction(
    ctx: &TickContext<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> Option<(i32, i32)> {
    let foot = block_of(position);
    for (ox, oz) in DRY_PROBE_OFFSETS {
        let probe = BlockPos::new(
            foot.x() + DRY_PROBE_OFFSET_BLOCKS * ox,
            foot.y(),
            foot.z() + DRY_PROBE_OFFSET_BLOCKS * oz,
        );
        if let Some(observed) = ctx.read().observation(dimension, probe)
            && is_fluid(observed.block)
        {
            continue;
        }
        return Some((ox, oz));
    }
    None
}
/// Adjacent first-block fluid flags in the probe order; unready counts as dry
/// (`passiveAdjacentFluidFlags`).
pub(super) fn adjacent_fluid_flags(
    ctx: &TickContext<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> [bool; 4] {
    let foot = block_of(position);
    let mut flags = [false; 4];
    for (index, (ox, oz)) in DRY_PROBE_OFFSETS.iter().enumerate() {
        let probe = BlockPos::new(foot.x() + ox, foot.y(), foot.z() + oz);
        flags[index] = ctx
            .read()
            .observation(dimension, probe)
            .is_some_and(|observed| is_fluid(observed.block));
    }
    flags
}
/// First ordered direction whose adjacent and second blocks are both dry
/// (`passiveWalkableDirection`); far probes only run for dry near points.
pub(super) fn walkable_direction(
    ctx: &TickContext<'_>,
    dimension: Dimension,
    position: [f32; 3],
    near_fluid: [bool; 4],
) -> Option<(i32, i32)> {
    let foot = block_of(position);
    for (index, (ox, oz)) in DRY_PROBE_OFFSETS.iter().enumerate() {
        if near_fluid[index] {
            continue;
        }
        let probe = BlockPos::new(
            foot.x() + DRY_PROBE_OFFSET_BLOCKS * ox,
            foot.y(),
            foot.z() + DRY_PROBE_OFFSET_BLOCKS * oz,
        );
        if let Some(observed) = ctx.read().observation(dimension, probe)
            && is_fluid(observed.block)
        {
            continue;
        }
        return Some((*ox, *oz));
    }
    None
}
/// One read on the foot block about 1.5 blocks ahead; unready counts as dry
/// (`passiveHeadingEntersFluid`).
pub(super) fn heading_enters_fluid(
    ctx: &TickContext<'_>,
    dimension: Dimension,
    position: [f32; 3],
    yaw: f32,
) -> bool {
    let (forward_x, forward_z) = forward(yaw);
    let probe = BlockPos::new(
        (position[0] + WATER_LOOKAHEAD * forward_x).floor() as i32,
        position[1].floor() as i32,
        (position[2] + WATER_LOOKAHEAD * forward_z).floor() as i32,
    );
    ctx.read()
        .observation(dimension, probe)
        .is_some_and(|observed| is_fluid(observed.block))
}
/// Shore avoidance input: turn toward the first direction whose near and far
/// probes are both dry, advance while the candidate is in the closed forward
/// half-plane, turn in place otherwise, and reverse only when every direction
/// fails (`passiveShoreInput`).
pub(super) fn shore_input(
    ctx: &TickContext<'_>,
    dimension: Dimension,
    position: [f32; 3],
    lane: &mut ChainLane,
    near_fluid: [bool; 4],
) -> (i8, bool) {
    if let Some((dx, dz)) = walkable_direction(ctx, dimension, position, near_fluid) {
        let want = yaw_toward(dx as f32, dz as f32);
        let (forward_x, forward_z) = forward(lane.yaw);
        let advancing = forward_x * dx as f32 + forward_z * dz as f32 >= 0.0;
        lane.yaw = turn_yaw_toward(lane.yaw, want, MAX_TURN);
        return if advancing { (1, false) } else { (0, false) };
    }
    lane.yaw = normalize_yaw(lane.yaw + std::f32::consts::PI);
    (1, false)
}
/// Squared horizontal distance (`horizontalDistanceSq`), always in the squared
/// domain so no sqrt enters a comparison.
pub(super) fn horizontal_distance_sq(from: [f32; 3], to: [f32; 3]) -> f32 {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    dx * dx + dz * dz
}
/// Facing yaw toward a world offset: `atan2(-dx, -dz)` computed in float64 and
/// narrowed exactly like the Go rows.
pub(super) fn yaw_toward(dx: f32, dz: f32) -> f32 {
    normalize_yaw((f64::from(-dx)).atan2(f64::from(-dz)) as f32)
}
/// Facing unit vector with the shared world-axis conversion
/// (`passiveForward`): `dx = -sin(yaw)`, `dz = -cos(yaw)`.
pub(super) fn forward(yaw: f32) -> (f32, f32) {
    (
        -(f64::from(yaw).sin() as f32),
        -(f64::from(yaw).cos() as f32),
    )
}
/// Yaw normalization (`normalizeYaw`,
/// `packages/server/sim/entity/placement.go`): float64 remainder into
/// [-pi, pi).
pub(super) fn normalize_yaw(yaw: f32) -> f32 {
    let mut normalized = (f64::from(yaw) + std::f64::consts::PI) % (2.0 * std::f64::consts::PI);
    if normalized < 0.0 {
        normalized += 2.0 * std::f64::consts::PI;
    }
    (normalized - std::f64::consts::PI) as f32
}
/// Bounded shortest-arc turn (`turnYawToward`, `passive.go`): land exactly
/// when the step reaches the target, never overshoot, never wrap the long way.
pub(super) fn turn_yaw_toward(current: f32, want: f32, max_step: f32) -> f32 {
    let delta = normalize_yaw(want - current);
    if delta > max_step {
        return normalize_yaw(current + max_step);
    }
    if delta < -max_step {
        return normalize_yaw(current - max_step);
    }
    want
}
/// Outside the birth-chunk neighborhood when the Chebyshev chunk distance
/// exceeds one (`outsideHomeNeighborhood`, `passive.go`).
pub(super) fn outside_home_neighborhood(home: BlockPos, position: [f32; 3]) -> bool {
    let current_block = block_of(position);
    let dx = (i64::from(current_block.x() >> 4) - i64::from(home.x() >> 4)).abs();
    let dz = (i64::from(current_block.z() >> 4) - i64::from(home.z() >> 4)).abs();
    dx > 1 || dz > 1
}

mod targets;
pub(super) use self::targets::active_players;
use self::targets::{idle_target, tempt_target};
