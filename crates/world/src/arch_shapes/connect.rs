//! Pure neighbor connection and shape rules matching Horizon `level/shapes.rs`.

use domain::blocks::{
    BlockId, Connect4, HorizontalFacing, SlabType, StairShape, VerticalHalf, WallSide, block_id,
    state_of,
};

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

/// Computes `StairShape` for a stair at `pos` given a neighbor sampler.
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

fn wall_side_tall(dir: HorizontalFacing, above: u16) -> bool {
    let Some(state) = state_of(above) else {
        return false;
    };
    match state.block() {
        BlockId::CobblestoneWall => !matches!(state.wall_side(dir), Some(WallSide::None)),
        BlockId::OakSlab | BlockId::CobblestoneSlab => {
            matches!(state.slab_type(), Some(SlabType::Double | SlabType::Bottom))
        }
        BlockId::GlassPane | BlockId::IronBars => {
            state.connect4().is_some_and(|mask| mask.has(dir))
        }
        _ => is_face_sturdy(above, SupportFace::Down, SupportType::Full),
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
    let mut sides = [WallSide::None; 4];
    for (i, dir) in dirs.into_iter().enumerate() {
        let nb = sample(dir);
        if wall_connects_to(dir, nb) {
            sides[i] = if wall_side_tall(dir, above) {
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
        let ns_straight = n != WallSide::None
            && s != WallSide::None
            && e == WallSide::None
            && w == WallSide::None;
        let ew_straight = e != WallSide::None
            && w != WallSide::None
            && n == WallSide::None
            && s == WallSide::None;
        !(ns_straight || ew_straight)
    };
    (up, sides)
}
