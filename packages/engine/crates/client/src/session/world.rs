//! Immutable compact block ownership shared by prediction, preparation and prompts.
//! Only mirror admission replaces a column; readers never maintain a second world.

mod section;

use self::section::{ConfirmedSection, section_bytes, unpack_section};
use super::WorldConfirmed;
use crate::preparation::near::SectionSummary;
use crate::preparation::{OwnedMeshView, SectionKey};
use crate::{ClientError, ClientLimits};
use domain::{
    BLOCKS_PER_SECTION, BlockChanges, BlockPos, ChunkPos, ChunkSnapshot, Dimension,
    PalettedSection, chunk_block_index,
};
use engine::native::contracts::MeshRegistry;
use protocol::{MAX_Y, MIN_Y};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
struct SectionRevisions {
    center_mesh: [u64; 24],
    neighbor_window: [u64; 24],
}

impl SectionRevisions {
    fn uniform(revision: u64) -> Self {
        Self {
            center_mesh: [revision; 24],
            neighbor_window: [revision; 24],
        }
    }

    fn record_local_edit(&mut self, section: usize, revision: u64) {
        self.center_mesh[section] = revision;
    }

    fn record_optical_edit(&mut self, section: usize, revision: u64) {
        let lo = section.saturating_sub(1);
        let hi = (section + 1).min(23);
        self.center_mesh[lo..=hi].fill(revision);
        self.neighbor_window[lo..=hi].fill(revision);
    }

    fn record_sky_shift(&mut self, section: usize, revision: u64) {
        self.center_mesh[section] = revision;
        self.neighbor_window[section] = revision;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ChunkContent {
    sections: Box<[Arc<ConfirmedSection>; 24]>,
    // Heights count every non-air block and publish with the immutable sections.
    heights: [i16; 256],
    // Metadata revisions cannot replace the identity of held block content.
    revision: u64,
    revisions: SectionRevisions,
    pub(super) bytes: usize,
}

fn is_full_opaque_non_emitter(block: u16) -> bool {
    world::is_block_opaque(block)
        && world::block_emission(block) == 0
        && !matches!(
            block,
            domain::blocks::BARRIER | domain::blocks::FARMLAND_DRY | domain::blocks::FARMLAND_WET
        )
}

fn same_external_optics(old: u16, new: u16) -> bool {
    old == new || (is_full_opaque_non_emitter(old) && is_full_opaque_non_emitter(new))
}

pub(crate) struct MeshNeighborhood<'a>([Option<&'a ChunkContent>; 9]);

impl MeshNeighborhood<'_> {
    pub(crate) fn stamps(&self, window: Option<u8>) -> [Option<u64>; 9] {
        std::array::from_fn(|i| {
            let column = self.0[i]?;
            Some(match window {
                Some(section) if i == 4 => column.revisions.center_mesh[usize::from(section)],
                Some(section) => column.revisions.neighbor_window[usize::from(section)],
                None => column.revision,
            })
        })
    }
}

impl ChunkContent {
    fn column_top(sections: &[Arc<ConfirmedSection>; 24], column: usize, end: i32) -> i16 {
        for y in (0..(end - MIN_Y) as usize).rev() {
            let index = (y % 16) * 256 + column;
            if sections[y / 16]
                .blocks
                .block_at(index)
                .expect("checked section")
                != 0
            {
                return (MIN_Y + y as i32) as i16;
            }
        }
        (MIN_Y - 1) as i16
    }

    pub(super) fn block_at(&self, position: BlockPos) -> Option<u16> {
        let index = chunk_block_index(position) as usize;
        self.sections[index / 4096].blocks.block_at(index % 4096)
    }

    pub(super) fn section_is_empty(&self, section: usize) -> bool {
        self.sections[section]
            .blocks
            .as_single()
            .is_some_and(world::is_empty_collision_block)
    }

    pub(super) fn section_has_fluid(&self, section: usize) -> bool {
        self.sections[section].has_fluid
    }

    fn charge<'a>(
        sections: impl Iterator<Item = &'a PalettedSection>,
    ) -> Result<usize, ClientError> {
        // Reserve a full sparse tree node per entry, including its key and edges.
        let mut bytes =
            512 + std::mem::size_of::<Self>() + std::mem::size_of::<[Arc<ConfirmedSection>; 24]>();
        for section in sections {
            bytes = bytes
                .checked_add(section_bytes(section))
                .ok_or(ClientError::Capacity)?;
        }
        Ok(bytes)
    }
}

