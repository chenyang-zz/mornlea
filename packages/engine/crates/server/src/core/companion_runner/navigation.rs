use super::*;

const WAYPOINT_FALLING_VY_THRESHOLD: f32 = -0.025;
const LEDGE_BRAKE_SPEED: f32 = 0.09;
const LEDGE_BRAKE_DISTANCE: f32 = 0.90;
const FALL_LOOKAHEAD_GRAVITY_PER_TICK: f32 = 0.08;
const FALL_LOOKAHEAD_MAX_TICKS: f32 = 8.0;
const AIR_HOLD_DEADBAND: f32 = 0.08;

pub(crate) fn waypoint_arrived(
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
    cell: BlockPos,
) -> bool {
    let dx = position[0] - (cell.x() as f32 + 0.5);
    let dz = position[2] - (cell.z() as f32 + 0.5);
    let dy = position[1] - cell.y() as f32;
    dx * dx + dz * dz <= WAYPOINT_ARRIVAL_RADIUS * WAYPOINT_ARRIVAL_RADIUS
        && (-WAYPOINT_VERTICAL_TOLERANCE..=WAYPOINT_VERTICAL_TOLERANCE).contains(&dy)
        && (on_ground || velocity[1] >= WAYPOINT_FALLING_VY_THRESHOLD)
}

pub(super) fn arrived(
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
    cell: BlockPos,
) -> bool {
    waypoint_arrived(position, velocity, on_ground, cell)
}

pub(crate) enum DescentSteer {
    NotDescending,
    Hold,
    Toward { dx: f32, dz: f32 },
}

pub(crate) fn descent_steer(
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
    target: BlockPos,
) -> DescentSteer {
    let tx = target.x() as f32 + 0.5;
    let tz = target.z() as f32 + 0.5;
    let dx = tx - position[0];
    let dz = tz - position[2];
    let dy = position[1] - target.y() as f32;
    let descending = dy > WAYPOINT_VERTICAL_TOLERANCE
        || (!on_ground
            && velocity[1] < WAYPOINT_FALLING_VY_THRESHOLD
            && dy > -WAYPOINT_VERTICAL_TOLERANCE);
    if !descending {
        return DescentSteer::NotDescending;
    }
    if on_ground {
        let dist_h = dx.hypot(dz);
        let speed_h = velocity[0].hypot(velocity[2]);
        if (speed_h > LEDGE_BRAKE_SPEED && dist_h <= LEDGE_BRAKE_DISTANCE) || dist_h < 1e-6 {
            DescentSteer::Hold
        } else {
            DescentSteer::Toward { dx, dz }
        }
    } else {
        let t_look = (2.0 * dy.max(0.0) / FALL_LOOKAHEAD_GRAVITY_PER_TICK)
            .sqrt()
            .min(FALL_LOOKAHEAD_MAX_TICKS);
        let ex = tx - (position[0] + velocity[0] * t_look);
        let ez = tz - (position[2] + velocity[2] * t_look);
        if ex.hypot(ez) <= AIR_HOLD_DEADBAND {
            DescentSteer::Hold
        } else {
            DescentSteer::Toward { dx: ex, dz: ez }
        }
    }
}

/// The host and the authoritative runner resolve the same wire block IDs.
pub fn plan_block_id(block: PlanBlock) -> u16 {
    match block {
        PlanBlock::Brick => 21,
        PlanBlock::Chest => 11,
        PlanBlock::Clay => 24,
        PlanBlock::Cobblestone => 13,
        PlanBlock::Dirt => 3,
        PlanBlock::Furnace => 9,
        PlanBlock::Glass => 20,
        PlanBlock::Grass => 4,
        PlanBlock::Gravel => 16,
        PlanBlock::IronBlock => 10,
        PlanBlock::Leaves => 19,
        PlanBlock::LightBlock => 12,
        PlanBlock::MossyCobblestone => 26,
        PlanBlock::OakLog => 17,
        PlanBlock::OakPlanks => 18,
        PlanBlock::RoofTile => 23,
        PlanBlock::Sand => 15,
        PlanBlock::SmoothStone => 14,
        PlanBlock::SnowBlock => 25,
        PlanBlock::Stone => 2,
        PlanBlock::StoneBrick => 6,
        PlanBlock::WhiteWool => 22,
        PlanBlock::Workbench => 45,
    }
}

/// Block id of air.
pub(super) const AIR_BLOCK: u16 = 0;

