use super::*;

/// Whether the position is within the horizontal arrival radius of the
/// waypoint centre.
pub(super) fn arrived(position: [f32; 3], cell: BlockPos) -> bool {
    let dx = position[0] - (cell.x() as f32 + 0.5);
    let dz = position[2] - (cell.z() as f32 + 0.5);
    dx * dx + dz * dz <= WAYPOINT_ARRIVAL_RADIUS * WAYPOINT_ARRIVAL_RADIUS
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

/// The fixed approach goal for a mine or place target: the first adjacent
/// standing cell, same layer then one up then one down, each in -X, +X,
/// -Z, +Z order. A standing cell has air feet and head over a non-air
/// support; an unreadable cell never stands. When nothing stands the +X
/// same-layer cell is returned and path search decides reachability.
pub fn interaction_goal(target: BlockPos, block_at: impl Fn(BlockPos) -> Option<u16>) -> BlockPos {
    let offset = |dx: i32, dy: i32, dz: i32| {
        BlockPos::new(
            target.x().saturating_add(dx),
            target.y().saturating_add(dy),
            target.z().saturating_add(dz),
        )
    };
    for dy in [0, 1, -1] {
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let cell = offset(dx, dy, dz);
            let feet = block_at(cell);
            let head = block_at(offset(dx, dy + 1, dz));
            let support = block_at(offset(dx, dy - 1, dz));
            if feet == Some(AIR_BLOCK)
                && head == Some(AIR_BLOCK)
                && support.is_some_and(|block| block != AIR_BLOCK)
            {
                return cell;
            }
        }
    }
    offset(1, 0, 0)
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
