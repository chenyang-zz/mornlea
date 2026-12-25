//! Exact relighting of a retained 3x3x3 section neighborhood.
//! Only sky sources can have level 15 in the high nibble. A changed column
//! can therefore recover the old direct mask from the prior light itself.

use super::{KernelError, MeshScratch, MeshView};
use crate::input::MAX_REGISTRY_ENTRIES;
use crate::light::{
    LIGHT_MIN, LIGHT_SIDE as W, LIGHT_VOLUME, SceneLightCell, SceneLightTable, build_scene_light,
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
    fn edits(
        &self,
        view: &MeshView<'_>,
        dirty_cols: &mut [(u8, u8, u64); MAX_EDITS],
        changed: &mut [usize; MAX_EDITS],
    ) -> Option<(usize, usize)> {
        if self.origin != Some(view.section_origin_y) {
            return None;
        }
        let mut count = 0;
        let mut dirty_len = 0;
        let mut push_dirty = |x: u8, z: u8, bit: u64| {
            for slot in &mut dirty_cols[..dirty_len] {
                if slot.0 == x && slot.1 == z {
                    slot.2 |= bit;
                    return;
                }
            }
            dirty_cols[dirty_len] = (x, z, bit);
            dirty_len += 1;
        };
        for section in 0..27 {
            let base = section * 4096;
            let old_sec = &self.blocks[base..base + 4096];
            let new_sec = &view.blocks[base..base + 4096];
            if old_sec == new_sec {
                continue;
            }
            let sec_x = (section / 9) * 16;
            let sec_y = (section / 3 % 3) * 16;
            let sec_z = (section % 3) * 16;
            for (span, (old, new)) in old_sec
                .chunks_exact(64)
                .zip(new_sec.chunks_exact(64))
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
                    let local = span * 64 + offset;
                    changed[count - 1] = base + local;
                    let x = sec_x + (local & 15);
                    let y = sec_y + ((local >> 8) & 15);
                    let z = sec_z + ((local >> 4) & 15);
                    push_dirty(x as u8, z as u8, 1_u64 << y);
                }
            }
        }
        let blocks = count;
        for col in 0..9 {
            let present = view.heights_present[col];
            if present == self.present[col] && (!present || self.heights[col] == view.heights[col])
            {
                continue;
            }
            let col_x = (col / 3) * 16;
            let col_z = (col % 3) * 16;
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
                let x = col_x + (cell % 16);
                let z = col_z + (cell / 16);
                push_dirty(x as u8, z as u8, HEIGHT_CHANGED);
            }
        }
        Some((blocks, dirty_len))
    }

    fn relight(
        &mut self,
        view: &MeshView<'_>,
        scratch: &mut MeshScratch,
    ) -> Result<Option<usize>, KernelError> {
        let mut dirty_cols = [(0_u8, 0_u8, 0_u64); MAX_EDITS];
        let mut changed = [0; MAX_EDITS];
        let Some((count, dirty_len)) = self.edits(view, &mut dirty_cols, &mut changed) else {
            return Ok(None);
        };
        scratch.levels.copy_from_slice(&self.levels);
        if dirty_len == 0 {
            return Ok(Some(0));
        }
        let table = SceneLightTable::new(view)?;
        let mut queued = [0_u64; LIGHT_VOLUME / 64];
        let mut visited = 0;
        for sky in [true, false] {
            let shift = if sky { 4 } else { 0 };
            let mut wave = Wave {
                blocks: view.blocks,
                heights_present: view.heights_present,
                heights: view.heights,
                origin_y: view.section_origin_y,
                table: &table,
                sky,
                shift,
                old: &self.levels,
                levels: &mut scratch.levels[..],
                queue: &mut scratch.queue[..],
                queued: &mut queued,
                tail: 0,
            };
            for &(x, z, mask) in &dirty_cols[..dirty_len] {
                wave.seed(usize::from(x), usize::from(z), mask);
            }
            if !wave.propagate_within_capacity() {
                return Ok(None);
            }
            let tail = wave.tail;
            debug_assert!(wave.queued.iter().all(|&w| w == 0));
            let keep_mask = !(0x0f_u8 << shift);
            let write_mask = 0x0f_u8 << shift;
            for &entry in &scratch.queue[..tail] {
                let i = level_index_of(entry);
                self.levels[i] = (self.levels[i] & keep_mask) | (scratch.levels[i] & write_mask);
            }
            visited += tail;
        }
        for &index in &changed[..count] {
            self.blocks[index] = view.blocks[index];
        }
        Ok(Some(visited))
    }
}