// Validate the entire horizontal neighborhood before allocating mesh input.
fn mesh_columns(dimension: Dimension, chunk: ChunkPos) -> Result<[(u8, i64, i64); 9], ClientError> {
    let mut keys = [(dimension.get(), 0, 0); 9];
    for cx in 0..3 {
        let x = chunk
            .x()
            .checked_add(cx as i32 - 1)
            .ok_or(ClientError::InvalidInput)?;
        for cz in 0..3 {
            let z = chunk
                .z()
                .checked_add(cz as i32 - 1)
                .ok_or(ClientError::InvalidInput)?;
            keys[cx * 3 + cz] = (dimension.get(), i64::from(x), i64::from(z));
        }
    }
    Ok(keys)
}

impl WorldConfirmed {
    /// Only a known, single-valued air section is safe to omit before
    /// materializing its neighborhood. Unloaded columns remain barriers.
    pub(crate) fn single_air(&self, dimension: Dimension, section: SectionKey, air: u16) -> bool {
        let chunk = section.chunk();
        self.content
            .get(&(dimension.get(), i64::from(chunk.x()), i64::from(chunk.z())))
            .is_some_and(|column| {
                column.sections[usize::from(section.section())]
                    .blocks
                    .as_single()
                    == Some(air)
            })
    }

    pub(crate) fn mesh_view(
        &self,
        dimension: Dimension,
        section: SectionKey,
        predicted_break: Option<BlockPos>,
        registry: &Arc<MeshRegistry>,
    ) -> Result<(OwnedMeshView, SectionSummary), ClientError> {
        let chunk = section.chunk();
        if !self.content.contains_key(&(
            dimension.get(),
            i64::from(chunk.x()),
            i64::from(chunk.z()),
        )) {
            return Err(ClientError::InvalidInput);
        }
        let keys = mesh_columns(dimension, chunk)?;
        for &(_, x, z) in &keys {
            for coordinate in [x, z] {
                let origin = coordinate
                    .checked_mul(16)
                    .ok_or(ClientError::InvalidInput)?;
                i32::try_from(origin).map_err(|_| ClientError::InvalidInput)?;
                i32::try_from(origin.checked_add(15).ok_or(ClientError::InvalidInput)?)
                    .map_err(|_| ClientError::InvalidInput)?;
            }
        }
        // Allocate on the heap without constructing the native arrays on the stack.
        let mut blocks = Vec::new();
        blocks
            .try_reserve_exact(110592)
            .map_err(|_| ClientError::Capacity)?;
        blocks.resize(110592, registry.barrier());
        let mut heights = Vec::new();
        heights
            .try_reserve_exact(9)
            .map_err(|_| ClientError::Capacity)?;
        heights.resize(9, [0i16; 256]);
        let mut heights_present = [false; 9];
        let mut summary = SectionSummary::EMPTY;
        let mut has_barrier = false;
        for cx in 0..3 {
            for cz in 0..3 {
                let horizontal = cx * 3 + cz;
                let Some(content) = self.content.get(&keys[horizontal]) else {
                    has_barrier = true;
                    continue;
                };
                heights_present[horizontal] = true;
                heights[horizontal] = content.heights;
                let (_, x, z) = keys[horizontal];
                let hidden = predicted_break
                    .filter(|p| i64::from(p.x() >> 4) == x && i64::from(p.z() >> 4) == z);
                for cy in 0..3 {
                    let si = i32::from(section.section()) + cy as i32 - 1;
                    if !(0..24).contains(&si) {
                        has_barrier = true;
                        continue;
                    }
                    let start = ((cx * 3 + cy) * 3 + cz) * BLOCKS_PER_SECTION;
                    let cells = &mut blocks[start..start + BLOCKS_PER_SECTION];
                    let source = &content.sections[si as usize];
                    unpack_section(&source.blocks, cells);
                    if let Some(pos) = hidden
                        && (pos.y() >> 4) == si + (MIN_Y >> 4)
                    {
                        let index = chunk_block_index(pos) as usize;
                        cells[index % BLOCKS_PER_SECTION] = registry.air();
                        let column = index % 256;
                        if i32::from(content.heights[column]) == pos.y() {
                            heights[horizontal][column] =
                                ChunkContent::column_top(&content.sections, column, pos.y());
                        }
                        summary.merge(SectionSummary::from_sections(cells, registry));
                    } else {
                        summary.merge(source.summary(cells, registry));
                    }
                }
            }
        }
        if has_barrier {
            summary.merge(SectionSummary::from_block(registry.barrier(), registry));
        }
        let view = OwnedMeshView::try_new(
            blocks
                .into_boxed_slice()
                .try_into()
                .map_err(|_| ClientError::Internal)?,
            heights_present,
            heights
                .into_boxed_slice()
                .try_into()
                .map_err(|_| ClientError::Internal)?,
            MIN_Y + i32::from(section.section()) * 16,
            Arc::clone(registry),
        )?;
        Ok((view, summary))
    }

