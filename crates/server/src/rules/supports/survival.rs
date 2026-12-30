use domain::blocks::{AIR, BlockId, BlockState, WATER_SOURCE, block_id, state_of};
use domain::items::{ITEM_LANTERN, ITEM_OAK_SIGN, ITEM_SOUL_LANTERN};
use domain::{BlockPos, Dimension};

use super::{HORIZONTAL_OFFSETS, SupportSweep, offset, single_stack};

fn cleared_replacement(block: u16) -> u16 {
    if state_of(block).is_some_and(BlockState::is_waterlogged) {
        WATER_SOURCE
    } else {
        AIR
    }
}

impl SupportSweep<'_, '_> {
    fn settle_lantern_cell(&mut self, dim: Dimension, cell_pos: BlockPos) {
        let Some(block) = self.ctx.read().block(dim, cell_pos) else {
            return;
        };
        let Some(att) = world::lantern_attachment(block) else {
            return;
        };
        let drop_item = match block_id(block) {
            Some(BlockId::Lantern) => ITEM_LANTERN,
            Some(BlockId::SoulLantern) => ITEM_SOUL_LANTERN,
            _ => return,
        };
        let (dx, dy, dz) = att.support_offset;
        let support_block = match offset(cell_pos, dx, dy, dz) {
            Some(support_pos) => match self.ctx.read().block(dim, support_pos) {
                Some(block) => block,
                None => return,
            },
            None => AIR,
        };
        if !world::is_face_sturdy(support_block, att.required_support_face, att.support_type)
            && let Some(obs) = self.ctx.read().observation(dim, cell_pos)
            && self.write_block(
                obs,
                cleared_replacement(obs.block),
                Some(single_stack(drop_item)),
            )
        {
            self.enqueue(dim, cell_pos);
        }
    }

    fn settle_standing_sign_cell(&mut self, dim: Dimension, cell_pos: BlockPos) {
        let Some(block) = self.ctx.read().block(dim, cell_pos) else {
            return;
        };
        if block_id(block) != Some(BlockId::OakSign) {
            return;
        }
        let below_block = match offset(cell_pos, 0, -1, 0) {
            Some(below_pos) => match self.ctx.read().block(dim, below_pos) {
                Some(block) => block,
                None => return,
            },
            None => AIR,
        };
        if !world::supports_standing_sign(below_block)
            && let Some(obs) = self.ctx.read().observation(dim, cell_pos)
            && self.write_block(
                obs,
                cleared_replacement(obs.block),
                Some(single_stack(ITEM_OAK_SIGN)),
            )
        {
            self.enqueue(dim, cell_pos);
        }
    }

    fn settle_wall_sign_cell(&mut self, dim: Dimension, cell_pos: BlockPos) {
        let Some(block) = self.ctx.read().block(dim, cell_pos) else {
            return;
        };
        let Some(att) = world::wall_sign_attachment(block) else {
            return;
        };
        let (dx, dy, dz) = att.support_offset;
        let support_block = match offset(cell_pos, dx, dy, dz) {
            Some(support_pos) => match self.ctx.read().block(dim, support_pos) {
                Some(block) => block,
                None => return,
            },
            None => AIR,
        };
        if !world::supports_wall_sign(support_block)
            && let Some(obs) = self.ctx.read().observation(dim, cell_pos)
            && self.write_block(
                obs,
                cleared_replacement(obs.block),
                Some(single_stack(ITEM_OAK_SIGN)),
            )
        {
            self.enqueue(dim, cell_pos);
        }
    }

    pub(super) fn settle_survival_cell_and_neighbors(
        &mut self,
        dim: Dimension,
        pos: BlockPos,
        cur_block: u16,
    ) {
        self.settle_lantern_cell(dim, pos);
        self.settle_standing_sign_cell(dim, pos);
        self.settle_wall_sign_cell(dim, pos);
        if let Some(above_pos) = offset(pos, 0, 1, 0) {
            self.settle_lantern_cell(dim, above_pos);
            if self.ctx.read().block(dim, above_pos).and_then(block_id) == Some(BlockId::OakSign)
                && !world::supports_standing_sign(cur_block)
                && let Some(above_obs) = self.ctx.read().observation(dim, above_pos)
                && self.write_block(
                    above_obs,
                    cleared_replacement(above_obs.block),
                    Some(single_stack(ITEM_OAK_SIGN)),
                )
            {
                self.enqueue(dim, above_pos);
            }
        }
        if let Some(below_pos) = offset(pos, 0, -1, 0) {
            self.settle_lantern_cell(dim, below_pos);
        }
        for (dx, dz) in HORIZONTAL_OFFSETS {
            let Some(neighbor_pos) = offset(pos, dx, 0, dz) else {
                continue;
            };
            let Some(neighbor_block) = self.ctx.read().block(dim, neighbor_pos) else {
                continue;
            };
            if let Some(att) = world::wall_sign_attachment(neighbor_block)
                && offset(
                    neighbor_pos,
                    att.support_offset.0,
                    att.support_offset.1,
                    att.support_offset.2,
                ) == Some(pos)
                && !world::supports_wall_sign(cur_block)
                && let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
                && self.write_block(
                    neighbor_obs,
                    cleared_replacement(neighbor_obs.block),
                    Some(single_stack(ITEM_OAK_SIGN)),
                )
            {
                self.enqueue(dim, neighbor_pos);
            }
        }
    }
}