const BLOCK_MASK_48: u64 = (1_u64 << W) - 1;

#[inline]
const fn pack_xyz(x: usize, y: usize, z: usize) -> u32 {
    ((x as u32) << 12) | ((y as u32) << 6) | (z as u32)
}

#[inline]
const fn unpack_xyz(entry: u32) -> (usize, usize, usize) {
    (
        (entry >> 12) as usize,
        ((entry >> 6) & 63) as usize,
        (entry & 63) as usize,
    )
}

#[inline]
const fn level_index(x: usize, y: usize, z: usize) -> usize {
    (x * W + y) * W + z
}

#[inline]
const fn level_index_of(entry: u32) -> usize {
    let (x, y, z) = unpack_xyz(entry);
    level_index(x, y, z)
}

struct Wave<'a> {
    blocks: &'a [u16; LIGHT_VOLUME],
    heights_present: &'a [bool; 9],
    heights: &'a [[i16; 256]; 9],
    origin_y: i32,
    table: &'a SceneLightTable,
    sky: bool,
    shift: u8,
    old: &'a [u8],
    levels: &'a mut [u8],
    queue: &'a mut [u32],
    queued: &'a mut [u64; LIGHT_VOLUME / 64],
    tail: usize,
}

#[cfg(test)]
fn point(i: usize) -> (i32, i32, i32) {
    (
        (i / COLUMNS) as i32 + LIGHT_MIN,
        (i / W % W) as i32 + LIGHT_MIN,
        (i % W) as i32 + LIGHT_MIN,
    )
}

