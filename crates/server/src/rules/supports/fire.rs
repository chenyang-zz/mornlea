use domain::blocks::{AIR, BlockId, SOUL_FIRE, STONE, block_id};
use domain::{BlockPos, Dimension};
use world::SupportFace;

use super::{SupportSweep, offset};

impl SupportSweep<'_, '_> {
    fn settle_fire_cell(&mut self, dim: Dimension, pos: BlockPos) {
        let replacement = {
            let view = self.ctx.read();
            let Some(block) = view.block(dim, pos) else {
                return;
            };
            let Some(id) = block_id(block) else {
                return;
            };
            if !matches!(id, BlockId::Fire | BlockId::SoulFire) {
                return;
            }
            let sample = |dx, dy, dz| {
                offset(pos, dx, dy, dz).map_or(AIR, |n| view.block(dim, n).unwrap_or(STONE))
            };
            let below = sample(0, -1, 0);
            match id {
                BlockId::SoulFire => (!world::supports_soul_fire(below)).then_some(AIR),
                BlockId::Fire => {
                    if world::is_soul_fire_base(below) {
                        Some(SOUL_FIRE)
                    } else {
                        let mut neighbors = [AIR; 6];
                        for (slot, face) in neighbors.iter_mut().zip(SupportFace::ALL) {
                            let (dx, dy, dz) = face.offset();
                            *slot = sample(dx, dy, dz);
                        }
                        (!world::supports_fire(below, neighbors)).then_some(AIR)
                    }
                }
                _ => unreachable!(),
            }
        };
        if let Some(next) = replacement
            && let Some(obs) = self.ctx.read().observation(dim, pos)
            && self.write_block(obs, next, None)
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
