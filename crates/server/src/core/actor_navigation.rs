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
            let block = state.block();
            table[id] = if matches!(
                block,
                BlockId::Air
                    | BlockId::Wheat
                    | BlockId::Potato
                    | BlockId::Carrot
                    | BlockId::Torch
                    | BlockId::RedstoneTorch
                    | BlockId::SoulTorch
                    | BlockId::ShortGrass
                    | BlockId::SnowLayer
                    | BlockId::Fern
                    | BlockId::SugarCane
                    | BlockId::OakSign
                    | BlockId::OakWallSign
            ) || block.is_sapling()
                || block.is_flower()
                || block.is_mushroom()
                || block.is_double_plant()
            {
                PathType::Open
            } else {
                match block {
                    BlockId::Water => PathType::Water,
                    BlockId::Lava | BlockId::Fire | BlockId::SoulFire => PathType::Lava,
                    BlockId::Campfire | BlockId::SoulCampfire
                        if matches!(state.lit(), Some(true)) =>
                    {
                        PathType::Lava
                    }
                    BlockId::Door => match (state.door_half(), state.open()) {
                        (Some(DoorHalf::Upper), _) => PathType::DoorUpper,
                        (Some(DoorHalf::Lower), Some(false)) => PathType::DoorWoodClosed,
                        (Some(DoorHalf::Lower), Some(true)) => {
                            match world::door_slab_face(id as u16) {
                                Some(SupportFace::East) => PathType::DoorOpenPosX,
                                Some(SupportFace::West) => PathType::DoorOpenNegX,
                                Some(SupportFace::South) => PathType::DoorOpenPosZ,
                                Some(SupportFace::North) => PathType::DoorOpenNegZ,
                                _ => PathType::Blocked,
                            }
                        }
                        _ => PathType::Blocked,
                    },
                    BlockId::OakFenceGate => {
                        if matches!(state.open(), Some(true)) {
                            PathType::DoorOpen
                        } else {
                            PathType::Blocked
                        }
                    }
                    _ => PathType::Blocked,
                }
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
    use crate::core::companion_runner::interaction_goal;
    use domain::blocks::{
        AIR, BlockState, DoorHalf, DoorHinge, HorizontalFacing, LAVA_SOURCE, STONE,
    };
    use engine::native::contracts::pathfind::{PathCell, PathError, PathGrid, PathScratch};
    use engine::native::pathfind::{find_path, is_standing, node_path_type};
    use world::{SupportFace, door_slab_face};

    fn make_grid(size: [u32; 3], write: impl Fn(i32, i32, i32) -> u16) -> PathGrid {
        let total = size[0] as usize * size[1] as usize * size[2] as usize;
        let mut blocks = Vec::with_capacity(total);
        for x in 0..size[0] as i32 {
            for z in 0..size[2] as i32 {
                for y in 0..size[1] as i32 {
                    blocks.push(write(x, y, z));
                }
            }
        }
        PathGrid::try_new(
            PathCell { x: 0, y: 0, z: 0 },
            size,
            blocks.into_boxed_slice(),
            world_path_table(),
            Vec::new(),
        )
        .unwrap()
    }

    #[test]
    fn lava_source_is_not_walkable_support_and_paths_avoid_lava_pools() {
        let table = world_path_table();
        assert!(!table.is_passable(LAVA_SOURCE));

        let lava_trench = make_grid([5, 4, 1], |x, y, _| {
            if y == 0 {
                if (1..=3).contains(&x) {
                    LAVA_SOURCE
                } else {
                    STONE
                }
            } else {
                AIR
            }
        });
        assert_eq!(
            node_path_type(&lava_trench, PathCell { x: 2, y: 1, z: 0 }),
            PathType::Open
        );
        assert!(!is_standing(&lava_trench, PathCell { x: 2, y: 1, z: 0 }));
        let mut scratch = PathScratch::try_with_capacity(20).unwrap();
        assert_eq!(
            find_path(
                &lava_trench,
                PathCell { x: 0, y: 1, z: 0 },
                PathCell { x: 4, y: 1, z: 0 },
                &mut scratch,
            ),
            Err(PathError::Unreachable)
        );

        let lava_with_bridge = make_grid([5, 4, 2], |x, y, z| {
            if y == 0 {
                if z == 0 && (1..=3).contains(&x) {
                    LAVA_SOURCE
                } else {
                    STONE
                }
            } else {
                AIR
            }
        });
        let mut bridge_scratch = PathScratch::try_with_capacity(40).unwrap();
        let detour = find_path(
            &lava_with_bridge,
            PathCell { x: 0, y: 1, z: 0 },
            PathCell { x: 4, y: 1, z: 0 },
            &mut bridge_scratch,
        )
        .unwrap();
        assert!(detour.reached());
        assert!(
            detour
                .waypoints()
                .iter()
                .all(|wp| !(wp.z == 0 && (1..=3).contains(&wp.x))),
            "path must detour around lava pool instead of walking over it: {:?}",
            detour.waypoints()
        );

        let lava_drop = make_grid([2, 6, 1], |x, y, _| {
            if x == 0 && y <= 2 {
                STONE
            } else if x == 1 && y == 1 {
                LAVA_SOURCE
            } else if y == 0 {
                STONE
            } else {
                AIR
            }
        });
        let mut drop_scratch = PathScratch::try_with_capacity(12).unwrap();
        assert_eq!(
            find_path(
                &lava_drop,
                PathCell { x: 0, y: 3, z: 0 },
                PathCell { x: 1, y: 2, z: 0 },
                &mut drop_scratch,
            ),
            Err(PathError::Unreachable)
        );

        let target = BlockPos::new(2, 1, 2);
        let goal = interaction_goal(target, |pos| {
            if pos == target {
                Some(STONE)
            } else if pos.y() == 0 {
                Some(if pos.x() == 1 && pos.z() == 2 {
                    LAVA_SOURCE
                } else {
                    STONE
                })
            } else {
                Some(AIR)
            }
        });
        assert_eq!(
            goal,
            BlockPos::new(3, 1, 2),
            "interaction_goal must not pick an air cell directly above lava"
        );
    }

    #[test]
    fn world_path_table_blocks_lava_source() {
        let table = world_path_table();
        assert_eq!(table.path_type(LAVA_SOURCE), PathType::Lava);
        assert!(!table.is_passable(LAVA_SOURCE));
        for hazard in [
            domain::blocks::LAVA_FALLING,
            domain::blocks::LAVA_LEVEL_7,
            domain::blocks::FIRE,
            domain::blocks::SOUL_FIRE,
        ] {
            assert_eq!(table.path_type(hazard), PathType::Lava);
            assert!(!table.is_passable(hazard));
        }
    }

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
