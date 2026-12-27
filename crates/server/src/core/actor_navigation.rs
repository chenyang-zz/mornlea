use domain::BlockPos;
use domain::blocks::{BLOCK_ID_MAX, BlockId, DoorHalf, state_of};
use engine::native::contracts::pathfind::{PathBlockTable, PathType};
use world::SupportFace;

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

const fn build_world_path_types() -> [PathType; BLOCK_ID_MAX as usize] {
    let mut table = [PathType::Blocked; BLOCK_ID_MAX as usize];
    let mut id = 0usize;
    while id < BLOCK_ID_MAX as usize {
        if let Some(state) = state_of(id as u16) {
            table[id] = match state.block() {
                BlockId::Air
                | BlockId::Wheat
                | BlockId::Potato
                | BlockId::Carrot
                | BlockId::Torch
                | BlockId::ShortGrass
                | BlockId::SnowLayer
                | BlockId::Sapling => PathType::Open,
                BlockId::Water => PathType::Water,
                BlockId::Door => match (state.door_half(), state.open()) {
                    (Some(DoorHalf::Upper), _) => PathType::DoorUpper,
                    (Some(DoorHalf::Lower), Some(false)) => PathType::DoorWoodClosed,
                    (Some(DoorHalf::Lower), Some(true)) => match world::door_slab_face(id as u16) {
                        Some(SupportFace::East) => PathType::DoorOpenPosX,
                        Some(SupportFace::West) => PathType::DoorOpenNegX,
                        Some(SupportFace::South) => PathType::DoorOpenPosZ,
                        Some(SupportFace::North) => PathType::DoorOpenNegZ,
                        _ => PathType::Blocked,
                    },
                    _ => PathType::Blocked,
                },
                _ => PathType::Blocked,
            };
        }
        id += 1;
    }
    table
}

static WORLD_PATH_TYPES: [PathType; BLOCK_ID_MAX as usize] = build_world_path_types();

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
    use domain::blocks::{BlockState, DoorHalf, DoorHinge, HorizontalFacing};
    use world::{SupportFace, door_slab_face};

    #[test]
    fn world_path_table_door_open_directions_match_slab_faces() {
        let table = world_path_table();
        for facing in HorizontalFacing::ALL {
            for half in DoorHalf::ALL {
                for hinge in DoorHinge::ALL {
                    for open in [false, true] {
                        let block = BlockState::door(facing, half, hinge, open).id();
                        let expected = if half == DoorHalf::Upper {
                            PathType::DoorUpper
                        } else if !open {
                            PathType::DoorWoodClosed
                        } else {
                            match door_slab_face(block).expect("lower door slab face") {
                                SupportFace::East => PathType::DoorOpenPosX,
                                SupportFace::West => PathType::DoorOpenNegX,
                                SupportFace::South => PathType::DoorOpenPosZ,
                                SupportFace::North => PathType::DoorOpenNegZ,
                                face => panic!("unexpected vertical door face {face:?}"),
                            }
                        };
                        assert_eq!(
                            table.path_type(block),
                            expected,
                            "door state ({facing:?}, {half:?}, {hinge:?}, open={open}) id={block}"
                        );
                    }
                }
            }
        }
        // Explicit left vs right hinge open-swing parity across all 4 facings.
        for (facing, left_open, right_open) in [
            (
                HorizontalFacing::South,
                PathType::DoorOpenPosX,
                PathType::DoorOpenNegX,
            ),
            (
                HorizontalFacing::West,
                PathType::DoorOpenPosZ,
                PathType::DoorOpenNegZ,
            ),
            (
                HorizontalFacing::North,
                PathType::DoorOpenNegX,
                PathType::DoorOpenPosX,
            ),
            (
                HorizontalFacing::East,
                PathType::DoorOpenNegZ,
                PathType::DoorOpenPosZ,
            ),
        ] {
            assert_eq!(
                table.path_type(
                    BlockState::door(facing, DoorHalf::Lower, DoorHinge::Left, true).id()
                ),
                left_open
            );
            assert_eq!(
                table.path_type(
                    BlockState::door(facing, DoorHalf::Lower, DoorHinge::Right, true).id()
                ),
                right_open
            );
        }
    }
}
