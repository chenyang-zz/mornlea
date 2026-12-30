use std::collections::BTreeMap;

use domain::{BlockPos, ChunkPos, Dimension};
use engine::native::contracts::light::{
    ChunkLightColumn, LIGHT_SECTIONS_PER_CHUNK, LightBlockAccess, LightFieldScratch,
    LightWorldAccess,
};
use engine::native::light::{
    compute_chunk_light, propagate_chunk_seams, relight_positions, relight_removed_chunk_seams,
};

use super::contracts::ChunkKey;
use super::world::ReadyChunk;

#[derive(Clone, Default)]
pub(crate) struct ServerLightField {
    columns: BTreeMap<ChunkKey, ChunkLightColumn>,
}

struct DimensionBlocks<'a> {
    dimension: Dimension,
    ready: &'a BTreeMap<ChunkKey, ReadyChunk>,
}

impl DimensionBlocks<'_> {
    #[inline]
    fn chunk(&self, cx: i32, cz: i32) -> Option<&ReadyChunk> {
        self.ready.get(&ChunkKey {
            dimension: self.dimension,
            pos: ChunkPos::new(cx, cz),
        })
    }
}

impl LightBlockAccess for DimensionBlocks<'_> {
    fn chunk_present(&self, cx: i32, cz: i32) -> bool {
        self.chunk(cx, cz).is_some()
    }

    fn section_uniform_block(&self, cx: i32, cz: i32, section: usize) -> Option<u16> {
        self.chunk(cx, cz)?.uniform_section(section)
    }

    fn section_has_emitters(&self, cx: i32, cz: i32, section: usize) -> bool {
        section < LIGHT_SECTIONS_PER_CHUNK
            && self
                .chunk(cx, cz)
                .is_some_and(|chunk| (chunk.emitter_section_mask() & (1u32 << section)) != 0)
    }

    fn highest_non_air(&self, cx: i32, cz: i32, lx: usize, lz: usize) -> i32 {
        self.chunk(cx, cz).map_or(domain::MIN_Y - 1, |chunk| {
            chunk.height(
                cx.wrapping_shl(4) | lx as i32,
                cz.wrapping_shl(4) | lz as i32,
            )
        })
    }

    fn block_at(&self, cx: i32, cz: i32, section: usize, cell: usize) -> u16 {
        self.chunk(cx, cz)
            .map_or(0, |chunk| chunk.section_block_at(section, cell))
    }

    fn fill_section_blocks(&self, cx: i32, cz: i32, section: usize, dst: &mut [u16; 4096]) {
        if let Some(chunk) = self.chunk(cx, cz) {
            chunk.fill_section_blocks(section, dst);
        } else {
            dst.fill(0);
        }
    }
}

struct DimensionLightWorld<'a> {
    dimension: Dimension,
    ready: &'a BTreeMap<ChunkKey, ReadyChunk>,
    columns: &'a mut BTreeMap<ChunkKey, ChunkLightColumn>,
}

impl DimensionLightWorld<'_> {
    #[inline]
    fn blocks(&self) -> DimensionBlocks<'_> {
        DimensionBlocks {
            dimension: self.dimension,
            ready: self.ready,
        }
    }
}

impl LightBlockAccess for DimensionLightWorld<'_> {
    fn chunk_present(&self, cx: i32, cz: i32) -> bool {
        self.blocks().chunk_present(cx, cz)
    }

    fn section_uniform_block(&self, cx: i32, cz: i32, section: usize) -> Option<u16> {
        self.blocks().section_uniform_block(cx, cz, section)
    }

    fn section_has_emitters(&self, cx: i32, cz: i32, section: usize) -> bool {
        self.blocks().section_has_emitters(cx, cz, section)
    }

    fn highest_non_air(&self, cx: i32, cz: i32, lx: usize, lz: usize) -> i32 {
        self.blocks().highest_non_air(cx, cz, lx, lz)
    }

    fn block_at(&self, cx: i32, cz: i32, section: usize, cell: usize) -> u16 {
        self.blocks().block_at(cx, cz, section, cell)
    }

    fn fill_section_blocks(&self, cx: i32, cz: i32, section: usize, dst: &mut [u16; 4096]) {
        self.blocks().fill_section_blocks(cx, cz, section, dst);
    }
}

impl LightWorldAccess for DimensionLightWorld<'_> {
    fn chunk_light(&self, cx: i32, cz: i32) -> Option<&ChunkLightColumn> {
        self.columns.get(&ChunkKey {
            dimension: self.dimension,
            pos: ChunkPos::new(cx, cz),
        })
    }

    fn chunk_light_mut(&mut self, cx: i32, cz: i32) -> Option<&mut ChunkLightColumn> {
        self.columns.get_mut(&ChunkKey {
            dimension: self.dimension,
            pos: ChunkPos::new(cx, cz),
        })
    }
}

