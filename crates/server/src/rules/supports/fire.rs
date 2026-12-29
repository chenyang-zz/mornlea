use domain::blocks::{AIR, STONE};
use domain::mining::is_fire;
use domain::{BlockPos, Dimension};
use world::SupportFace;

use super::{SupportSweep, offset};

impl SupportSweep<'_, '_> {
    fn settle_fire_cell(&mut self, dim: Dimension, pos: BlockPos) {
        let should_clear = {
            let view = self.ctx.read();
            let Some(block) = view.block(dim, pos) else {
                return;
            };
            if !is_fire(block) {
                return;
            }
            let sample = |dx, dy, dz| {
                offset(pos, dx, dy, dz).map_or(AIR, |n| view.block(dim, n).unwrap_or(STONE))
            };
            let below = sample(0, -1, 0);
            let mut neighbors = [AIR; 6];
            for (slot, face) in neighbors.iter_mut().zip(SupportFace::ALL) {
                let (dx, dy, dz) = face.offset();
                *slot = sample(dx, dy, dz);
            }
            !world::supports_fire(below, neighbors)
        };
        if should_clear
            && let Some(obs) = self.ctx.read().observation(dim, pos)
            && self.write_block(obs, AIR, None)
        {
            self.enqueue(dim, pos);
        }
    }

    pub(super) fn settle_fire_cell_and_neighbors(&mut self, dim: Dimension, pos: BlockPos) {
        self.settle_fire_cell(dim, pos);
        for face in SupportFace::ALL {
            let (dx, dy, dz) = face.offset();
            if let Some(neighbor_pos) = offset(pos, dx, dy, dz) {
                self.settle_fire_cell(dim, neighbor_pos);
            }
        }
    }
}
