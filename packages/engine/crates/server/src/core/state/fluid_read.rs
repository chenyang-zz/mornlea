use std::collections::HashSet;

use engine::native::contracts::fluid::{FluidBlockInfo, FluidRescanWorld, FluidWorld};

use super::*;

const WORLD_HEIGHT: std::ops::Range<i32> = -64..320;
const WORLD_MIN_Y: i32 = -64;

#[derive(Clone, Copy)]
struct CachedChunk<'a> {
    key: ChunkKey,
    available: bool,
    ready: Option<&'a ReadyChunk>,
    staged: Option<&'a BTreeMap<(ChunkKey, BlockPos), BlockObservation>>,
}

impl<'a> CachedChunk<'a> {
    fn load(view: &'a AuthorityReadView<'a>, key: ChunkKey) -> Self {
        let available = view.available(key);
        let (ready, staged) = if available {
            let ready = view.ready.get(&key);
            let staged = if view.blocks.is_empty() {
                None
            } else {
                view.blocks.chunk(key)
            };
            (ready, staged)
        } else {
            (None, None)
        };
        Self {
            key,
            available,
            ready,
            staged,
        }
    }

    fn block(&self, pos: BlockPos) -> Option<u16> {
        if !self.available {
            return None;
        }
        if let Some(staged) = self.staged
            && let Some(observed) = staged.get(&(self.key, pos))
        {
            return Some(observed.block);
        }
        self.ready?.block(pos)
    }
}

pub(crate) struct AuthorityFluidReader<'a> {
    view: &'a AuthorityReadView<'a>,
    dimension: Dimension,
    scope: Option<&'a HashSet<ChunkKey>>,
    cached: Option<CachedChunk<'a>>,
}

impl<'a> AuthorityFluidReader<'a> {
    pub(crate) fn new(
        view: &'a AuthorityReadView<'a>,
        dimension: Dimension,
        scope: Option<&'a HashSet<ChunkKey>>,
    ) -> Self {
        Self {
            view,
            dimension,
            scope,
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
        let cached = CachedChunk::load(self.view, key);
        self.cached = Some(cached);
        cached
    }
}

impl FluidWorld for AuthorityFluidReader<'_> {
    fn block_info(&mut self, pos: [i32; 3]) -> FluidBlockInfo {
        if !WORLD_HEIGHT.contains(&pos[1]) {
            return FluidBlockInfo::SEALED;
        }
        let chunk_pos = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
        let key = ChunkKey {
            dimension: self.dimension,
            pos: chunk_pos,
        };
        if let Some(scope) = self.scope
            && !scope.contains(&key)
        {
            return FluidBlockInfo::SEALED;
        }
        let cached = self.chunk(chunk_pos);
        cached
            .block(BlockPos::new(pos[0], pos[1], pos[2]))
            .map_or(FluidBlockInfo::SEALED, world::block_fluid_info)
    }
}

pub(crate) struct AuthorityFluidRescanReader<'a> {
    center_pos: [i32; 2],
    center: CachedChunk<'a>,
    pos_x: CachedChunk<'a>,
    neg_x: CachedChunk<'a>,
    pos_z: CachedChunk<'a>,
    neg_z: CachedChunk<'a>,
}

impl<'a> AuthorityFluidRescanReader<'a> {
    pub(crate) fn new(view: &'a AuthorityReadView<'a>, key: ChunkKey) -> Option<Self> {
        let center = CachedChunk::load(view, key);
        center.ready?;
        let cx = key.pos.x();
        let cz = key.pos.z();
        let neighbor = |dx: i32, dz: i32| {
            let (Some(nx), Some(nz)) = (cx.checked_add(dx), cz.checked_add(dz)) else {
                return CachedChunk {
                    key,
                    available: false,
                    ready: None,
                    staged: None,
                };
            };
            CachedChunk::load(
                view,
                ChunkKey {
                    dimension: key.dimension,
                    pos: ChunkPos::new(nx, nz),
                },
            )
        };
        Some(Self {
            center_pos: [cx, cz],
            center,
            pos_x: neighbor(1, 0),
            neg_x: neighbor(-1, 0),
            pos_z: neighbor(0, 1),
            neg_z: neighbor(0, -1),
        })
    }

    fn neighbor_chunk(&self, dx: i32, dz: i32) -> Option<CachedChunk<'a>> {
        match (dx, dz) {
            (1, 0) => Some(self.pos_x),
            (-1, 0) => Some(self.neg_x),
            (0, 1) => Some(self.pos_z),
            (0, -1) => Some(self.neg_z),
            _ => None,
        }
    }
}

impl FluidRescanWorld for AuthorityFluidRescanReader<'_> {
    fn section_uniform(&self, section: usize) -> Option<FluidBlockInfo> {
        if self.center.staged.is_some() {
            return None;
        }
        self.center
            .ready?
            .uniform_section(section)
            .map(world::block_fluid_info)
    }

    fn section_has_fluid(&self, section: usize) -> Option<bool> {
        if self.center.staged.is_some() {
            return None;
        }
        Some(self.center.ready?.section_has_fluid(section))
    }

    fn neighbor_section_uniform(&self, dx: i32, dz: i32, section: usize) -> Option<FluidBlockInfo> {
        let neighbor = self.neighbor_chunk(dx, dz)?;
        let Some(ready) = neighbor.ready else {
            return Some(FluidBlockInfo::SEALED);
        };
        if neighbor.staged.is_some() {
            return None;
        }
        ready.uniform_section(section).map(world::block_fluid_info)
    }

    fn cell_info(&self, lx: i32, y: i32, lz: i32) -> FluidBlockInfo {
        if !(0..384).contains(&y) {
            return FluidBlockInfo::SEALED;
        }
        let chunk = match (lx, lz) {
            (0..=15, 0..=15) => self.center,
            (16, 0..=15) => self.pos_x,
            (-1, 0..=15) => self.neg_x,
            (0..=15, 16) => self.pos_z,
            (0..=15, -1) => self.neg_z,
            _ => return FluidBlockInfo::SEALED,
        };
        let (Some(wx), Some(wz)) = (
            self.center_pos[0]
                .checked_mul(16)
                .and_then(|base| base.checked_add(lx)),
            self.center_pos[1]
                .checked_mul(16)
                .and_then(|base| base.checked_add(lz)),
        ) else {
            return FluidBlockInfo::SEALED;
        };
        chunk
            .block(BlockPos::new(wx, WORLD_MIN_Y + y, wz))
            .map_or(FluidBlockInfo::SEALED, world::block_fluid_info)
    }

    fn world_pos(&self, lx: i32, y: i32, lz: i32) -> [i32; 3] {
        [
            self.center_pos[0] * 16 + lx,
            WORLD_MIN_Y + y,
            self.center_pos[1] * 16 + lz,
        ]
    }
}
