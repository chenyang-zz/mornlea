//! Exact relighting of a retained 3x3x3 section neighborhood.
//! Only sky sources can have level 15 in the high nibble. A changed column
//! can therefore recover the old direct mask from the prior light itself.

use super::{KernelError, MeshScratch, MeshView};
use crate::input::MAX_REGISTRY_ENTRIES;
use crate::light::{
    LIGHT_MIN, LIGHT_SIDE as W, LIGHT_VOLUME, LightAccess, SceneLightCell, SceneLightTable,
    build_scene_light,
};
use crate::native::contracts::{MeshRegistry, MeshRegistryEntry};

const COLUMNS: usize = W * W;
const MAX_EDITS: usize = 64;
const HEIGHT_CHANGED: u64 = 1 << W;

/// A worker retains one of these per recent section. All snapshots are owned.
/// Comparing actual inputs also covers predicted edits and rollbacks that
/// keep the same content revision.
#[derive(Default)]
pub struct SceneLighting {
    previous: Option<Snapshot>,
    #[cfg(test)]
    visited: Option<usize>,
}

struct Snapshot {
    blocks: Box<[u16]>,
    levels: Box<[u8]>,
    heights: Box<[[i16; 256]; 9]>,
    present: [bool; 9],
    origin: Option<i32>,
    registry: MeshRegistry,
}

impl SceneLighting {
    /// Maximum heap bytes of the arrays owned by one slot, excluding the slot itself.
    pub const MAX_BYTES: usize = LIGHT_VOLUME * 3
        + COLUMNS * size_of::<i16>()
        + MAX_REGISTRY_ENTRIES * (size_of::<MeshRegistryEntry>() + 2 * size_of::<u64>());

    /// Reuse storage after eviction, but never treat another section as a local edit.
    pub fn invalidate(&mut self) {
        if let Some(previous) = &mut self.previous {
            previous.origin = None;
        }
    }

    pub(super) fn update(
        &mut self,
        view: &MeshView<'_>,
        scratch: &mut MeshScratch,
    ) -> Result<(), KernelError> {
        // Release the prior table before allocating a new one to respect MAX_BYTES.
        if self
            .previous
            .as_ref()
            .is_some_and(|p| &p.registry != view.registry)
        {
            self.previous = None;
        }
        let local = if let Some(previous) = self.previous.as_mut() {
            previous.relight(view, scratch)?
        } else {
            None
        };
        #[cfg(test)]
        {
            self.visited = local;
        }
        if local.is_none() {
            build_scene_light(view, scratch)?;
        }
        if let Some(previous) = self.previous.as_mut() {
            if local.is_none() {
                previous.blocks.copy_from_slice(view.blocks);
            }
            if local != Some(0) {
                previous.levels.copy_from_slice(&scratch.levels[..]);
            }
            previous.heights.copy_from_slice(view.heights);
            previous.present = *view.heights_present;
            previous.origin = Some(view.section_origin_y);
        } else {
            self.previous = Some(Snapshot {
                blocks: Box::from(&view.blocks[..]),
                levels: Box::from(&scratch.levels[..]),
                heights: Box::new(*view.heights),
                present: *view.heights_present,
                origin: Some(view.section_origin_y),
                registry: view.registry.clone(),
            });
        }
        Ok(())
    }
}

impl Snapshot {
    /// Section-major block arrays are compared in small contiguous spans.
    /// Each changed column records edited Y positions plus a height-only flag.
    fn edits(
        &self,
        view: &MeshView<'_>,
        columns: &mut [u64; COLUMNS],
        changed: &mut [usize; MAX_EDITS],
    ) -> Option<usize> {
        if self.origin != Some(view.section_origin_y) {
            return None;
        }
        let mut count = 0;
        for (span, (old, new)) in self
            .blocks
            .chunks_exact(64)
            .zip(view.blocks.chunks_exact(64))
            .enumerate()
        {
            if old == new {
                continue;
            }
            for (offset, (&a, &b)) in old.iter().zip(new).enumerate() {
                if a == b {
                    continue;
                }
                count += 1;
                if count > MAX_EDITS {
                    return None;
                }
                let index = span * 64 + offset;
                changed[count - 1] = index;
                let section = index / 4096;
                let x = section / 9 * 16 + (index & 15);
                let y = section / 3 % 3 * 16 + ((index >> 8) & 15);
                let z = section % 3 * 16 + ((index >> 4) & 15);
                columns[x * W + z] |= 1 << y;
            }
        }
        let blocks = count;
        for col in 0..9 {
            let present = view.heights_present[col];
            if present == self.present[col] && (!present || self.heights[col] == view.heights[col])
            {
                continue;
            }
            for cell in 0..256 {
                if present == self.present[col]
                    && self.heights[col][cell] == view.heights[col][cell]
                {
                    continue;
                }
                count += 1;
                if count > MAX_EDITS {
                    return None;
                }
                let x = col / 3 * 16 + cell % 16;
                let z = col % 3 * 16 + cell / 16;
                columns[x * W + z] |= HEIGHT_CHANGED;
            }
        }
        Some(blocks)
    }

