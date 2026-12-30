use domain::blocks::{BlockId, BlockState, HorizontalFacing};

use super::geometry::RawBox;

pub(super) fn append_mesh_boxes(state: BlockState, out: &mut Vec<RawBox>) {
    match state.block() {
        BlockId::Lantern | BlockId::SoulLantern => append_lantern(state, true, out),
        BlockId::Campfire | BlockId::SoulCampfire => out.push(RawBox::new([0, 0, 0], [16, 7, 16])),
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => {
            append_anvil(state, out);
        }
        BlockId::EnchantingTable => out.push(RawBox::new([0, 0, 0], [16, 12, 16])),
        BlockId::Composter => append_composter(state, out),
        BlockId::OakSign => append_standing_sign_mesh(state, out),
        BlockId::OakWallSign => append_wall_sign(state, out),
        _ => {}
    }
}

pub(super) fn append_collision_boxes(state: BlockState, out: &mut Vec<RawBox>) {
    match state.block() {
        BlockId::Lantern | BlockId::SoulLantern => append_lantern(state, false, out),
        BlockId::Campfire | BlockId::SoulCampfire => out.push(RawBox::new([0, 0, 0], [16, 7, 16])),
        BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil => {
            append_anvil(state, out);
        }
        BlockId::EnchantingTable => out.push(RawBox::new([0, 0, 0], [16, 12, 16])),
        BlockId::Composter => append_composter(state, out),
        BlockId::OakSign | BlockId::OakWallSign => {}
        _ => {}
    }
}

pub(super) fn append_outline_boxes(state: BlockState, out: &mut Vec<RawBox>) {
    match state.block() {
        BlockId::Composter => out.push(RawBox::new([0, 0, 0], [16, 16, 16])),
        BlockId::OakSign => out.push(RawBox::new([4, 0, 4], [12, 16, 12])),
        BlockId::OakWallSign => append_wall_sign(state, out),
        _ => append_collision_boxes(state, out),
    }
}

fn append_lantern(state: BlockState, include_chain: bool, out: &mut Vec<RawBox>) {
    if state.hanging() == Some(true) {
        out.push(RawBox::new([5, 1, 5], [11, 8, 11]));
        out.push(RawBox::new([6, 8, 6], [10, 10, 10]));
        if include_chain {
            out.push(RawBox::new([7, 10, 7], [9, 16, 9]));
        }
    } else {
        out.push(RawBox::new([5, 0, 5], [11, 7, 11]));
        out.push(RawBox::new([6, 7, 6], [10, 9, 10]));
    }
}

fn append_anvil(state: BlockState, out: &mut Vec<RawBox>) {
    let Some(facing) = state.facing() else {
        return;
    };
    out.push(RawBox::new([2, 0, 2], [14, 4, 14]));
    match facing {
        HorizontalFacing::North | HorizontalFacing::South => {
            out.push(RawBox::new([3, 4, 4], [13, 5, 12]));
            out.push(RawBox::new([4, 5, 6], [12, 10, 10]));
            out.push(RawBox::new([0, 10, 3], [16, 16, 13]));
        }
        HorizontalFacing::East | HorizontalFacing::West => {
            out.push(RawBox::new([4, 4, 3], [12, 5, 13]));
            out.push(RawBox::new([6, 5, 4], [10, 10, 12]));
            out.push(RawBox::new([3, 10, 0], [13, 16, 16]));
        }
    }
}

fn append_composter(state: BlockState, out: &mut Vec<RawBox>) {
    out.push(RawBox::new([0, 0, 0], [2, 16, 16]));
    out.push(RawBox::new([14, 0, 0], [16, 16, 16]));
    out.push(RawBox::new([2, 0, 0], [14, 16, 2]));
    out.push(RawBox::new([2, 0, 14], [14, 16, 16]));
    out.push(RawBox::new([2, 0, 2], [14, 2, 14]));
    let level = state.composter_level().unwrap_or(0);
    if level >= 1 {
        let top = (1 + 2 * level).min(15);
        out.push(RawBox::new([2, 2, 2], [14, top, 14]));
    }
}

fn append_standing_sign_mesh(state: BlockState, out: &mut Vec<RawBox>) {
    let rot = state.sign_rotation().unwrap_or(0);
    out.push(RawBox::new([7, 0, 7], [9, 9, 9]));
    if matches!(rot, 0 | 1 | 2 | 7 | 8 | 9 | 14 | 15) {
        out.push(RawBox::new([1, 9, 7], [15, 16, 9]));
    } else {
        out.push(RawBox::new([7, 9, 1], [9, 16, 15]));
    }
}

fn append_wall_sign(state: BlockState, out: &mut Vec<RawBox>) {
    let Some(facing) = state.facing() else {
        return;
    };
    let box_ = match facing {
        HorizontalFacing::North => RawBox::new([0, 4, 14], [16, 12, 16]),
        HorizontalFacing::South => RawBox::new([0, 4, 0], [16, 12, 2]),
        HorizontalFacing::West => RawBox::new([14, 4, 0], [16, 12, 16]),
        HorizontalFacing::East => RawBox::new([0, 4, 0], [2, 12, 16]),
    };
    out.push(box_);
}
