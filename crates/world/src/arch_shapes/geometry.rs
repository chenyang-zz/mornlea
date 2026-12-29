use domain::blocks::{
    BlockId, BlockState, ChestType, Connect4, DripstoneThickness, HorizontalFacing, SlabType,
    StairShape, VerticalDirection, VerticalHalf, WallSide,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RawBox {
    pub(super) min: [u8; 3],
    pub(super) max: [u8; 3],
}

impl RawBox {
    pub(super) const fn new(min: [u8; 3], max: [u8; 3]) -> Self {
        Self { min, max }
    }
}

pub(super) fn append_mesh_boxes(state: BlockState, out: &mut Vec<RawBox>) {
    match state.block() {
        BlockId::OakStairs | BlockId::CobblestoneStairs => {
            append_stairs(state, out);
        }
        BlockId::OakSlab | BlockId::CobblestoneSlab => match state.slab_type() {
            Some(SlabType::Bottom) => out.push(RawBox::new([0, 0, 0], [16, 8, 16])),
            Some(SlabType::Top) => out.push(RawBox::new([0, 8, 0], [16, 16, 16])),
            _ => {}
        },
        BlockId::OakFence => append_fence_mesh(state.connect4().unwrap_or(Connect4::NONE), out),
        BlockId::OakFenceGate => append_fence_gate_mesh(state, out),
        BlockId::OakTrapdoor => append_trapdoor(state, out),
        BlockId::Ladder => {
            if let Some(facing) = state.facing() {
                out.push(wall_plate(facing, 1));
            }
        }
        BlockId::CobblestoneWall => append_wall(state, false, out),
        BlockId::GlassPane | BlockId::IronBars => {
            append_pane(state.connect4().unwrap_or(Connect4::NONE), out);
        }
        BlockId::WhiteCarpet => out.push(RawBox::new([0, 0, 0], [16, 1, 16])),
        BlockId::Chest => append_chest(state, out),
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => append_anvil(state, out),
        BlockId::DragonEgg => append_dragon_egg_mesh(out),
        BlockId::PointedDripstone => append_pointed_dripstone(state, out),
        _ => {}
    }
}

pub(super) fn append_collision_boxes(state: BlockState, out: &mut Vec<RawBox>) {
    match state.block() {
        BlockId::OakStairs | BlockId::CobblestoneStairs => append_stairs(state, out),
        BlockId::OakSlab | BlockId::CobblestoneSlab => match state.slab_type() {
            Some(SlabType::Bottom) => out.push(RawBox::new([0, 0, 0], [16, 8, 16])),
            Some(SlabType::Top) => out.push(RawBox::new([0, 8, 0], [16, 16, 16])),
            _ => {}
        },
        BlockId::OakFence => {
            append_fence_bars(state.connect4().unwrap_or(Connect4::NONE), 24, out);
        }
        BlockId::OakFenceGate => {
            if state.open() == Some(false)
                && let Some(facing) = state.facing()
            {
                out.push(gate_span(facing, 24));
            }
        }
        BlockId::OakTrapdoor => append_trapdoor(state, out),
        BlockId::Ladder => {
            if let Some(facing) = state.facing() {
                out.push(wall_plate(facing, 3));
            }
        }
        BlockId::CobblestoneWall => append_wall(state, true, out),
        BlockId::GlassPane | BlockId::IronBars => {
            append_pane(state.connect4().unwrap_or(Connect4::NONE), out);
        }
        BlockId::WhiteCarpet => out.push(RawBox::new([0, 0, 0], [16, 1, 16])),
        BlockId::Chest => append_chest(state, out),
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => append_anvil(state, out),
        BlockId::DragonEgg => out.push(RawBox::new([1, 0, 1], [15, 16, 15])),
        BlockId::PointedDripstone => append_pointed_dripstone(state, out),
        _ => {}
    }
}

pub(super) fn append_outline_boxes(state: BlockState, out: &mut Vec<RawBox>) {
    match state.block() {
        BlockId::OakFence => {
            append_fence_bars(state.connect4().unwrap_or(Connect4::NONE), 16, out);
        }
        BlockId::OakFenceGate => {
            if let Some(facing) = state.facing() {
                let top = if state.in_wall() == Some(true) {
                    13
                } else {
                    16
                };
                out.push(gate_span(facing, top));
            }
        }
        BlockId::CobblestoneWall => append_wall(state, false, out),
        _ => append_collision_boxes(state, out),
    }
}

fn quadrant(dir: HorizontalFacing, right: bool, y0: u8, y1: u8) -> RawBox {
    let (x0, x1, z0, z1) = match (dir, right) {
        (HorizontalFacing::North, false) => (0, 8, 0, 8),
        (HorizontalFacing::North, true) => (8, 16, 0, 8),
        (HorizontalFacing::East, false) => (8, 16, 0, 8),
        (HorizontalFacing::East, true) => (8, 16, 8, 16),
        (HorizontalFacing::South, false) => (8, 16, 8, 16),
        (HorizontalFacing::South, true) => (0, 8, 8, 16),
        (HorizontalFacing::West, false) => (0, 8, 8, 16),
        (HorizontalFacing::West, true) => (0, 8, 0, 8),
    };
    RawBox::new([x0, y0, z0], [x1, y1, z1])
}

fn half_slab(dir: HorizontalFacing, y0: u8, y1: u8) -> RawBox {
    match dir {
        HorizontalFacing::North => RawBox::new([0, y0, 0], [16, y1, 8]),
        HorizontalFacing::South => RawBox::new([0, y0, 8], [16, y1, 16]),
        HorizontalFacing::West => RawBox::new([0, y0, 0], [8, y1, 16]),
        HorizontalFacing::East => RawBox::new([8, y0, 0], [16, y1, 16]),
    }
}

fn append_stairs(state: BlockState, out: &mut Vec<RawBox>) {
    let (Some(facing), Some(half), Some(shape)) =
        (state.facing(), state.vertical_half(), state.stair_shape())
    else {
        return;
    };
    let (slab_y0, slab_y1, step_y0, step_y1) = match half {
        VerticalHalf::Bottom => (0, 8, 8, 16),
        VerticalHalf::Top => (8, 16, 0, 8),
    };
    out.push(RawBox::new([0, slab_y0, 0], [16, slab_y1, 16]));
    match shape {
        StairShape::Straight => out.push(half_slab(facing, step_y0, step_y1)),
        StairShape::OuterLeft => out.push(quadrant(facing, false, step_y0, step_y1)),
        StairShape::OuterRight => out.push(quadrant(facing, true, step_y0, step_y1)),
        StairShape::InnerLeft => {
            out.push(half_slab(facing, step_y0, step_y1));
            out.push(quadrant(facing.opposite(), true, step_y0, step_y1));
        }
        StairShape::InnerRight => {
            out.push(half_slab(facing, step_y0, step_y1));
            out.push(quadrant(facing.opposite(), false, step_y0, step_y1));
        }
    }
}

fn append_fence_mesh(mask: Connect4, out: &mut Vec<RawBox>) {
    out.push(RawBox::new([6, 0, 6], [10, 16, 10]));
    for (bit, x0, x1, z0, z1) in [
        (Connect4::NORTH, 7, 9, 0, 6),
        (Connect4::SOUTH, 7, 9, 10, 16),
        (Connect4::WEST, 0, 6, 7, 9),
        (Connect4::EAST, 10, 16, 7, 9),
    ] {
        if mask.mask() & bit != 0 {
            out.push(RawBox::new([x0, 6, z0], [x1, 9, z1]));
            out.push(RawBox::new([x0, 12, z0], [x1, 15, z1]));
        }
    }
}

fn append_fence_bars(mask: Connect4, top: u8, out: &mut Vec<RawBox>) {
    out.push(RawBox::new([6, 0, 6], [10, top, 10]));
    for (bit, x0, x1, z0, z1) in [
        (Connect4::NORTH, 6, 10, 0, 6),
        (Connect4::SOUTH, 6, 10, 10, 16),
        (Connect4::WEST, 0, 6, 6, 10),
        (Connect4::EAST, 10, 16, 6, 10),
    ] {
        if mask.mask() & bit != 0 {
            out.push(RawBox::new([x0, 0, z0], [x1, top, z1]));
        }
    }
}

fn gate_span(facing: HorizontalFacing, top: u8) -> RawBox {
    match facing {
        HorizontalFacing::North | HorizontalFacing::South => RawBox::new([0, 0, 6], [16, top, 10]),
        HorizontalFacing::East | HorizontalFacing::West => RawBox::new([6, 0, 0], [10, top, 16]),
    }
}

fn append_fence_gate_mesh(state: BlockState, out: &mut Vec<RawBox>) {
    let (Some(facing), Some(open), Some(in_wall)) = (state.facing(), state.open(), state.in_wall())
    else {
        return;
    };
    let shift = if in_wall { 3u8 } else { 0u8 };
    let post_y0 = 5u8.saturating_sub(shift);
    let post_y1 = 16u8 - shift;
    let bar_y0 = 6u8.saturating_sub(shift);
    let bar_y1 = 15u8 - shift;
    match facing {
        HorizontalFacing::North | HorizontalFacing::South => {
            out.push(RawBox::new([0, post_y0, 7], [2, post_y1, 9]));
            out.push(RawBox::new([14, post_y0, 7], [16, post_y1, 9]));
            if !open {
                out.push(RawBox::new([2, bar_y0, 7], [14, bar_y1, 9]));
            } else if facing == HorizontalFacing::North {
                out.push(RawBox::new([0, bar_y0, 0], [2, bar_y1, 7]));
                out.push(RawBox::new([14, bar_y0, 0], [16, bar_y1, 7]));
            } else {
                out.push(RawBox::new([0, bar_y0, 9], [2, bar_y1, 16]));
                out.push(RawBox::new([14, bar_y0, 9], [16, bar_y1, 16]));
            }
        }
        HorizontalFacing::East | HorizontalFacing::West => {
            out.push(RawBox::new([7, post_y0, 0], [9, post_y1, 2]));
            out.push(RawBox::new([7, post_y0, 14], [9, post_y1, 16]));
            if !open {
                out.push(RawBox::new([7, bar_y0, 2], [9, bar_y1, 14]));
            } else if facing == HorizontalFacing::West {
                out.push(RawBox::new([0, bar_y0, 0], [7, bar_y1, 2]));
                out.push(RawBox::new([0, bar_y0, 14], [7, bar_y1, 16]));
            } else {
                out.push(RawBox::new([9, bar_y0, 0], [16, bar_y1, 2]));
                out.push(RawBox::new([9, bar_y0, 14], [16, bar_y1, 16]));
            }
        }
    }
}

fn wall_plate(facing: HorizontalFacing, thickness: u8) -> RawBox {
    match facing {
        HorizontalFacing::North => RawBox::new([0, 0, 16 - thickness], [16, 16, 16]),
        HorizontalFacing::South => RawBox::new([0, 0, 0], [16, 16, thickness]),
        HorizontalFacing::West => RawBox::new([16 - thickness, 0, 0], [16, 16, 16]),
        HorizontalFacing::East => RawBox::new([0, 0, 0], [thickness, 16, 16]),
    }
}

fn append_trapdoor(state: BlockState, out: &mut Vec<RawBox>) {
    let (Some(facing), Some(half), Some(open)) =
        (state.facing(), state.vertical_half(), state.open())
    else {
        return;
    };
    if open {
        out.push(wall_plate(facing, 3));
    } else if half == VerticalHalf::Bottom {
        out.push(RawBox::new([0, 0, 0], [16, 3, 16]));
    } else {
        out.push(RawBox::new([0, 13, 0], [16, 16, 16]));
    }
}

fn append_wall(state: BlockState, tall_collision: bool, out: &mut Vec<RawBox>) {
    let (Some(up), Some([n, e, s, w])) = (state.wall_up(), state.wall_sides()) else {
        return;
    };
    let all_none = matches!(
        (n, e, s, w),
        (
            WallSide::None,
            WallSide::None,
            WallSide::None,
            WallSide::None
        )
    );
    let show_post = up || all_none;
    if show_post {
        let top = if tall_collision { 24 } else { 16 };
        out.push(RawBox::new([4, 0, 4], [12, top, 12]));
    }
    let (lo_end, hi_start) = if show_post { (4, 12) } else { (8, 8) };
    for (side, x0, x1, z0, z1) in [
        (n, 5, 11, 0, lo_end),
        (s, 5, 11, hi_start, 16),
        (w, 0, lo_end, 5, 11),
        (e, hi_start, 16, 5, 11),
    ] {
        let top = match (side, tall_collision) {
            (WallSide::None, _) => continue,
            (_, true) => 24,
            (WallSide::Low, false) => 14,
            (WallSide::Tall, false) => 16,
        };
        out.push(RawBox::new([x0, 0, z0], [x1, top, z1]));
    }
}

fn append_pane(mask: Connect4, out: &mut Vec<RawBox>) {
    out.push(RawBox::new([7, 0, 7], [9, 16, 9]));
    for (bit, x0, x1, z0, z1) in [
        (Connect4::NORTH, 7, 9, 0, 7),
        (Connect4::SOUTH, 7, 9, 9, 16),
        (Connect4::WEST, 0, 7, 7, 9),
        (Connect4::EAST, 9, 16, 7, 9),
    ] {
        if mask.mask() & bit != 0 {
            out.push(RawBox::new([x0, 0, z0], [x1, 16, z1]));
        }
    }
}

fn append_chest(state: BlockState, out: &mut Vec<RawBox>) {
    let (Some(facing), Some(chest_type)) = (state.facing(), state.chest_type()) else {
        return;
    };
    let connected = match chest_type {
        ChestType::Single => None,
        ChestType::Left => Some(facing.clockwise()),
        ChestType::Right => Some(facing.counter_clockwise()),
    };
    let (mut min, mut max) = ([1u8, 0, 1], [15u8, 14, 15]);
    match connected {
        Some(HorizontalFacing::North) => min[2] = 0,
        Some(HorizontalFacing::South) => max[2] = 16,
        Some(HorizontalFacing::West) => min[0] = 0,
        Some(HorizontalFacing::East) => max[0] = 16,
        None => {}
    }
    out.push(RawBox::new(min, max));
}

fn append_anvil(state: BlockState, out: &mut Vec<RawBox>) {
    let Some(facing) = state.facing() else {
        return;
    };
    out.push(RawBox::new([2, 0, 2], [14, 4, 14]));
    match facing {
        HorizontalFacing::North | HorizontalFacing::South => {
            out.push(RawBox::new([4, 4, 3], [12, 5, 13]));
            out.push(RawBox::new([6, 5, 4], [10, 10, 12]));
            out.push(RawBox::new([3, 10, 0], [13, 16, 16]));
        }
        HorizontalFacing::East | HorizontalFacing::West => {
            out.push(RawBox::new([3, 4, 4], [13, 5, 12]));
            out.push(RawBox::new([4, 5, 6], [12, 10, 10]));
            out.push(RawBox::new([0, 10, 3], [16, 16, 13]));
        }
    }
}

fn append_dragon_egg_mesh(out: &mut Vec<RawBox>) {
    out.push(RawBox::new([2, 0, 2], [14, 4, 14]));
    out.push(RawBox::new([1, 4, 1], [15, 12, 15]));
    out.push(RawBox::new([3, 12, 3], [13, 16, 13]));
}

fn append_pointed_dripstone(state: BlockState, out: &mut Vec<RawBox>) {
    let (Some(direction), Some(thickness)) =
        (state.vertical_direction(), state.dripstone_thickness())
    else {
        return;
    };
    let bounds = match thickness {
        DripstoneThickness::Tip => match direction {
            VerticalDirection::Up => RawBox::new([5, 0, 5], [11, 11, 11]),
            VerticalDirection::Down => RawBox::new([5, 5, 5], [11, 16, 11]),
        },
        DripstoneThickness::TipMerge => RawBox::new([5, 0, 5], [11, 16, 11]),
        DripstoneThickness::Frustum => RawBox::new([4, 0, 4], [12, 16, 12]),
        DripstoneThickness::Middle => RawBox::new([3, 0, 3], [13, 16, 13]),
        DripstoneThickness::Base => RawBox::new([2, 0, 2], [14, 16, 14]),
    };
    out.push(bounds);
}