impl ServerLightField {
    pub(crate) fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    pub(crate) fn on_chunks_installed(
        &mut self,
        ready: &BTreeMap<ChunkKey, ReadyChunk>,
        keys: &[ChunkKey],
        scratch: &mut LightFieldScratch,
    ) {
        if keys.is_empty() {
            return;
        }
        let table = world::light_optical_table();

        let mut replaced = Vec::new();
        for &key in keys {
            if let Some(removed) = self.columns.remove(&key) {
                replaced.push((key, removed));
            }
        }
        for (key, removed) in &replaced {
            let has_skylight = key.dimension.facts().skylight().has_skylight();
            let mut light_world = DimensionLightWorld {
                dimension: key.dimension,
                ready,
                columns: &mut self.columns,
            };
            relight_removed_chunk_seams(
                &mut light_world,
                table,
                key.pos.x(),
                key.pos.z(),
                removed,
                has_skylight,
                scratch,
            );
        }

        let mut installed = Vec::with_capacity(keys.len());
        for &key in keys {
            if !ready.contains_key(&key) || self.columns.contains_key(&key) {
                continue;
            }
            let has_skylight = key.dimension.facts().skylight().has_skylight();
            let blocks = DimensionBlocks {
                dimension: key.dimension,
                ready,
            };
            let column = compute_chunk_light(
                &blocks,
                table,
                key.pos.x(),
                key.pos.z(),
                has_skylight,
                scratch,
            );
            self.columns.insert(key, column);
            installed.push(key);
        }

        for key in installed {
            let has_skylight = key.dimension.facts().skylight().has_skylight();
            let mut light_world = DimensionLightWorld {
                dimension: key.dimension,
                ready,
                columns: &mut self.columns,
            };
            propagate_chunk_seams(
                &mut light_world,
                table,
                key.pos.x(),
                key.pos.z(),
                has_skylight,
                scratch,
            );
        }
    }

    pub(crate) fn on_blocks_changed(
        &mut self,
        ready: &BTreeMap<ChunkKey, ReadyChunk>,
        dimension: Dimension,
        positions: &[[i32; 3]],
        scratch: &mut LightFieldScratch,
    ) {
        if positions.is_empty() {
            return;
        }
        let table = world::light_optical_table();
        let has_skylight = dimension.facts().skylight().has_skylight();
        let mut light_world = DimensionLightWorld {
            dimension,
            ready,
            columns: &mut self.columns,
        };
        relight_positions(&mut light_world, table, positions, has_skylight, scratch);
    }

    pub(crate) fn on_chunk_retired(
        &mut self,
        ready: &BTreeMap<ChunkKey, ReadyChunk>,
        key: ChunkKey,
        scratch: &mut LightFieldScratch,
    ) {
        let Some(removed) = self.columns.remove(&key) else {
            return;
        };
        let table = world::light_optical_table();
        let has_skylight = key.dimension.facts().skylight().has_skylight();
        let mut light_world = DimensionLightWorld {
            dimension: key.dimension,
            ready,
            columns: &mut self.columns,
        };
        relight_removed_chunk_seams(
            &mut light_world,
            table,
            key.pos.x(),
            key.pos.z(),
            &removed,
            has_skylight,
            scratch,
        );
    }

    #[inline]
    pub(crate) fn sky_light(&self, dimension: Dimension, pos: BlockPos) -> u8 {
        if !dimension.facts().skylight().has_skylight() || pos.y() < domain::MIN_Y {
            return 0;
        }
        let key = ChunkKey {
            dimension,
            pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
        };
        let Some(column) = self.columns.get(&key) else {
            return 0;
        };
        if pos.y() >= domain::MAX_Y {
            return 15;
        }
        column.sky_light(pos.x(), pos.y(), pos.z())
    }

    #[inline]
    pub(crate) fn block_light(&self, dimension: Dimension, pos: BlockPos) -> u8 {
        if !(domain::MIN_Y..domain::MAX_Y).contains(&pos.y()) {
            return 0;
        }
        let key = ChunkKey {
            dimension,
            pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
        };
        self.columns
            .get(&key)
            .map_or(0, |column| column.block_light(pos.x(), pos.y(), pos.z()))
    }

    #[inline]
    pub(crate) fn can_see_sky(&self, dimension: Dimension, pos: BlockPos) -> bool {
        if !dimension.facts().skylight().has_skylight() || pos.y() < domain::MIN_Y {
            return false;
        }
        let key = ChunkKey {
            dimension,
            pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
        };
        self.columns
            .get(&key)
            .is_some_and(|column| column.can_see_sky(pos.x(), pos.y(), pos.z(), true))
    }
}

#[cfg(test)]
#[path = "light_tests.rs"]
mod tests;