    fn relight(
        &mut self,
        view: &MeshView<'_>,
        scratch: &mut MeshScratch,
    ) -> Result<Option<usize>, KernelError> {
        let mut columns = [0; COLUMNS];
        let mut changed = [0; MAX_EDITS];
        let Some(count) = self.edits(view, &mut columns, &mut changed) else {
            return Ok(None);
        };
        scratch.levels.copy_from_slice(&self.levels);
        if count == 0 && columns.iter().all(|&column| column == 0) {
            return Ok(Some(0));
        }
        let table = SceneLightTable::new(view)?;
        let mut visited = 0;
        for sky in [true, false] {
            let mut wave = Wave {
                view,
                table: &table,
                sky,
                shift: if sky { 4 } else { 0 },
                old: &self.levels,
                levels: &mut scratch.levels[..],
                queue: &mut scratch.queue[..],
                queued: [0; LIGHT_VOLUME / 64],
                tail: 0,
            };
            for (col, &mask) in columns.iter().enumerate() {
                if mask != 0 {
                    wave.seed(col / W, col % W, mask);
                }
            }
            if !wave.propagate_within_capacity() {
                return Ok(None);
            }
            visited += wave.tail;
        }
        for &index in &changed[..count] {
            self.blocks[index] = view.blocks[index];
        }
        Ok(Some(visited))
    }
}

struct Wave<'a> {
    view: &'a MeshView<'a>,
    table: &'a SceneLightTable,
    sky: bool,
    shift: u8,
    old: &'a [u8],
    levels: &'a mut [u8],
    queue: &'a mut [u32],
    queued: [u64; LIGHT_VOLUME / 64],
    tail: usize,
}

fn point(i: usize) -> (i32, i32, i32) {
    (
        (i / COLUMNS) as i32 + LIGHT_MIN,
        (i / W % W) as i32 + LIGHT_MIN,
        (i % W) as i32 + LIGHT_MIN,
    )
}

fn neighbors(i: usize) -> impl Iterator<Item = (usize, i32)> {
    let x = i / COLUMNS;
    let y = i / W % W;
    let z = i % W;
    [
        (x > 0, i.wrapping_sub(COLUMNS), 0),
        (x + 1 < W, i + COLUMNS, 0),
        (y > 0, i.wrapping_sub(W), -1),
        (y + 1 < W, i + W, 1),
        (z > 0, i.wrapping_sub(1), 0),
        (z + 1 < W, i + 1, 0),
    ]
    .into_iter()
    .filter_map(|(inside, j, dy)| inside.then_some((j, dy)))
}

impl Wave<'_> {
    fn cell(&self, i: usize) -> SceneLightCell {
        let (x, y, z) = point(i);
        self.table.get(self.view.block(x, y, z))
    }

    fn level(&self, i: usize) -> u8 {
        self.levels[i] >> self.shift & 15
    }
    fn put(&mut self, i: usize, level: u8) {
        self.levels[i] = (self.levels[i] & !(15 << self.shift)) | (level << self.shift);
    }
    fn pending(&self, i: usize) -> bool {
        self.queued[i / 64] & (1 << (i % 64)) != 0
    }
    fn push(&mut self, i: usize) {
        self.queued[i / 64] |= 1 << (i % 64);
        self.queue[self.tail] = i as u32;
        self.tail += 1;
    }

    fn seed(&mut self, x: usize, z: usize, mask: u64) {
        let height = self.view.height(x as i32 + LIGHT_MIN, z as i32 + LIGHT_MIN);
        let mut sun = false;
        let mut above = SceneLightCell::default();
        for y in (0..W).rev() {
            let i = (x * W + y) * W + z;
            let changed = mask & (1 << y) != 0;
            if self.sky {
                let cell = self.cell(i);
                sun = cell.sunlit(above, sun, y as i32 + LIGHT_MIN, height);
                above = cell;
                if !changed && (self.level(i) == 15) == sun {
                    continue;
                }
                self.put(i, if sun { 15 } else { 0 });
            } else {
                if !changed {
                    continue;
                }
                self.put(i, self.cell(i).emission);
            }
            self.push(i);
        }
    }

    fn propagate_within_capacity(&mut self) -> bool {
        // Old paths lose exactly one level per edge. Clear every possible
        // dependent, retaining its own emission. Direct sky changes were
        // seeded explicitly, so a dependent can never be direct.
        let mut head = 0;
        while head < self.tail {
            let i = self.queue[head] as usize;
            head += 1;
            let prior = self.old[i] >> self.shift & 15;
            if prior <= 1 {
                continue;
            }
            for (j, _) in neighbors(i) {
                if !self.pending(j) && self.level(j) == prior - 1 {
                    self.put(j, if self.sky { 0 } else { self.cell(j).emission });
                    self.push(j);
                }
            }
        }

        // Pull surviving boundary light into the cleared region. Push any
        // resulting improvements outwards, including across newly open faces.
        let cleared = self.tail;
        head = 0;
        while head < self.tail {
            let i = self.queue[head] as usize;
            self.queued[i / 64] &= !(1 << (i % 64));
            let cell = self.cell(i);
            let mut level = self.level(i);
            if head < cleared && level < 14 {
                for (j, dy) in neighbors(i) {
                    let next = self.level(j).saturating_sub(1);
                    if next > level && self.cell(j).allows(cell, -dy, self.sky) {
                        level = next;
                    }
                }
                self.put(i, level);
            }
            head += 1;
            if level <= 1 {
                continue;
            }
            for (j, dy) in neighbors(i) {
                if level - 1 > self.level(j) && cell.allows(self.cell(j), dy, self.sky) {
                    self.put(j, level - 1);
                    if !self.pending(j) {
                        // A heavily overlapping edit may enqueue a cell more
                        // than once. Rebuild before exceeding fixed scratch.
                        if self.tail == self.queue.len() {
                            return false;
                        }
                        self.push(j);
                    }
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
