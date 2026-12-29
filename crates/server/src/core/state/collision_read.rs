use std::convert::Infallible;

use engine::native::contracts::collision::{CellBoxes, CollisionWorld};
use engine::native::contracts::physics::{FluidCellInfo, MovementWorld};

use super::*;

const WORLD_HEIGHT: std::ops::Range<i32> = -64..320;

#[derive(Clone, Copy)]
struct CachedChunk<'a> {
    key: ChunkKey,
    available: bool,
    ready: Option<&'a ReadyChunk>,
    staged: Option<&'a BTreeMap<(ChunkKey, BlockPos), BlockObservation>>,
}

pub(crate) struct AuthorityCollisionReader<'a> {
    view: &'a AuthorityReadView<'a>,
    dimension: Dimension,
    cached: Option<CachedChunk<'a>>,
}

impl<'a> AuthorityCollisionReader<'a> {
    pub(crate) fn new(view: &'a AuthorityReadView<'a>, dimension: Dimension) -> Self {
        Self {
            view,
            dimension,
            cached: None,
        }
    }

    fn chunk(&mut self, pos: ChunkPos) -> CachedChunk<'a> {
        if let Some(cached) = self.cached
            && cached.key.pos == pos
        {
            return cached;
        }
        let key = ChunkKey {
            dimension: self.dimension,
            pos,
        };
        let available = self.view.available(key);
        let (ready, staged) = if available {
            let ready = self.view.ready.get(&key);
            let staged = if self.view.blocks.is_empty() {
                None
            } else {
                self.view.blocks.chunk(key)
            };
            (ready, staged)
        } else {
            (None, None)
        };
        let cached = CachedChunk {
            key,
            available,
            ready,
            staged,
        };
        self.cached = Some(cached);
        cached
    }

    fn live_block(&mut self, pos: [i32; 3]) -> Option<u16> {
        if !WORLD_HEIGHT.contains(&pos[1]) {
            if self.view.acquisition.is_some() {
                return Some(0);
            }
            if let Some(trace) = self.view.observation_trace {
                let block_pos = BlockPos::new(pos[0], pos[1], pos[2]);
                let _ = trace.borrow_mut().record(self.dimension, block_pos, None);
            }
            return None;
        }
        let block_pos = BlockPos::new(pos[0], pos[1], pos[2]);
        let cached = self.chunk(ChunkPos::new(pos[0] >> 4, pos[2] >> 4));
        let observed = if !cached.available {
            None
        } else if let Some(staged) = cached.staged
            && let Some(observed) = staged.get(&(cached.key, block_pos))
        {
            Some(*observed)
        } else {
            cached.ready.and_then(|chunk| {
                chunk.block(block_pos).map(|block| BlockObservation {
                    key: cached.key,
                    generation: chunk.generation,
                    revision: chunk.revision,
                    pos: block_pos,
                    block,
                })
            })
        };
        if let Some(trace) = self.view.observation_trace
            && !trace
                .borrow_mut()
                .record(self.dimension, block_pos, observed)
        {
            return None;
        }
        observed.map(|entry| entry.block)
    }
}

impl CollisionWorld for AuthorityCollisionReader<'_> {
    type Error = Infallible;

    fn cell(&mut self, pos: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error> {
        let Some(block) = self.live_block(pos) else {
            return Ok(CellBoxes::Unloaded);
        };
        Ok(world::block_collision_boxes(block))
    }

    fn section_is_empty(&mut self, chunk: [i32; 2], section_y: i32) -> bool {
        if self.view.observation_trace.is_some() {
            return false;
        }
        let Some(sy) = section_y.checked_add(4).filter(|s| (0..24).contains(s)) else {
            return self.view.acquisition.is_some();
        };
        let cached = self.chunk(ChunkPos::new(chunk[0], chunk[1]));
        cached.available
            && cached.staged.is_none()
            && cached.ready.is_some_and(|ready| {
                ready
                    .uniform_section(sy as usize)
                    .is_some_and(world::is_empty_collision_block)
            })
    }
}

impl MovementWorld for AuthorityCollisionReader<'_> {
    fn fluid_cell(&mut self, pos: [i32; 3]) -> Result<Option<FluidCellInfo>, Self::Error> {
        let Some(block) = self.live_block(pos) else {
            return Ok(None);
        };
        let above_is_water = block == world::WATER_FALLING_BLOCK
            && pos[1]
                .checked_add(1)
                .and_then(|y| self.live_block([pos[0], y, pos[2]]))
                .is_some_and(world::is_water);
        Ok(Some(world::fluid_cell_info(block, above_is_water)))
    }

    fn section_has_fluid(&mut self, chunk: [i32; 2], section_y: i32) -> bool {
        if self.view.observation_trace.is_some() {
            return true;
        }
        let Some(sy) = section_y.checked_add(4).filter(|s| (0..24).contains(s)) else {
            return false;
        };
        let cached = self.chunk(ChunkPos::new(chunk[0], chunk[1]));
        if !cached.available {
            return false;
        }
        if cached.staged.is_some() {
            return true;
        }
        cached
            .ready
            .is_some_and(|ready| ready.section_has_fluid(sy as usize))
    }

    fn is_thick_snow(&mut self, pos: [i32; 3]) -> Result<bool, Self::Error> {
        Ok(self.live_block(pos).is_some_and(world::is_thick_snow))
    }

    fn is_climbable(&mut self, pos: [i32; 3]) -> Result<bool, Self::Error> {
        let Some(block) = self.live_block(pos) else {
            return Ok(false);
        };
        let below = pos[1]
            .checked_sub(1)
            .and_then(|y| self.live_block([pos[0], y, pos[2]]))
            .unwrap_or(domain::blocks::AIR);
        Ok(world::is_climbable_at(block, below))
    }
}
