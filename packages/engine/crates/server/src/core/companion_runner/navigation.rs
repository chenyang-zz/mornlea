use super::*;

pub(super) fn arrived(
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
    cell: BlockPos,
) -> bool {
    waypoint_arrived(position, velocity, on_ground, cell)
}

pub fn plan_block_id(block: PlanBlock) -> u16 {
    block.block_id()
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
