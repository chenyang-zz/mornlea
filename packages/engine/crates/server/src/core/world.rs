//! Validated compact chunk bases prepared away from the authoritative tick.

use std::collections::BTreeSet;
use std::sync::Arc;

use domain::{BlockPos, chunk_block_index};
use storage::{Chunk, ChunkSave, ContainerSnapshot, StorageKind};

use super::container_store::ContainerState;
use super::contracts::{BlockObservation, ChunkKey, RecoveredChunk, ServerError};
use super::drop_store::DropState;

mod box_read;
mod pages;
mod snapshot;
use pages::{PageNode, apply_cell, page_leaf, visit_pages, write_page};
mod preparation;

#[cfg(test)]
thread_local! {
    // Logical prepared cells, differing updates, copied counts, recounted entries.
    static PAYLOAD_WORK: std::cell::Cell<(usize, usize, usize, usize)> = const { std::cell::Cell::new((0, 0, 0, 0)) };
    static PAGE_WORK: std::cell::Cell<(usize, usize, usize, usize)> = const { std::cell::Cell::new((0, 0, 0, 0)) };
    static MATERIALIZATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static READY_CLONES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TICK_FINISHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static NETWORK_EXPANSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_payload_work() {
    PAYLOAD_WORK.with(|count| count.set((0, 0, 0, 0)));
}

#[cfg(test)]
pub(crate) fn payload_work() -> (usize, usize, usize, usize) {
    PAYLOAD_WORK.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn reset_tick_finishes() {
    TICK_FINISHES.with(|count| count.set(0));
}

#[cfg(test)]
pub(crate) fn tick_finishes() -> usize {
    TICK_FINISHES.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn reset_ready_clones() {
    READY_CLONES.with(|count| count.set(0));
}

#[cfg(test)]
pub(crate) fn ready_clones() -> usize {
    READY_CLONES.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn reset_materializations() {
    MATERIALIZATIONS.with(|count| count.set(0));
}
#[cfg(test)]
pub(crate) fn materializations() -> usize {
    MATERIALIZATIONS.with(std::cell::Cell::get)
}

/// An immutable save target. Equality identifies a capture, rather than its bytes;
/// cloning shares one owner and never traverses blocks or physical slot arrays.
#[derive(Clone)]
pub struct ChunkSaveView(Arc<ChunkCapture>);

struct ChunkCapture {
    key: ChunkKey,
    generation: u64,
    revision: u64,
    base: Arc<Chunk>,
    pages: Option<Arc<PageNode>>,
    network_compact_sections: u32,
    estimate_valid: bool,
    drops: [storage::DropSlot; 32],
    furnaces: [storage::FurnaceSlot; 32],
    chests: [storage::ChestSlot; 16],
}

/// A load's immutable compact base, prepared entirely away from the tick.
/// Source revision, persisted revision and recovery flags remain distinct until
/// the acquisition owner chooses installation, rewrite or unload.
#[derive(Clone)]
pub struct PreparedChunk {
    ready: ReadyChunk,
    drops: DropState,
    containers: ContainerState,
    persisted_revision: u64,
    needs_rewrite: bool,
    recovered: bool,
}

// Frequencies belong only to Ready/undo owners, never to immutable save views.
// The registered block sentinel bounds each copy independently of section cells.
struct SectionFrequencies {
    counts: [u16; 90],
}

impl Clone for SectionFrequencies {
    fn clone(&self) -> Self {
        #[cfg(test)]
        PAYLOAD_WORK.with(|count| {
            let (prepared, updates, copied, scans) = count.get();
            count.set((prepared, updates, copied + 90, scans));
        });
        Self {
            counts: self.counts,
        }
    }
}

/// Immutable compact storage with a derived, tick-local non-air height cache.
/// Construction validates save associations and builds heights off the tick;
/// installing or cloning the value never expands or decodes its block storage.
pub struct ReadyChunk {
    pub(crate) key: ChunkKey,
    pub(crate) generation: u64,
    pub(crate) revision: u64,
    base: Arc<Chunk>,
    pages: Option<Arc<PageNode>>,
    heights: [i16; 256],
    blocks_dirty: bool,
    frequencies: [Arc<SectionFrequencies>; 24],
    section_estimates: [usize; 24],
    changed_sections: u32,
    // Base storage never rebases; this union survives tick finalization.
    network_compact_sections: u32,
    estimated_payload: usize,
    estimate_valid: bool,
}

impl Clone for ReadyChunk {
    fn clone(&self) -> Self {
        #[cfg(test)]
        READY_CLONES.with(|count| count.set(count.get() + 1));
        Self {
            key: self.key,
            generation: self.generation,
            revision: self.revision,
            base: Arc::clone(&self.base),
            pages: self.pages.clone(),
            heights: self.heights,
            blocks_dirty: self.blocks_dirty,
            frequencies: self.frequencies.clone(),
            section_estimates: self.section_estimates,
            changed_sections: self.changed_sections,
            network_compact_sections: self.network_compact_sections,
            estimated_payload: self.estimated_payload,
            estimate_valid: self.estimate_valid,
        }
    }
}

impl ReadyChunk {
    pub fn try_new(
        key: ChunkKey,
        generation: u64,
        revision: u64,
        chunk: Chunk,
    ) -> Result<Self, ServerError> {
        let save = ChunkSave {
            key: storage::ChunkKey {
                dimension: i32::from(key.dimension.get()),
                x: key.pos.x(),
                z: key.pos.z(),
            },
            revision,
            chunk,
        };
        storage::chunk_logical_len(&save).map_err(|_| ServerError::InvalidInput {
            field: "ready_chunk",
        })?;
        // Preserve the loaded representation, including unused palette entries.
        // Physical slots cost the source fixed amount regardless of active flags.
        let section_estimates = std::array::from_fn(|index| {
            let section = &save.chunk.sections[index];
            match section.kind {
                StorageKind::Single => 0,
                StorageKind::Indexed => section.packed.len() * 8 + section.palette.len() * 10,
                StorageKind::Direct => section.packed.len() * 8,
            }
        });
        let frequencies = std::array::from_fn(|index| {
            let section = &save.chunk.sections[index];
            let mut counts = [0u16; 90];
            if section.kind == StorageKind::Single {
                counts[usize::from(section.single)] = 4096;
            } else {
                for cell in 0..4096 {
                    counts[usize::from(section_block(section, cell))] += 1;
                }
            }
            #[cfg(test)]
            PAYLOAD_WORK.with(|count| {
                let (prepared, updates, copied, scans) = count.get();
                count.set((prepared + 4096, updates, copied, scans));
            });
            Arc::new(SectionFrequencies { counts })
        });
        let estimated_payload =
            512 + 32 * 19 + 32 * 21 + 16 * 144 + section_estimates.iter().sum::<usize>();
        let mut ready = Self {
            key,
            generation,
            revision,
            base: Arc::new(save.chunk),
            pages: None,
            heights: [-65; 256],
            blocks_dirty: false,
            frequencies,
            section_estimates,
            changed_sections: 0,
            network_compact_sections: 0,
            estimated_payload,
            estimate_valid: true,
        };
        for z in 0..16 {
            for x in 0..16 {
                for y in (-64..320).rev() {
                    let index = ((y + 64) * 256 + z * 16 + x) as usize;
                    if ready.block_index(index) != 0 {
                        ready.heights[(z * 16 + x) as usize] = y as i16;
                        break;
                    }
                }
            }
        }
        Ok(ready)
    }

    pub(crate) fn uniform_section(&self, section: usize) -> Option<u16> {
        if !self.estimate_valid {
            return None;
        }
        self.frequencies
            .get(section)?
            .counts
            .iter()
            .position(|&count| count == 4096)
            .map(|id| id as u16)
    }

    pub(crate) fn section_has_fluid(&self, section: usize) -> bool {
        if !self.estimate_valid {
            return true;
        }
        self.frequencies.get(section).is_some_and(|freq| {
            freq.counts
                [usize::from(world::WATER_SOURCE_BLOCK)..=usize::from(world::WATER_LEVEL_7_BLOCK)]
                .iter()
                .any(|&count| count > 0)
        })
    }

    pub(crate) fn block(&self, position: BlockPos) -> Option<u16> {
        if !(-64..320).contains(&position.y())
            || position.x() >> 4 != self.key.pos.x()
            || position.z() >> 4 != self.key.pos.z()
        {
            return None;
        }
        Some(self.block_index(chunk_block_index(position) as usize))
    }

    fn block_index(&self, index: usize) -> u16 {
        if let Some(cells) = page_leaf(&self.pages, index / 128) {
            return cells[index % 128];
        }
        let section = &self.base.sections[index / 4096];
        section_block(section, index % 4096)
    }

    pub(crate) fn height(&self, x: i32, z: i32) -> i32 {
        i32::from(self.heights[((z & 15) * 16 + (x & 15)) as usize])
    }

    pub(crate) fn set_height(&mut self, x: i32, z: i32, y: i32) {
        self.heights[((z & 15) * 16 + (x & 15)) as usize] = y as i16;
    }

    pub(crate) fn set_block(&mut self, position: BlockPos, block: u16) {
        let index = chunk_block_index(position) as usize;
        let previous = self.block_index(index);
        if previous != block {
            self.network_compact_sections |= 1 << (index / 4096);
        }
        if self.estimate_valid && previous != block {
            if domain::registered_block(previous) && domain::registered_block(block) {
                let section = index / 4096;
                let frequencies = Arc::make_mut(&mut self.frequencies[section]);
                frequencies.counts[usize::from(previous)] -= 1;
                frequencies.counts[usize::from(block)] += 1;
                self.changed_sections |= 1 << section;
                #[cfg(test)]
                PAYLOAD_WORK.with(|count| {
                    let (prepared, updates, copied, scans) = count.get();
                    count.set((prepared, updates + 1, copied, scans));
                });
            } else {
                // Private fixtures can write outside the checked production domain.
                // Retain their pages, but never publish a fabricated source estimate.
                self.estimate_valid = false;
            }
        }
        write_page(
            &mut self.pages,
            &self.base,
            index / 128,
            0,
            index % 128,
            block,
        );
    }

    pub(crate) fn mark_blocks_dirty(&mut self) {
        self.blocks_dirty = true;
    }

    /// One durable identity covers every accepted mutation in this tick.
    /// Carried cell overlays alone never create another revision.
    /// Refuses exhausted snapshot identity before immutable capture can panic.
    pub(crate) fn checked_pending_revision(&self, slots_dirty: bool) -> Result<u64, ServerError> {
        if self.blocks_dirty || slots_dirty {
            self.revision.checked_add(1).ok_or(ServerError::Internal {
                invariant: "source snapshot revision",
            })
        } else {
            Ok(self.revision)
        }
    }

    pub(crate) fn pending_revision(&self, slots_dirty: bool) -> u64 {
        if self.blocks_dirty || slots_dirty {
            self.revision
                .checked_add(1)
                .expect("write preflight rejects exhausted durable revision")
        } else {
            self.revision
        }
    }

    /// Commits durable identity and recounts only changed fixed frequency records.
    /// Persistent pages already contain writes; body expansion stays off tick.
    pub(crate) fn finish_tick(&mut self, slots_dirty: bool) {
        #[cfg(test)]
        TICK_FINISHES.with(|count| count.set(count.get() + 1));
        self.revision = self.pending_revision(slots_dirty);
        if self.estimate_valid {
            while self.changed_sections != 0 {
                let section = self.changed_sections.trailing_zeros() as usize;
                self.changed_sections &= !(1 << section);
                let used = self.frequencies[section]
                    .counts
                    .iter()
                    .filter(|count| **count != 0)
                    .count();
                #[cfg(test)]
                PAYLOAD_WORK.with(|count| {
                    let (prepared, updates, copied, scans) = count.get();
                    count.set((prepared, updates, copied, scans + 90));
                });
                // Source `Compact` rebuilds only modified sections at commit.
                let estimate = match used {
                    1 => 0,
                    2..=16 => 2048 + used * 10,
                    17..=90 => 4096 + used * 10,
                    _ => unreachable!("validated frequencies cover one section"),
                };
                self.estimated_payload =
                    self.estimated_payload - self.section_estimates[section] + estimate;
                self.section_estimates[section] = estimate;
            }
        }
        self.changed_sections = 0;
        self.blocks_dirty = false;
    }

    /// Source logical scheduling metric, independent of RSS and store reservation.
    /// Checked production writes preserve validity; private unregistered writes
    /// make this cache unavailable for the remainder of that Ready owner's life.
    pub(crate) fn payload_estimate(&self) -> Option<usize> {
        self.estimate_valid.then_some(self.estimated_payload)
    }

    pub(crate) fn container_state(&self) -> super::container_store::ContainerState {
        super::container_store::ContainerState::new(&self.base, self.revision)
    }

    pub(crate) fn drop_slots(&self) -> &[storage::DropSlot] {
        &self.base.drops
    }

    pub(crate) fn capture(
        &self,
        drops: Option<&super::drop_store::DropState>,
        containers: Option<&super::container_store::ContainerState>,
    ) -> ChunkSaveView {
        ChunkSaveView(Arc::new(ChunkCapture {
            key: self.key,
            generation: self.generation,
            revision: self.pending_revision(
                drops.is_some_and(|state| state.dirty)
                    || containers.is_some_and(|state| state.dirty),
            ),
            base: self.base.clone(),
            pages: self.pages.clone(),
            network_compact_sections: self.network_compact_sections,
            estimate_valid: self.estimate_valid,
            drops: drops.map(|state| state.slots).unwrap_or_else(|| {
                self.base
                    .drops
                    .as_slice()
                    .try_into()
                    .expect("validated drop slots")
            }),
            furnaces: containers.map(|state| state.furnaces).unwrap_or_else(|| {
                self.base
                    .furnaces
                    .as_slice()
                    .try_into()
                    .expect("validated furnace slots")
            }),
            chests: containers.map(|state| state.chests).unwrap_or_else(|| {
                self.base
                    .chests
                    .as_slice()
                    .try_into()
                    .expect("validated chest slots")
            }),
        }))
    }

    /// Materializes only explicit replay/save snapshots. A changed chunk gets
    /// one durable revision; per-cell overlay CAS counters are never persisted.
    pub(crate) fn snapshot<'a>(
        &self,
        writes: impl Iterator<Item = &'a BlockObservation>,
        drops: Option<&super::drop_store::DropState>,
        containers: Option<&super::container_store::ContainerState>,
    ) -> (ChunkKey, u64, u64, Chunk) {
        let view = self.capture(drops, containers);
        let mut save = view.materialize();
        let mut converted = BTreeSet::new();
        for write in writes {
            apply_cell(
                &mut save.chunk,
                &mut converted,
                chunk_block_index(write.pos) as usize,
                write.block,
            );
        }
        (self.key, self.generation, save.revision, save.chunk)
    }
}

// The F1 validator has checked all widths, lengths, palettes and indices before
// this read path is installed. Packed slots do not cross word boundaries.
fn section_block(section: &ContainerSnapshot, index: usize) -> u16 {
    match section.kind {
        StorageKind::Single => section.single,
        StorageKind::Indexed | StorageKind::Direct => {
            let per_word = 64 / usize::from(section.bits);
            let value = ((section.packed[index / per_word]
                >> ((index % per_word) * usize::from(section.bits)))
                & ((1 << section.bits) - 1)) as u16;
            if section.kind == StorageKind::Indexed {
                section.palette[usize::from(value)]
            } else {
                value
            }
        }
    }
}

#[cfg(test)]
mod chunk_view_tests;

#[cfg(test)]
mod payload_estimate_tests;

#[cfg(test)]
mod network_view_tests;
