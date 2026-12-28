//! Neighbor connection updates and support pops for architectural blocks.

use domain::blocks::{AIR, BlockId, BlockState, HorizontalFacing, state_of};
use domain::items::{ITEM_LADDER, ITEM_WHITE_CARPET};
use domain::{BlockPos, Dimension};

use super::{HORIZONTAL_OFFSETS, SupportSweep, offset, single_stack};

impl SupportSweep<'_, '_> {
    fn sample_horiz(&self, dim: Dimension, pos: BlockPos, dir: HorizontalFacing) -> u16 {
        let (dx, dz) = dir.offset();
        offset(pos, dx, 0, dz)
            .and_then(|nb| self.ctx.read().block(dim, nb))
            .unwrap_or(AIR)
    }

    fn recompute_arch_state(&self, dim: Dimension, pos: BlockPos, block: u16) -> Option<u16> {
        let state = state_of(block)?;
        let id = state.block();
        let next = match id {
            BlockId::OakStairs | BlockId::CobblestoneStairs => {
                let facing = state.facing()?;
                let half = state.vertical_half()?;
                let shape = world::compute_stair_shape(facing, half, |dir| {
                    self.sample_horiz(dim, pos, dir)
                });
                BlockState::stairs(id, facing, half, shape)?.id()
            }
            BlockId::OakFence => {
                let mask = world::compute_fence_connections(|dir| self.sample_horiz(dim, pos, dir));
                BlockState::fence(mask).id()
            }
            BlockId::OakFenceGate => {
                let facing = state.facing()?;
                let open = state.open()?;
                let in_wall = world::compute_fence_gate_in_wall(facing, |dir| {
                    self.sample_horiz(dim, pos, dir)
                });
                BlockState::fence_gate(facing, open, in_wall).id()
            }
            BlockId::CobblestoneWall => {
                let above = offset(pos, 0, 1, 0)
                    .and_then(|p| self.ctx.read().block(dim, p))
                    .unwrap_or(AIR);
                let (up, [n, e, s, w]) =
                    world::compute_wall_state(|dir| self.sample_horiz(dim, pos, dir), above);
                BlockState::wall(up, n, e, s, w).id()
            }
            BlockId::GlassPane => {
                let mask = world::compute_pane_connections(|dir| self.sample_horiz(dim, pos, dir));
                BlockState::glass_pane(mask).id()
            }
            BlockId::IronBars => {
                let mask = world::compute_pane_connections(|dir| self.sample_horiz(dim, pos, dir));
                BlockState::iron_bars(mask).id()
            }
            _ => return None,
        };
        (next != block).then_some(next)
    }

    fn settle_arch_cell(&mut self, dim: Dimension, pos: BlockPos) {
        let Some(block) = self.ctx.read().block(dim, pos) else {
            return;
        };
        if let Some(next_id) = self.recompute_arch_state(dim, pos, block)
            && let Some(obs) = self.ctx.read().observation(dim, pos)
            && self.write_block(obs, next_id, None)
        {
            self.enqueue(dim, pos);
        }
    }

    pub(super) fn settle_arch_neighbors(&mut self, dim: Dimension, pos: BlockPos, cur_block: u16) {
        // Recompute self in case an earlier edit modified an adjacent block before this ran.
        self.settle_arch_cell(dim, pos);

        // Changing a block above a wall affects WallSide Tall/Low and post raising.
        if let Some(below_pos) = offset(pos, 0, -1, 0)
            && let Some(below_block) = self.ctx.read().block(dim, below_pos)
            && state_of(below_block).is_some_and(|st| st.block() == BlockId::CobblestoneWall)
        {
            self.settle_arch_cell(dim, below_pos);
        }

        // Carpet breaks when the block directly beneath becomes air.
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
                    && self.write_block(neighbor_obs, AIR, Some(single_stack(ITEM_LADDER)))
                {
                    self.enqueue(dim, neighbor_pos);
                }
            } else {
                self.settle_arch_cell(dim, neighbor_pos);
            }
        }
    }
}
