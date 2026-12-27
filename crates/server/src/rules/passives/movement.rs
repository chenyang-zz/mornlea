use super::*;

const FLOAT_SALT: u64 = 0x434F_5746_4C4F_4154;
const STROLL_SALT: u64 = 0x434F_5753_5452_4F4C;
const LOOK_SALT: u64 = 0x434F_574C_4F4F_4B21;
const PANIC_HURT_WINDOW_TICKS: u64 = 40;
const STROLL_SPEED_MULT: f32 = 1.0;
const CHICKEN_SLOW_FALL_DAMPING: f32 = 0.6;
const TEMPT_STOP_SQ: f32 = 2.5 * 2.5;
const TEMPT_CALM_DOWN_TICKS: u16 = 100;
const STROLL_MAX_NO_ACTION_TICKS: u16 = 100;
const STROLL_INTERVAL: u64 = 120;
const LOOK_ROLL_DENOMINATOR: u64 = 50;
const NO_ACTION_RESET_RANGE_SQ: f32 = 32.0 * 32.0;
const ARRIVAL_DIST_SQ: f32 = 0.5 * 0.5;
const MAX_TURN: f32 = 0.2;

#[derive(Clone, Copy)]
pub(super) struct Pose {
    pub(super) position: [f32; 3],
    pub(super) velocity: [f32; 3],
    pub(super) on_ground: bool,
    pub(super) yaw: f32,
}

enum StepPlan {
    Walk { yaw: f32, jump: bool },
    Blocked,
}