    /// Metadata-only columns never enter the scheduler's content invalidation signature.
    pub(crate) fn mesh_neighborhood(
        &self,
        dimension: Dimension,
        chunk: ChunkPos,
    ) -> Result<MeshNeighborhood<'_>, ClientError> {
        if !self.content.contains_key(&(
            dimension.get(),
            i64::from(chunk.x()),
            i64::from(chunk.z()),
        )) {
            return Err(ClientError::InvalidInput);
        }
        let keys = mesh_columns(dimension, chunk)?;
        Ok(MeshNeighborhood(
            keys.map(|key| self.content.get(&key).map(Arc::as_ref)),
        ))
    }

    #[cfg(test)]
    fn mesh_stamps(
        &self,
        dimension: Dimension,
        chunk: ChunkPos,
    ) -> Result<[Option<u64>; 9], ClientError> {
        Ok(self.mesh_neighborhood(dimension, chunk)?.stamps(None))
    }

    pub fn content_bytes(&self) -> usize {
        self.content_bytes
    }

    /// Returns a loaded block only; absent columns never become synthetic air.
    pub fn block_at(&self, dimension: Dimension, position: BlockPos) -> Option<u16> {
        if !(MIN_Y..MAX_Y).contains(&position.y()) {
            return None;
        }
        let key = (
            dimension.get(),
            i64::from(position.x() >> 4),
            i64::from(position.z() >> 4),
        );
        let content = self.content.get(&key)?;
        content.block_at(position)
    }

    fn replacement_charge(
        &self,
        key: &(u8, i64, i64),
        bytes: usize,
        limits: &ClientLimits,
    ) -> Result<usize, ClientError> {
        let count = self.content.len() + usize::from(!self.content.contains_key(key));
        if count > limits.inbound_observations() {
            return Err(ClientError::Capacity);
        }
        let previous = self.content.get(key).map_or(0, |column| column.bytes);
        let next = self
            .content_bytes
            .checked_sub(previous)
            .and_then(|held| held.checked_add(bytes))
            .ok_or(ClientError::Capacity)?;
        if next > limits.inbound_bytes() {
            return Err(ClientError::Capacity);
        }
        Ok(next)
    }

    /// Stages one validated compact column before replacing either content or revision.
    pub fn apply_snapshot(
        &mut self,
        snapshot: &ChunkSnapshot,
        limits: &ClientLimits,
    ) -> Result<(), ClientError> {
        let key = (
            snapshot.dimension().get(),
            i64::from(snapshot.chunk().x()),
            i64::from(snapshot.chunk().z()),
        );
        if self
            .chunks
            .get(&key)
            .is_some_and(|revision| snapshot.revision() <= *revision)
        {
            return Err(ClientError::InvalidInput);
        }
        let bytes = ChunkContent::charge(snapshot.sections().iter())?;
        let next = self.replacement_charge(&key, bytes, limits)?;
        let sections = Box::new(std::array::from_fn(|index| {
            Arc::new(ConfirmedSection::new(snapshot.sections()[index].clone()))
        }));
        let heights =
            std::array::from_fn(|column| ChunkContent::column_top(&sections, column, MAX_Y));
        self.content.insert(
            key,
            Arc::new(ChunkContent {
                sections,
                heights,
                revision: snapshot.revision(),
                revisions: SectionRevisions::uniform(snapshot.revision()),
                bytes,
            }),
        );
        self.chunks.insert(key, snapshot.revision());
        self.content_bytes = next;
        Ok(())
    }

    pub(crate) fn section_revision(
        &self,
        dimension: Dimension,
        section: SectionKey,
    ) -> Option<u64> {
        let chunk = section.chunk();
        let key = (dimension.get(), i64::from(chunk.x()), i64::from(chunk.z()));
        if let Some(content) = self.content.get(&key) {
            return Some(content.revisions.center_mesh[usize::from(section.section())]);
        }
        self.chunks.get(&key).copied()
    }

    /// Applies exact source writes to a staged column, preserving the old Arc on refusal.
    pub fn apply_changes(
        &mut self,
        changes: &BlockChanges,
        limits: &ClientLimits,
    ) -> Result<(), ClientError> {
        let key = (
            changes.dimension().get(),
            i64::from(changes.chunk().x()),
            i64::from(changes.chunk().z()),
        );
        if self.chunks.get(&key) != Some(&changes.base_revision()) {
            return Err(ClientError::InvalidInput);
        }
        let prior = self.content.get(&key).ok_or(ClientError::InvalidState)?;
        let mut sections = prior.sections.clone();
        let mut revisions = prior.revisions;
        let mut offset = 0;
        while offset < changes.changes().len() {
            let section = chunk_block_index(changes.changes()[offset].position()) as usize / 4096;
            let mut blocks = vec![0; BLOCKS_PER_SECTION];
            unpack_section(&sections[section].blocks, &mut blocks);
            let mut section_changed = false;
            let mut optics_changed = false;
            while offset < changes.changes().len()
                && chunk_block_index(changes.changes()[offset].position()) as usize / 4096
                    == section
            {
                let change = changes.changes()[offset];
                let local = chunk_block_index(change.position()) as usize % 4096;
                let old = blocks[local];
                let new = change.block();
                if old != new {
                    section_changed = true;
                    if !same_external_optics(old, new) {
                        optics_changed = true;
                    }
                    blocks[local] = new;
                }
                offset += 1;
            }
            if !section_changed {
                continue;
            }
            let compact = if blocks.iter().all(|block| *block == blocks[0]) {
                PalettedSection::single(blocks[0])
            } else {
                let mut words = vec![0u64; 1024];
                for (index, block) in blocks.iter().enumerate() {
                    words[index / 4] |= u64::from(*block) << ((index % 4) * 15);
                }
                PalettedSection::direct(words.into_boxed_slice())
            }
            .map_err(|_| ClientError::InvalidInput)?;
            sections[section] = Arc::new(ConfirmedSection::new(compact));
            if optics_changed {
                revisions.record_optical_edit(section, changes.new_revision());
            } else {
                revisions.record_local_edit(section, changes.new_revision());
            }
        }
        let bytes = ChunkContent::charge(sections.iter().map(|section| &section.blocks))?;
        let next = self.replacement_charge(&key, bytes, limits)?;
        let mut heights = prior.heights;
        let mut touched = [false; 256];
        for change in changes.changes() {
            touched[chunk_block_index(change.position()) as usize % 256] = true;
        }
        for (column, changed) in touched.iter().enumerate() {
            if *changed {
                let top = ChunkContent::column_top(&sections, column, MAX_Y);
                let old = heights[column];
                heights[column] = top;
                if old != top {
                    // A roof edit can change the direct sky seed many sections
                    // below it. Compare the height as seen by each 48-cell solve.
                    for si in 0..24 {
                        let origin = MIN_Y + 16 * si as i32;
                        let relative = |height: i16| (i32::from(height) - origin).clamp(-17, 31);
                        if relative(old) != relative(top) {
                            revisions.record_sky_shift(si, changes.new_revision());
                        }
                    }
                }
            }
        }
        self.content.insert(
            key,
            Arc::new(ChunkContent {
                sections,
                heights,
                revision: changes.new_revision(),
                revisions,
                bytes,
            }),
        );
        self.chunks.insert(key, changes.new_revision());
        self.content_bytes = next;
        Ok(())
    }
}

#[cfg(test)]
#[path = "world_tests.rs"]
mod tests;