/// Whether the eye-to-target-centre distance is within the interaction
/// reach, the same anchor the authority mining ray uses. Occlusion is not
/// judged: a placement target is always an air cell.
pub fn within_interaction_reach(
    position: [f32; 3],
    eye_height: f32,
    reach: f32,
    target: BlockPos,
) -> bool {
    let eye_y = position[1] + eye_height;
    let dx = position[0] - (target.x() as f32 + 0.5);
    let dy = eye_y - (target.y() as f32 + 0.5);
    let dz = position[2] - (target.z() as f32 + 0.5);
    dx * dx + dy * dy + dz * dz <= reach * reach
}

/// The fixed approach goal for a mine or place target: checks adjacent cells
/// in `dy in [0, 1, -1]` then `-X, +X, -Z, +Z` order using `world_path_table()`.
/// Prefers dry open standing cells on `PathType::Blocked` support, falls back
/// to solid-supported water or open-door cells, then wadeable water cells, and
/// returns the +X same-layer sentinel when nothing stands.
pub fn interaction_goal(target: BlockPos, block_at: impl Fn(BlockPos) -> Option<u16>) -> BlockPos {
    use engine::native::contracts::pathfind::PathType;

    let table = world_path_table();
    let offset = |dx: i32, dy: i32, dz: i32| {
        BlockPos::new(
            target.x().saturating_add(dx),
            target.y().saturating_add(dy),
            target.z().saturating_add(dz),
        )
    };
    let mut supported_fallback = None;
    let mut water_fallback = None;
    for dy in [0, 1, -1] {
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let cell = offset(dx, dy, dz);
            let (Some(feet), Some(head), Some(support)) = (
                block_at(cell),
                block_at(offset(dx, dy + 1, dz)),
                block_at(offset(dx, dy - 1, dz)),
            ) else {
                continue;
            };
            let feet_type = table.path_type(feet);
            let head_type = table.path_type(head);
            let support_type = table.path_type(support);
            if feet_type == PathType::Open
                && head_type == PathType::Open
                && support_type == PathType::Blocked
            {
                return cell;
            }
            if head_type.is_passable()
                && (feet_type == PathType::Water || feet_type.is_door_open())
                && support_type == PathType::Blocked
            {
                supported_fallback.get_or_insert(cell);
            } else if feet_type == PathType::Water && head_type.is_passable() {
                water_fallback.get_or_insert(cell);
            }
        }
    }
    supported_fallback
        .or(water_fallback)
        .unwrap_or_else(|| offset(1, 0, 0))
}

/// The standing (feet) cell a position occupies.
pub fn standing_cell(position: [f32; 3]) -> BlockPos {
    BlockPos::new(
        position[0].floor() as i32,
        position[1].floor() as i32,
        position[2].floor() as i32,
    )
}

pub(super) fn within_follow_distance(from: [f32; 3], to: [f32; 3]) -> bool {
    let dx = from[0] - to[0];
    let dz = from[2] - to[2];
    dx * dx + dz * dz <= FOLLOW_DISTANCE_BLOCKS * FOLLOW_DISTANCE_BLOCKS
}

pub(super) fn drifted(goal: BlockPos, target: [f32; 3]) -> bool {
    let dx = goal.x() as f32 + 0.5 - target[0];
    let dz = goal.z() as f32 + 0.5 - target[2];
    dx * dx + dz * dz > FOLLOW_REPLAN_DRIFT_BLOCKS * FOLLOW_REPLAN_DRIFT_BLOCKS
}

pub(super) fn steer_toward(
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
    target: BlockPos,
) -> Option<CompanionAction> {
    match descent_steer(position, velocity, on_ground, target) {
        DescentSteer::NotDescending => Some(move_toward(position, target)),
        DescentSteer::Hold => None,
        DescentSteer::Toward { dx, dz } => Some(CompanionAction::Move {
            move_x: 0,
            move_z: 1,
            jump: false,
            yaw: (-dx).atan2(-dz),
        }),
    }
}

/// Canonical forward movement toward a waypoint: yaw faces the target,
/// forward input is full, and a waypoint at least one block above the
/// feet asks for a jump. Displacement itself stays with the physics
/// kernel on the authority tick.
pub fn move_toward(position: [f32; 3], target: BlockPos) -> CompanionAction {
    let dx = target.x() as f32 + 0.5 - position[0];
    let dz = target.z() as f32 + 0.5 - position[2];
    let feet_y = position[1].floor() as i32;
    CompanionAction::Move {
        move_x: 0,
        move_z: 1,
        jump: target.y() > feet_y,
        yaw: (-dx).atan2(-dz),
    }
}
