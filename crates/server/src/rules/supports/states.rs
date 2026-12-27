use domain::BlockPos;
use domain::Dimension;
use domain::blocks::{BedPart, BlockId, BlockState, ChestType, DoorHalf, state_of};
use world::SupportFace;

use crate::core::mutation::{chest_connected_direction, compute_leaf_distance};
use crate::core::state::AuthorityReadView;

use super::{SupportSweep, offset};

pub(super) const fn is_door_lower(block: u16) -> bool {
    match state_of(block) {
        Some(state) => matches!(state.door_half(), Some(DoorHalf::Lower)),
        None => false,
    }
}

pub(super) const fn is_door_upper(block: u16) -> bool {
    match state_of(block) {
        Some(state) => matches!(state.door_half(), Some(DoorHalf::Upper)),
        None => false,
    }
}

pub(super) fn bed_counterpart(pos: BlockPos, block: u16) -> Option<(BlockPos, u16)> {
    let state = state_of(block)?;
    if state.block() != BlockId::Bed {
        return None;
    }
    let facing = state.facing()?;
    let (dx, dz) = facing.offset();
    match state.bed_part()? {
        BedPart::Foot => Some((
            offset(pos, dx, 0, dz)?,
            BlockState::bed(BedPart::Head, facing).id(),
        )),
        BedPart::Head => Some((
            offset(pos, -dx, 0, -dz)?,
            BlockState::bed(BedPart::Foot, facing).id(),
        )),
    }
}

fn has_unloaded_cardinal_neighbor(
    view: &AuthorityReadView<'_>,
    dim: Dimension,
    pos: BlockPos,
) -> bool {
    for face in SupportFace::ALL {
        let (dx, dy, dz) = face.offset();
        let Some(neighbor) = offset(pos, dx, dy, dz) else {
            continue;
        };
        if view.block(dim, neighbor).is_none() {
            return true;
        }
    }
    false
}

impl SupportSweep<'_, '_> {
    pub(super) fn settle_chest_unpair(
        &mut self,
        dim: Dimension,
        pos: BlockPos,
        cur_block: u16,
        neighbor_pos: BlockPos,
        neighbor_block: u16,
    ) {
        let Some(state) = state_of(neighbor_block) else {
            return;
        };
        if state.block() != BlockId::Chest {
            return;
        }
        let (Some(facing), Some(chest_type)) = (state.facing(), state.chest_type()) else {
            return;
        };
        let Some(partner_dir) = chest_connected_direction(facing, chest_type) else {
            return;
        };
        let (pdx, pdz) = partner_dir.offset();
        if offset(neighbor_pos, pdx, 0, pdz) != Some(pos) {
            return;
        }
        let still_paired = state_of(cur_block).is_some_and(|cur| {
            cur.block() == BlockId::Chest
                && cur.facing() == Some(facing)
                && cur.chest_type() == Some(chest_type.opposite())
        });
        if still_paired {
            return;
        }
        let single_id = BlockState::chest(facing, ChestType::Single).id();
        if let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
            && self.write_block(neighbor_obs, single_id, None)
        {
            self.enqueue(dim, neighbor_pos);
        }
    }

    pub(super) fn settle_leaves_neighbors(&mut self, dim: Dimension, pos: BlockPos) {
        for face in SupportFace::ALL {
            let (dx, dy, dz) = face.offset();
            let Some(neighbor_pos) = offset(pos, dx, dy, dz) else {
                continue;
            };
            let Some(neighbor_block) = self.ctx.read().block(dim, neighbor_pos) else {
                continue;
            };
            let Some(state) = state_of(neighbor_block) else {
                continue;
            };
            if state.block() != BlockId::Leaves {
                continue;
            }
            let (Some(cur_dist), Some(persistent)) = (state.leaf_distance(), state.persistent())
            else {
                continue;
            };
            let view = self.ctx.read();
            if has_unloaded_cardinal_neighbor(&view, dim, neighbor_pos) {
                continue;
            }
            let next_dist = compute_leaf_distance(&view, dim, neighbor_pos);
            if next_dist == cur_dist {
                continue;
            }
            let next_id = BlockState::leaves(next_dist, persistent)
                .expect("valid leaf distance")
                .id();
            if let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
                && self.write_block(neighbor_obs, next_id, None)
            {
                self.enqueue(dim, neighbor_pos);
            }
        }
    }
}
