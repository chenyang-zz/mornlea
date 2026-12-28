use domain::blocks::{
    BlockId, Connect4, HorizontalFacing, StairShape, TORCH_STANDING, VerticalHalf, WallSide,
    block_id, state_of,
};
use engine::native::contracts::collision::CellBoxes;

use crate::block_support::{SupportFace, SupportType, is_face_sturdy};

fn is_exception_for_connection(block: u16) -> bool {
    let Some(id) = block_id(block) else {
        return true;
    };
    if id.is_leaves() {
        return true;
    }
    matches!(
        id,
        BlockId::Barrier | BlockId::Pumpkin | BlockId::Melon | BlockId::WhiteCarpet
    )
}

fn is_sturdy_horizontal(neighbor: u16, dir_from_self: HorizontalFacing) -> bool {
    let face = match dir_from_self.opposite() {
        HorizontalFacing::North => SupportFace::North,
        HorizontalFacing::South => SupportFace::South,
        HorizontalFacing::East => SupportFace::East,
        HorizontalFacing::West => SupportFace::West,
    };
    is_face_sturdy(neighbor, face, SupportType::Full)
}

fn same_axis(a: HorizontalFacing, b: HorizontalFacing) -> bool {
    matches!(
        (a, b),
        (
            HorizontalFacing::North | HorizontalFacing::South,
            HorizontalFacing::North | HorizontalFacing::South
        ) | (
            HorizontalFacing::East | HorizontalFacing::West,
            HorizontalFacing::East | HorizontalFacing::West
        )
    )
}

fn fence_gate_connects(neighbor: u16, dir_from_self: HorizontalFacing) -> bool {
    let Some(state) = state_of(neighbor) else {
        return false;
    };
    if state.block() != BlockId::OakFenceGate {
        return false;
    }
    let Some(gate_facing) = state.facing() else {
        return false;
    };
    same_axis(gate_facing, dir_from_self.clockwise())
}

pub fn compute_stair_shape(
    facing: HorizontalFacing,
    half: VerticalHalf,
    mut sample: impl FnMut(HorizontalFacing) -> u16,
) -> StairShape {
    let can_take = |dir: HorizontalFacing, s: &mut dyn FnMut(HorizontalFacing) -> u16| -> bool {
        let nb = s(dir);
        let Some(ns) = state_of(nb) else {
            return true;
        };
        !ns.block().is_stairs() || ns.facing() != Some(facing) || ns.vertical_half() != Some(half)
    };

    let behind = sample(facing);
    if let Some(bs) = state_of(behind)
        && bs.block().is_stairs()
        && bs.vertical_half() == Some(half)
        && let Some(behind_facing) = bs.facing()
        && !same_axis(behind_facing, facing)
        && can_take(behind_facing.opposite(), &mut sample)
    {
        return if behind_facing == facing.counter_clockwise() {
            StairShape::OuterLeft
        } else {
            StairShape::OuterRight
        };
    }

    let front = sample(facing.opposite());
    if let Some(fs) = state_of(front)
        && fs.block().is_stairs()
        && fs.vertical_half() == Some(half)
        && let Some(front_facing) = fs.facing()
        && !same_axis(front_facing, facing)
        && can_take(front_facing, &mut sample)
    {
        return if front_facing == facing.counter_clockwise() {
            StairShape::InnerLeft
        } else {
            StairShape::InnerRight
        };
    }

    StairShape::Straight
}

/// Computes 4-way horizontal connections for `OakFence`.
pub fn compute_fence_connections(mut sample: impl FnMut(HorizontalFacing) -> u16) -> Connect4 {
    let connects = |dir: HorizontalFacing, nb: u16| -> bool {
        let same_fence = block_id(nb) == Some(BlockId::OakFence);
        let gate = fence_gate_connects(nb, dir);
        let solid = !is_exception_for_connection(nb) && is_sturdy_horizontal(nb, dir);
        solid || same_fence || gate
    };
    let n = connects(HorizontalFacing::North, sample(HorizontalFacing::North));
    let e = connects(HorizontalFacing::East, sample(HorizontalFacing::East));
    let s = connects(HorizontalFacing::South, sample(HorizontalFacing::South));
    let w = connects(HorizontalFacing::West, sample(HorizontalFacing::West));
    Connect4::from_dirs(n, e, s, w)
}

/// Computes whether a fence gate sinks by 3 px to sit flush against adjacent stone walls.
pub fn compute_fence_gate_in_wall(
    facing: HorizontalFacing,
    mut sample: impl FnMut(HorizontalFacing) -> u16,
) -> bool {
    let is_wall = |nb: u16| block_id(nb) == Some(BlockId::CobblestoneWall);
    is_wall(sample(facing.clockwise())) || is_wall(sample(facing.counter_clockwise()))
}

/// Computes 4-way horizontal connections for `GlassPane` and `IronBars`.
pub fn compute_pane_connections(mut sample: impl FnMut(HorizontalFacing) -> u16) -> Connect4 {
    let connects = |dir: HorizontalFacing, nb: u16| -> bool {
        let Some(id) = block_id(nb) else {
            return false;
        };
        id.is_pane_or_bars()
            || id == BlockId::CobblestoneWall
            || (!is_exception_for_connection(nb) && is_sturdy_horizontal(nb, dir))
    };
    let n = connects(HorizontalFacing::North, sample(HorizontalFacing::North));
    let e = connects(HorizontalFacing::East, sample(HorizontalFacing::East));
    let s = connects(HorizontalFacing::South, sample(HorizontalFacing::South));
    let w = connects(HorizontalFacing::West, sample(HorizontalFacing::West));
    Connect4::from_dirs(n, e, s, w)
}