impl Wave<'_> {
    #[inline]
    fn cell(&self, x: usize, y: usize, z: usize) -> SceneLightCell {
        self.table
            .get(self.blocks[SceneLightTable::block_index(x, y, z)])
    }

    #[inline]
    fn height(&self, x: usize, z: usize) -> i32 {
        let col = (x / 16) * 3 + (z / 16);
        if !self.heights_present[col] {
            return i32::MAX;
        }
        i32::from(self.heights[col][((z & 15) << 4) | (x & 15)]).saturating_sub(self.origin_y)
    }

    #[inline]
    fn level(&self, i: usize) -> u8 {
        self.levels[i] >> self.shift & 15
    }

    #[inline]
    fn put(&mut self, i: usize, level: u8) {
        self.levels[i] = (self.levels[i] & !(15 << self.shift)) | (level << self.shift);
    }

    #[inline]
    fn pending(&self, i: usize) -> bool {
        self.queued[i / 64] & (1 << (i % 64)) != 0
    }

    #[inline]
    fn push(&mut self, i: usize, entry: u32) {
        self.queued[i / 64] |= 1 << (i % 64);
        self.queue[self.tail] = entry;
        self.tail += 1;
    }

    fn seed(&mut self, x: usize, z: usize, mask: u64) {
        if !self.sky {
            let mut bits = mask & BLOCK_MASK_48;
            while bits != 0 {
                let y = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let i = level_index(x, y, z);
                self.put(i, self.cell(x, y, z).emission());
                self.push(i, pack_xyz(x, y, z));
            }
            return;
        }
        let height = self.height(x, z);
        let mut sun = false;
        let mut above = SceneLightCell::default();
        for y in (0..W).rev() {
            let i = level_index(x, y, z);
            let changed = mask & (1 << y) != 0;
            let cell = self.cell(x, y, z);
            sun = cell.sunlit(above, sun, y as i32 + LIGHT_MIN, height);
            above = cell;
            if !changed && (self.level(i) == 15) == sun {
                continue;
            }
            self.put(i, if sun { 15 } else { 0 });
            self.push(i, pack_xyz(x, y, z));
        }
    }

    fn propagate_within_capacity(&mut self) -> bool {
        let mut head = 0;
        while head < self.tail {
            let entry = self.queue[head];
            head += 1;
            let (x, y, z) = unpack_xyz(entry);
            let i = level_index(x, y, z);
            let prior = self.old[i] >> self.shift & 15;
            if prior <= 1 {
                continue;
            }
            macro_rules! clear_neighbor {
                ($nx:expr, $ny:expr, $nz:expr, $j:expr) => {{
                    let j = $j;
                    if !self.pending(j) && self.level(j) == prior - 1 {
                        let value = if self.sky {
                            0
                        } else {
                            self.cell($nx, $ny, $nz).emission()
                        };
                        self.put(j, value);
                        self.push(j, pack_xyz($nx, $ny, $nz));
                    }
                }};
            }
            if x > 0 {
                clear_neighbor!(x - 1, y, z, i - COLUMNS);
            }
            if x + 1 < W {
                clear_neighbor!(x + 1, y, z, i + COLUMNS);
            }
            if y > 0 {
                clear_neighbor!(x, y - 1, z, i - W);
            }
            if y + 1 < W {
                clear_neighbor!(x, y + 1, z, i + W);
            }
            if z > 0 {
                clear_neighbor!(x, y, z - 1, i - 1);
            }
            if z + 1 < W {
                clear_neighbor!(x, y, z + 1, i + 1);
            }
        }

        let cleared = self.tail;
        head = 0;
        while head < self.tail {
            let entry = self.queue[head];
            let (x, y, z) = unpack_xyz(entry);
            let i = level_index(x, y, z);
            self.queued[i / 64] &= !(1 << (i % 64));
            let cell = self.cell(x, y, z);
            let mut level = self.level(i);
            if head < cleared && level < 14 {
                macro_rules! pull_neighbor {
                    ($nx:expr, $ny:expr, $nz:expr, $j:expr, $dy:expr) => {{
                        let next = self.level($j).saturating_sub(1);
                        if next > level && self.cell($nx, $ny, $nz).allows(cell, -$dy, self.sky) {
                            level = next;
                        }
                    }};
                }
                if x > 0 {
                    pull_neighbor!(x - 1, y, z, i - COLUMNS, 0);
                }
                if x + 1 < W {
                    pull_neighbor!(x + 1, y, z, i + COLUMNS, 0);
                }
                if y > 0 {
                    pull_neighbor!(x, y - 1, z, i - W, -1);
                }
                if y + 1 < W {
                    pull_neighbor!(x, y + 1, z, i + W, 1);
                }
                if z > 0 {
                    pull_neighbor!(x, y, z - 1, i - 1, 0);
                }
                if z + 1 < W {
                    pull_neighbor!(x, y, z + 1, i + 1, 0);
                }
                self.put(i, level);
            }
            head += 1;
            if level <= 1 {
                continue;
            }
            macro_rules! push_neighbor {
                ($nx:expr, $ny:expr, $nz:expr, $j:expr, $dy:expr) => {{
                    let j = $j;
                    if level - 1 > self.level(j)
                        && cell.allows(self.cell($nx, $ny, $nz), $dy, self.sky)
                    {
                        self.put(j, level - 1);
                        if !self.pending(j) {
                            if self.tail == self.queue.len() {
                                return false;
                            }
                            self.push(j, pack_xyz($nx, $ny, $nz));
                        }
                    }
                }};
            }
            if x > 0 {
                push_neighbor!(x - 1, y, z, i - COLUMNS, 0);
            }
            if x + 1 < W {
                push_neighbor!(x + 1, y, z, i + COLUMNS, 0);
            }
            if y > 0 {
                push_neighbor!(x, y - 1, z, i - W, -1);
            }
            if y + 1 < W {
                push_neighbor!(x, y + 1, z, i + W, 1);
            }
            if z > 0 {
                push_neighbor!(x, y, z - 1, i - 1, 0);
            }
            if z + 1 < W {
                push_neighbor!(x, y, z + 1, i + 1, 0);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
