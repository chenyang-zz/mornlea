use domain::BlockPos;
use domain::blocks::{
    AIR, BLOCK_ID_MAX, CARROT_FIRST, CARROT_MATURE, DOOR_LOWER_EAST_CLOSED, DOOR_LOWER_EAST_OPEN,
    DOOR_LOWER_NORTH_CLOSED, DOOR_LOWER_NORTH_OPEN, DOOR_LOWER_SOUTH_CLOSED, DOOR_LOWER_SOUTH_OPEN,
    DOOR_LOWER_WEST_CLOSED, DOOR_LOWER_WEST_OPEN, DOOR_UPPER, POTATO_FIRST, POTATO_MATURE, SAPLING,
    SHORT_GRASS, SNOW_LAYER_1, SNOW_LAYER_4, TORCH_STANDING, TORCH_WALL_NEG_Z, WATER_LEVEL_7,
    WATER_SOURCE, WHEAT_FIRST, WHEAT_MATURE,
};
use engine::native::contracts::pathfind::{PathBlockTable, PathType};

/// Horizontal arrival radius around a waypoint centre, in blocks.
pub const WAYPOINT_ARRIVAL_RADIUS: f32 = 0.35;
/// Vertical arrival tolerance around a waypoint's standing height, in blocks.
pub const WAYPOINT_VERTICAL_TOLERANCE: f32 = 0.5;

const WAYPOINT_FALLING_VY_THRESHOLD: f32 = -0.025;
const LEDGE_BRAKE_SPEED: f32 = 0.09;
const LEDGE_BRAKE_DISTANCE: f32 = 0.90;
const FALL_LOOKAHEAD_GRAVITY_PER_TICK: f32 = 0.08;
const FALL_LOOKAHEAD_MAX_TICKS: f32 = 8.0;
const AIR_HOLD_DEADBAND: f32 = 0.08;

static WORLD_PATH_TYPES: [PathType; BLOCK_ID_MAX as usize] = PathBlockTable::pack_table(&[
    (AIR, AIR, PathType::Open),
    (WATER_SOURCE, WATER_LEVEL_7, PathType::Water),
    (WHEAT_FIRST, WHEAT_MATURE, PathType::Open),
    (POTATO_FIRST, POTATO_MATURE, PathType::Open),
    (CARROT_FIRST, CARROT_MATURE, PathType::Open),
    (
        DOOR_LOWER_SOUTH_CLOSED,
        DOOR_LOWER_SOUTH_CLOSED,
        PathType::DoorWoodClosed,
    ),
    (
        DOOR_LOWER_SOUTH_OPEN,
        DOOR_LOWER_SOUTH_OPEN,
        PathType::DoorOpenPosX,
    ),
    (
        DOOR_LOWER_WEST_CLOSED,
        DOOR_LOWER_WEST_CLOSED,
        PathType::DoorWoodClosed,
    ),
    (
        DOOR_LOWER_WEST_OPEN,
        DOOR_LOWER_WEST_OPEN,
        PathType::DoorOpenPosZ,
    ),
    (
        DOOR_LOWER_NORTH_CLOSED,
        DOOR_LOWER_NORTH_CLOSED,
        PathType::DoorWoodClosed,
    ),
    (
        DOOR_LOWER_NORTH_OPEN,
        DOOR_LOWER_NORTH_OPEN,
        PathType::DoorOpenNegX,
    ),
    (
        DOOR_LOWER_EAST_CLOSED,
        DOOR_LOWER_EAST_CLOSED,
        PathType::DoorWoodClosed,
    ),
    (
        DOOR_LOWER_EAST_OPEN,
        DOOR_LOWER_EAST_OPEN,
        PathType::DoorOpenNegZ,
    ),
    (DOOR_UPPER, DOOR_UPPER, PathType::DoorUpper),
    (TORCH_STANDING, TORCH_WALL_NEG_Z, PathType::Open),
    (SHORT_GRASS, SHORT_GRASS, PathType::Open),
    (SNOW_LAYER_1, SNOW_LAYER_4, PathType::Open),
    (SAPLING, SAPLING, PathType::Open),
]);

pub(crate) fn world_path_table() -> PathBlockTable {
    PathBlockTable::from_static(&WORLD_PATH_TYPES)
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use domain::blocks::{DOOR_LOWER_FIRST, DOOR_LOWER_LAST, LAVA_SOURCE};
    use world::{SupportFace, door_lower_slab_face};

    #[test]
    fn world_path_table_blocks_lava_source() {
        assert_eq!(world_path_table().path_type(LAVA_SOURCE), PathType::Blocked);
    }

    #[test]
    fn world_path_table_door_open_directions_match_slab_faces() {
        let table = world_path_table();
        for block in DOOR_LOWER_FIRST..=DOOR_LOWER_LAST {
            let open = (block - DOOR_LOWER_FIRST) % 2 == 1;
            let expected = if !open {
                PathType::DoorWoodClosed
            } else {
                match door_lower_slab_face(block).expect("lower door slab face") {
                    SupportFace::East => PathType::DoorOpenPosX,
                    SupportFace::West => PathType::DoorOpenNegX,
                    SupportFace::South => PathType::DoorOpenPosZ,
                    SupportFace::North => PathType::DoorOpenNegZ,
                    face => panic!("unexpected vertical door face {face:?}"),
                }
            };
            assert_eq!(table.path_type(block), expected, "door block {block}");
        }
    }
}