pub(super) fn advance_movement(
    ctx: &mut TickContext<'_>,
    key: ActorKey,
    environment: &EnvironmentState,
    players: &[PassivePlayerFact],
    report: &mut PhaseReport,
    snow: Option<&mut PassiveSnowBook>,
) -> Result<(), ServerError> {
    let ActorKey::Passive(id) = key else {
        return Ok(());
    };
    let Some(record) = ctx.read().actor(key).cloned() else {
        return Ok(());
    };
    let Some(runtime) = ctx.read().runtime(key).cloned() else {
        return Ok(());
    };
    let ActorAux::Passive(mut aux) = runtime.aux else {
        return Err(ServerError::Internal {
            invariant: "passive lifecycle aux",
        });
    };
    if aux.fresh {
        aux.fresh = false;
        stage_runtime(ctx, key, ActorAux::Passive(aux))?;
        report.applied += 1;
        return Ok(());
    }
    let prev_aux = aux;
    let kind = match &record.body {
        ActorBody::Passive(body) => PassiveKind::from_wire(body.kind).unwrap_or(PassiveKind::Cow),
        _ => {
            return Err(ServerError::Internal {
                invariant: "passive lifecycle body",
            });
        }
    };
    let profile = kind.profile();
    let now = environment.world_time;
    let pose = Pose {
        position: record.motion.position().get(),
        velocity: record.motion.velocity().get(),
        on_ground: record.motion.on_ground(),
        yaw: record.look.yaw(),
    };
    if !pose
        .position
        .iter()
        .chain(pose.velocity.iter())
        .all(|component| component.is_finite())
    {
        stage_dead(ctx, &record)?;
        ctx.record_passive_quiet_removal(id);
        report.applied += 1;
        return Ok(());
    }

    if nearest_player_dist_sq_3d(players, record.dimension, pose.position)
        .is_some_and(|sq| sq < NO_ACTION_RESET_RANGE_SQ)
    {
        aux.no_action_ticks = 0;
    } else {
        aux.no_action_ticks = aux.no_action_ticks.saturating_add(1);
    }

    let (move_z, jump, next_yaw, speed_mult) = {
        let view = ctx.read();
        let float_roll = {
            let h = splitmix64(
                splitmix64(splitmix64((environment.seed as u64) ^ FLOAT_SALT) ^ now) ^ id.get(),
            );
            roll_f32(h) < 0.8
        };
        let float_jump = float_roll
            && submersion_state(
                &view,
                record.dimension,
                pose.position,
                profile.height,
                profile.eye_height,
            )?
            .in_water;

        let feet = block_pos_of(pose.position)?;
        let (move_z, mut goal_jump, next_yaw, speed_mult) = evaluate_goals(GoalRequest {
            view: &view,
            dimension: record.dimension,
            kind,
            pose,
            feet,
            id: id.get(),
            seed: environment.seed,
            now,
            players,
            aux: &mut aux,
        })?;
        goal_jump |= float_jump;
        (move_z, goal_jump, next_yaw, speed_mult)
    };

    let mut tuning = environment.tunables.physics();
    tuning.walk_speed =
        profile.scaled_walk_speed(environment.tunables.physics().walk_speed, speed_mult);
    let stepped = step_mob(
        &ctx.read(),
        record.dimension,
        MobMoveInput {
            state: PhysicsState {
                position: pose.position,
                velocity: pose.velocity,
                on_ground: pose.on_ground,
            },
            move_x: 0,
            move_z,
            jump,
            yaw: next_yaw,
            tuning,
            eye_height: profile.eye_height,
            height: profile.height,
        },
    )?;
    let mut next = stepped.state;
    if kind == PassiveKind::Chicken && !next.on_ground && next.velocity[1] < 0.0 {
        next.velocity[1] *= CHICKEN_SLOW_FALL_DAMPING;
    }
    let finite = next
        .position
        .iter()
        .chain(next.velocity.iter())
        .all(|component| component.is_finite());
    if !finite || next.position[1] < WORLD_MIN_Y as f32 {
        stage_dead(ctx, &record)?;
        ctx.record_passive_quiet_removal(id);
        report.applied += 1;
        return Ok(());
    }

    let settled = Pose {
        position: next.position,
        velocity: next.velocity,
        on_ground: next.on_ground,
        yaw: next_yaw,
    };
    let pose_changed = settled.position != pose.position
        || settled.velocity != pose.velocity
        || settled.on_ground != pose.on_ground
        || settled.yaw != pose.yaw;
    if pose_changed {
        stage_passive(ctx, &record, settled, ActorAux::Passive(aux))?;
        report.applied += 1;
    } else if aux != prev_aux {
        stage_runtime(ctx, key, ActorAux::Passive(aux))?;
        report.applied += 1;
    }

    if let Some(book) = snow {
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

struct GoalRequest<'a, 'view> {
    view: &'a AuthorityReadView<'view>,
    dimension: Dimension,
    kind: PassiveKind,
    pose: Pose,
    feet: BlockPos,
    id: u64,
    seed: i64,
    now: u64,
    players: &'a [PassivePlayerFact],
    aux: &'a mut PassiveAux,
}

fn evaluate_goals(request: GoalRequest<'_, '_>) -> Result<(i8, bool, f32, f32), ServerError> {
    let GoalRequest {
        view,
        dimension,
        kind,
        pose,
        feet,
        id,
        seed,
        now,
        players,
        aux,
    } = request;
    let panic_speed_mult = kind.panic_speed_mult();
    let tempt_speed_mult = kind.tempt_speed_mult();
    let hurt_active = aux
        .last_hurt_tick
        .is_some_and(|hurt| now >= hurt && now - hurt <= PANIC_HURT_WINDOW_TICKS);
    if let Some(target) = aux.panic_target
        && (arrived_at(pose.position, target) || !is_standable(view, dimension, target))
    {
        aux.panic_target = None;
    }
    if aux.panic_target.is_some() || hurt_active {
        if aux.tempting {
            aux.tempting = false;
            aux.tempt_calm_down = TEMPT_CALM_DOWN_TICKS;
        }
        aux.stroll_target = None;
        aux.look_ticks = 0;
        if aux.panic_target.is_none() && hurt_active {
            aux.panic_target = pick_panic_target(view, dimension, feet, seed, now, id);
        }
        if let Some(target) = aux.panic_target {
            match steer_toward_block(view, dimension, pose, feet, target, false) {
                StepPlan::Walk { yaw, jump } => {
                    return Ok((1, jump, yaw, panic_speed_mult));
                }
                StepPlan::Blocked => {
                    aux.panic_target = None;
                }
            }
        }
        if hurt_active {
            return Ok((0, false, pose.yaw, panic_speed_mult));
        }
    }

    if aux.tempt_calm_down > 0 {
        aux.tempt_calm_down -= 1;
        aux.tempting = false;
    } else if let Some((target_pos, dist_sq)) =
        tempt_target(players, dimension, pose.position, kind.tempt_item())
    {
        aux.tempting = true;
        aux.stroll_target = None;
        aux.no_action_ticks = 0;
        aux.look_ticks = 0;
        let dx = target_pos[0] - pose.position[0];
        let dz = target_pos[2] - pose.position[2];
        let next_yaw = if dx != 0.0 || dz != 0.0 {
            turn_yaw_toward(pose.yaw, yaw_toward(dx, dz), MAX_TURN)
        } else {
            pose.yaw
        };
        if dist_sq < TEMPT_STOP_SQ {
            return Ok((0, false, next_yaw, tempt_speed_mult));
        }
        let jump = should_jump_ahead(view, dimension, pose, feet, dx, dz);
        return Ok((1, jump, next_yaw, tempt_speed_mult));
    } else if aux.tempting {
        aux.tempting = false;
        aux.tempt_calm_down = TEMPT_CALM_DOWN_TICKS;
    }

    if let Some(target) = aux.stroll_target
        && (arrived_at(pose.position, target) || !is_dry_standable(view, dimension, target))
    {
        aux.stroll_target = None;
    }
    if aux.stroll_target.is_none() && aux.no_action_ticks < STROLL_MAX_NO_ACTION_TICKS {
        let roll = splitmix64(splitmix64(splitmix64((seed as u64) ^ STROLL_SALT) ^ now) ^ id);
        if roll.is_multiple_of(STROLL_INTERVAL) {
            aux.stroll_target = pick_stroll_target(view, dimension, feet, seed, now, id);
        }
    }
    if let Some(target) = aux.stroll_target {
        match steer_toward_block(view, dimension, pose, feet, target, true) {
            StepPlan::Walk { yaw, jump } => {
                aux.look_ticks = 0;
                return Ok((1, jump, yaw, STROLL_SPEED_MULT));
            }
            StepPlan::Blocked => {
                aux.stroll_target = None;
            }
        }
    }

    if let Some(target_pos) = look_at_player_target(players, dimension, pose.position) {
        aux.look_ticks = 0;
        let dx = target_pos[0] - pose.position[0];
        let dz = target_pos[2] - pose.position[2];
        let next_yaw = if dx != 0.0 || dz != 0.0 {
            turn_yaw_toward(pose.yaw, yaw_toward(dx, dz), MAX_TURN)
        } else {
            pose.yaw
        };
        return Ok((0, false, next_yaw, STROLL_SPEED_MULT));
    }
    if aux.look_ticks > 0 {
        aux.look_ticks -= 1;
        let next_yaw = turn_yaw_toward(pose.yaw, aux.look_yaw, MAX_TURN);
        return Ok((0, false, next_yaw, STROLL_SPEED_MULT));
    }
    let look_hash = splitmix64(splitmix64(splitmix64((seed as u64) ^ LOOK_SALT) ^ now) ^ id);
    if look_hash.is_multiple_of(LOOK_ROLL_DENOMINATOR) {
        let next = splitmix64(look_hash);
        aux.look_ticks = 20 + (next % 20) as u16;
        aux.look_yaw = normalize_yaw(roll_f32(splitmix64(next)) * std::f32::consts::TAU);
        let next_yaw = turn_yaw_toward(pose.yaw, aux.look_yaw, MAX_TURN);
        return Ok((0, false, next_yaw, STROLL_SPEED_MULT));
    }
    Ok((0, false, pose.yaw, STROLL_SPEED_MULT))
}

fn arrived_at(position: [f32; 3], target: BlockPos) -> bool {
    let center = [
        target.x() as f32 + 0.5,
        target.y() as f32,
        target.z() as f32 + 0.5,
    ];
    horizontal_distance_sq(position, center) <= ARRIVAL_DIST_SQ
}

fn steer_toward_block(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pose: Pose,
    feet: BlockPos,
    target: BlockPos,
    avoid_water: bool,
) -> StepPlan {
    let dx = target.x() as f32 + 0.5 - pose.position[0];
    let dz = target.z() as f32 + 0.5 - pose.position[2];
    let len = (f64::from(dx) * f64::from(dx) + f64::from(dz) * f64::from(dz)).sqrt();
    if len == 0.0 || !len.is_finite() {
        return StepPlan::Blocked;
    }
    let yaw = yaw_toward(dx, dz);
    let step_x = (pose.position[0] + (dx as f64 / len) as f32 * 0.65).floor() as i32;
    let step_z = (pose.position[2] + (dz as f64 / len) as f32 * 0.65).floor() as i32;
    if step_x != feet.x() || step_z != feet.z() {
        let ahead_foot = view.block(dimension, BlockPos::new(step_x, feet.y(), step_z));
        let ahead_head = view.block(dimension, BlockPos::new(step_x, feet.y() + 1, step_z));
        if avoid_water {
            let ahead_below = view.block(dimension, BlockPos::new(step_x, feet.y() - 1, step_z));
            if ahead_foot.is_some_and(is_water) || ahead_below.is_some_and(is_water) {
                return StepPlan::Blocked;
            }
        }
        if let Some(foot_block) = ahead_foot
            && !is_empty_collision_block(foot_block)
        {
            let ahead_above = view.block(dimension, BlockPos::new(step_x, feet.y() + 2, step_z));
            let climbable = ahead_head.is_some_and(is_empty_collision_block)
                && ahead_above.is_some_and(is_empty_collision_block);
            if !climbable {
                return StepPlan::Blocked;
            }
            return StepPlan::Walk {
                yaw,
                jump: pose.on_ground,
            };
        }
        if ahead_head.is_some_and(|block| !is_empty_collision_block(block)) {
            return StepPlan::Blocked;
        }
    }
    StepPlan::Walk { yaw, jump: false }
}

fn should_jump_ahead(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pose: Pose,
    feet: BlockPos,
    dx: f32,
    dz: f32,
) -> bool {
    if !pose.on_ground {
        return false;
    }
    let len = (f64::from(dx) * f64::from(dx) + f64::from(dz) * f64::from(dz)).sqrt();
    if len == 0.0 || !len.is_finite() {
        return false;
    }
    let step_x = (pose.position[0] + (dx as f64 / len) as f32 * 0.65).floor() as i32;
    let step_z = (pose.position[2] + (dz as f64 / len) as f32 * 0.65).floor() as i32;
    if step_x == feet.x() && step_z == feet.z() {
        return false;
    }
    let ahead_foot = view.block(dimension, BlockPos::new(step_x, feet.y(), step_z));
    let ahead_head = view.block(dimension, BlockPos::new(step_x, feet.y() + 1, step_z));
    let ahead_above = view.block(dimension, BlockPos::new(step_x, feet.y() + 2, step_z));
    ahead_foot.is_some_and(|block| !is_empty_collision_block(block))
        && ahead_head.is_some_and(is_empty_collision_block)
        && ahead_above.is_some_and(is_empty_collision_block)
}

fn yaw_toward(dx: f32, dz: f32) -> f32 {
    normalize_yaw((f64::from(-dx)).atan2(f64::from(-dz)) as f32)
}

fn turn_yaw_toward(current: f32, want: f32, max_step: f32) -> f32 {
    let delta = normalize_yaw(want - current);
    if delta > max_step {
        return normalize_yaw(current + max_step);
    }
    if delta < -max_step {
        return normalize_yaw(current - max_step);
    }
    want
}

mod targets;
pub(super) use self::targets::{PassivePlayerFact, collect_passive_players};
use self::targets::{
    is_dry_standable, is_standable, look_at_player_target, nearest_player_dist_sq_3d,
    pick_panic_target, pick_stroll_target, tempt_target,
};
