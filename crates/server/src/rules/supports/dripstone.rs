use domain::blocks::{AIR, BlockId, DripstoneThickness, VerticalDirection, state_of};
use domain::{BlockPos, Dimension};

use super::{SupportSweep, offset};

impl SupportSweep<'_, '_> {
    fn settle_dripstone_cell(&mut self, dim: Dimension, pos: BlockPos) {
        let next_id = {
            let view = self.ctx.read();
            let Some(block) = view.block(dim, pos) else {
                return;
            };
            let Some(state) = state_of(block) else {
                return;
            };
            if state.block() != BlockId::PointedDripstone {
                return;
            }
            let dir = state.vertical_direction().expect("dripstone direction");
            let cur_thickness = state.dripstone_thickness().expect("dripstone thickness");
            let (front_dy, behind_dy) = match dir {
                VerticalDirection::Up => (1, -1),
                VerticalDirection::Down => (-1, 1),
            };
            let behind = offset(pos, 0, behind_dy, 0)
                .and_then(|p| view.block(dim, p))
                .unwrap_or(AIR);
            if !world::pointed_dripstone_can_survive(dir, behind) {
                return;
            }
            let front = offset(pos, 0, front_dy, 0)
                .and_then(|p| view.block(dim, p))
                .unwrap_or(AIR);
            let merge_allowed = cur_thickness == DripstoneThickness::TipMerge;
            let next_thickness =
                world::pointed_dripstone_thickness(dir, front, behind, merge_allowed);
            if next_thickness == cur_thickness {
                return;
            }
            state
                .with_dripstone_thickness(next_thickness)
                .expect("dripstone thickness")
                .id()
        };
        if let Some(obs) = self.ctx.read().observation(dim, pos)
            && self.write_block(obs, next_id, None)
        {
            self.enqueue(dim, pos);
        }
    }

    pub(super) fn settle_dripstone_cell_and_neighbors(&mut self, dim: Dimension, pos: BlockPos) {
        self.settle_dripstone_cell(dim, pos);
        if let Some(above) = offset(pos, 0, 1, 0) {
            self.settle_dripstone_cell(dim, above);
        }
        if let Some(below) = offset(pos, 0, -1, 0) {
            self.settle_dripstone_cell(dim, below);
        }
    }
}
