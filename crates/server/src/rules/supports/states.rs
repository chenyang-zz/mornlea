use domain::BlockPos;
use domain::Dimension;
use domain::blocks::{
    AIR, BedPart, BlockId, BlockState, ChestType, DoorHalf, DyeColor, PlantHalf, state_of,
};
use domain::items::ITEM_SUGAR_CANE;
use domain::mining::is_sugar_cane;
use world::SupportFace;

use crate::core::mutation::{chest_connected_direction, probe_leaf_distance};

use super::{HORIZONTAL_OFFSETS, SupportSweep, offset, single_stack};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SugarCaneWaterState {
    Hydrated,
    UnloadedNeighbor,
    Dry,
}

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

pub(super) const fn is_double_plant_lower(block: u16) -> Option<BlockId> {
    let Some(state) = state_of(block) else {
        return None;
    };
    if state.block().is_double_plant() && matches!(state.plant_half(), Some(PlantHalf::Lower)) {
        Some(state.block())
    } else {
        None
    }
}

pub(super) const fn is_double_plant_upper(block: u16) -> Option<BlockId> {
    let Some(state) = state_of(block) else {
        return None;
    };
    if state.block().is_double_plant() && matches!(state.plant_half(), Some(PlantHalf::Upper)) {
        Some(state.block())
    } else {
        None
    }
}

pub(super) fn bed_counterpart(pos: BlockPos, block: u16) -> Option<(BlockPos, u16)> {
    let state = state_of(block)?;
    let color = DyeColor::from_bed_block(state.block())?;
    let facing = state.facing()?;
    let (dx, dz) = facing.offset();
    match state.bed_part()? {
        BedPart::Foot => Some((
            offset(pos, dx, 0, dz)?,
            BlockState::bed_of(color, BedPart::Head, facing).id(),
        )),
        BedPart::Head => Some((
            offset(pos, -dx, 0, -dz)?,
            BlockState::bed_of(color, BedPart::Foot, facing).id(),
        )),
    }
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
        let single_id = BlockState::chest(facing, ChestType::Single)
            .with_waterlogged(state.is_waterlogged())
            .expect("waterloggable chest")
            .id();
        if let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
            && self.write_block(neighbor_obs, single_id, None)
        {
            self.enqueue(dim, neighbor_pos);
        }
    }

    pub(super) fn observe_sugar_cane_water(
        &self,
        dim: Dimension,
        base_pos: BlockPos,
    ) -> SugarCaneWaterState {
        let view = self.ctx.read();
        let mut saw_unloaded = false;
        for (dx, dz) in HORIZONTAL_OFFSETS {
            let Some(adj) = offset(base_pos, dx, 0, dz) else {
                continue;
            };
            match view.block(dim, adj) {
                Some(block) if world::is_water(block) => return SugarCaneWaterState::Hydrated,
                None => saw_unloaded = true,
                Some(_) => {}
            }
        }
        if saw_unloaded {
            SugarCaneWaterState::UnloadedNeighbor
        } else {
            SugarCaneWaterState::Dry
        }
    }

    pub(super) fn settle_sugar_cane_water_loss(
        &mut self,
        dim: Dimension,
        cur_block: u16,
        neighbor_pos: BlockPos,
        neighbor_block: u16,
    ) {
        if world::is_water(cur_block) || is_sugar_cane(neighbor_block) {
            return;
        }
        let Some(cane_pos) = offset(neighbor_pos, 0, 1, 0) else {
            return;
        };
        if !self
            .ctx
            .read()
            .block(dim, cane_pos)
            .is_some_and(is_sugar_cane)
        {
            return;
        }
        if !matches!(
            self.observe_sugar_cane_water(dim, neighbor_pos),
            SugarCaneWaterState::Dry
        ) {
            return;
        }
        if let Some(cane_obs) = self.ctx.read().observation(dim, cane_pos)
            && self.write_block(cane_obs, AIR, Some(single_stack(ITEM_SUGAR_CANE)))
        {
            self.enqueue(dim, cane_pos);
        }
    }

    pub(super) fn settle_leaf(&mut self, dim: Dimension, pos: BlockPos) {
        let Some(block) = self.ctx.read().block(dim, pos) else {
            return;
        };
        let Some(state) = state_of(block) else {
            return;
        };
        if !state.block().is_leaves() {
            return;
        }
        let (Some(cur_dist), Some(_)) = (state.leaf_distance(), state.persistent()) else {
            return;
        };
        let probe = {
            let view = self.ctx.read();
            probe_leaf_distance(&view, dim, pos)
        };
        if let Some(missing) = probe.missing_chunk {
            self.pending.defer_leaf(missing, pos);
            return;
        }
        if probe.distance == cur_dist {
            return;
        }
        let next_id = state
            .with_leaf_distance(probe.distance)
            .expect("valid leaf distance")
            .id();
        if let Some(obs) = self.ctx.read().observation(dim, pos)
            && self.write_block(obs, next_id, None)
        {
            self.enqueue(dim, pos);
        }
    }

    pub(super) fn settle_leaves_neighbors(&mut self, dim: Dimension, pos: BlockPos) {
        for face in SupportFace::ALL {
            let (dx, dy, dz) = face.offset();
            let Some(neighbor_pos) = offset(pos, dx, dy, dz) else {
                continue;
            };
            self.settle_leaf(dim, neighbor_pos);
        }
    }
}
