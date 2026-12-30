use domain::blocks::{AIR, BlockId, BlockState, WATER_SOURCE, state_of};
use domain::items::{ITEM_LADDER, ITEM_WHITE_CARPET};
use domain::{BlockPos, Dimension};

use super::{HORIZONTAL_OFFSETS, SupportSweep, offset, single_stack};

impl SupportSweep<'_, '_> {
    fn settle_arch_cell(&mut self, dim: Dimension, pos: BlockPos) {
        let next_id = {
            let view = self.ctx.read();
            let Some(block) = view.block(dim, pos) else {
                return;
            };
            crate::core::mutation::recompute_arch_state(&view, dim, pos, block)
        };
        if let Some(next_id) = next_id
            && let Some(obs) = self.ctx.read().observation(dim, pos)
            && self.write_block(obs, next_id, None)
        {
            self.enqueue(dim, pos);
        }
    }

    pub(super) fn settle_arch_cell_and_neighbors(
        &mut self,
        dim: Dimension,
        pos: BlockPos,
        cur_block: u16,
    ) {
        self.settle_arch_cell(dim, pos);

        if let Some(below_pos) = offset(pos, 0, -1, 0)
            && let Some(below_block) = self.ctx.read().block(dim, below_pos)
            && state_of(below_block).is_some_and(|st| st.block() == BlockId::CobblestoneWall)
        {
            self.settle_arch_cell(dim, below_pos);
        }

        if let Some(above_pos) = offset(pos, 0, 1, 0)
            && let Some(above_block) = self.ctx.read().block(dim, above_pos)
            && state_of(above_block).is_some_and(|st| st.block() == BlockId::WhiteCarpet)
            && !world::supports_carpet(cur_block)
            && let Some(above_obs) = self.ctx.read().observation(dim, above_pos)
            && self.write_block(above_obs, AIR, Some(single_stack(ITEM_WHITE_CARPET)))
        {
            self.enqueue(dim, above_pos);
        }

        for (dx, dz) in HORIZONTAL_OFFSETS {
            let Some(neighbor_pos) = offset(pos, dx, 0, dz) else {
                continue;
            };
            let Some(neighbor_block) = self.ctx.read().block(dim, neighbor_pos) else {
                continue;
            };
            if let Some(att) = world::ladder_attachment(neighbor_block) {
                let (adx, ady, adz) = att.support_offset;
                if offset(neighbor_pos, adx, ady, adz) == Some(pos)
                    && !world::is_face_sturdy(
                        cur_block,
                        att.required_support_face,
                        att.support_type,
                    )
                    && let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
                    && self.write_block(
                        neighbor_obs,
                        if state_of(neighbor_obs.block).is_some_and(BlockState::is_waterlogged) {
                            WATER_SOURCE
                        } else {
                            AIR
                        },
                        Some(single_stack(ITEM_LADDER)),
                    )
                {
                    self.enqueue(dim, neighbor_pos);
                }
            } else {
                self.settle_arch_cell(dim, neighbor_pos);
            }
        }
    }
}