fn wall_connects_to(dir: HorizontalFacing, nb: u16) -> bool {
    let Some(id) = block_id(nb) else {
        return false;
    };
    id == BlockId::CobblestoneWall
        || id.is_pane_or_bars()
        || fence_gate_connects(nb, dir)
        || (!is_exception_for_connection(nb) && is_sturdy_horizontal(nb, dir))
}

fn is_wall_post_override(above: u16) -> bool {
    above == TORCH_STANDING
}

fn covers_strip(boxes: &[(u8, u8, u8, u8)], x0: u8, z0: u8, x1: u8, z1: u8) -> bool {
    for x in x0..x1 {
        for z in z0..z1 {
            if !boxes
                .iter()
                .any(|&(bx0, bz0, bx1, bz1)| x >= bx0 && x < bx1 && z >= bz0 && z < bz1)
            {
                return false;
            }
        }
    }
    true
}

#[derive(Clone, Copy, Default)]
struct WallCover {
    post: bool,
    sides: [bool; 4],
}

fn wall_cover(above: u16) -> WallCover {
    const POST_STRIP: (u8, u8, u8, u8) = (7, 7, 9, 9);
    const NORTH_STRIP: (u8, u8, u8, u8) = (7, 0, 9, 9);
    const EAST_STRIP: (u8, u8, u8, u8) = (7, 7, 16, 9);
    const SOUTH_STRIP: (u8, u8, u8, u8) = (7, 7, 9, 16);
    const WEST_STRIP: (u8, u8, u8, u8) = (0, 7, 9, 9);
    const SIDE_STRIPS: [(u8, u8, u8, u8); 4] = [NORTH_STRIP, EAST_STRIP, SOUTH_STRIP, WEST_STRIP];

    if let Some(state) = state_of(above)
        && state.block() == BlockId::CobblestoneWall
    {
        let sides = [
            HorizontalFacing::North,
            HorizontalFacing::East,
            HorizontalFacing::South,
            HorizontalFacing::West,
        ]
        .map(|dir| !matches!(state.wall_side(dir), Some(WallSide::None) | None));
        return WallCover {
            post: state.wall_up() == Some(true),
            sides,
        };
    }

    let mut footprints = Vec::with_capacity(8);
    let push_box = |min: [f64; 3], max: [f64; 3], out: &mut Vec<(u8, u8, u8, u8)>| {
        if min[1] <= 1e-6 && max[1] > 1e-6 {
            let x0 = (min[0] * 16.0).round().clamp(0.0, 16.0) as u8;
            let z0 = (min[2] * 16.0).round().clamp(0.0, 16.0) as u8;
            let x1 = (max[0] * 16.0).round().clamp(0.0, 16.0) as u8;
            let z1 = (max[2] * 16.0).round().clamp(0.0, 16.0) as u8;
            if x0 < x1 && z0 < z1 {
                out.push((x0, z0, x1, z1));
            }
        }
    };
    match crate::block_collision_boxes(above) {
        CellBoxes::One(b) => push_box(b.minimum, b.maximum, &mut footprints),
        CellBoxes::Slice(slice) => {
            for b in slice {
                push_box(
                    b.minimum.map(f64::from),
                    b.maximum.map(f64::from),
                    &mut footprints,
                );
            }
        }
        CellBoxes::Empty | CellBoxes::Unloaded => return WallCover::default(),
    }
    if footprints.is_empty() {
        return WallCover::default();
    }
    WallCover {
        post: covers_strip(
            &footprints,
            POST_STRIP.0,
            POST_STRIP.1,
            POST_STRIP.2,
            POST_STRIP.3,
        ),
        sides: SIDE_STRIPS.map(|(x0, z0, x1, z1)| covers_strip(&footprints, x0, z0, x1, z1)),
    }
}

/// Computes `(up, [north, east, south, west])` for a `CobblestoneWall`.
pub fn compute_wall_state(
    mut sample: impl FnMut(HorizontalFacing) -> u16,
    above: u16,
) -> (bool, [WallSide; 4]) {
    let dirs = [
        HorizontalFacing::North,
        HorizontalFacing::East,
        HorizontalFacing::South,
        HorizontalFacing::West,
    ];
    let cover = wall_cover(above);
    let mut sides = [WallSide::None; 4];
    for (i, dir) in dirs.into_iter().enumerate() {
        let nb = sample(dir);
        if wall_connects_to(dir, nb) {
            sides[i] = if cover.sides[i] {
                WallSide::Tall
            } else {
                WallSide::Low
            };
        }
    }
    let [n, e, s, w] = sides;
    let above_is_wall_up = state_of(above)
        .is_some_and(|st| st.block() == BlockId::CobblestoneWall && st.wall_up() == Some(true));
    let up = if above_is_wall_up {
        true
    } else {
        let (nn, en, sn, wn) = (
            n == WallSide::None,
            e == WallSide::None,
            s == WallSide::None,
            w == WallSide::None,
        );
        if (nn && sn && wn && en) || nn != sn || wn != en {
            true
        } else if (n == WallSide::Tall && s == WallSide::Tall)
            || (e == WallSide::Tall && w == WallSide::Tall)
        {
            false
        } else {
            is_wall_post_override(above) || cover.post
        }
    };
    (up, sides)
}
