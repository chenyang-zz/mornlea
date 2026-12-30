//! Contracts for persistent and incremental chunk sky/block light fields.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use super::KernelError;

pub const LIGHT_MIN_Y: i32 = -64;
pub const LIGHT_MAX_Y: i32 = 320;
pub const LIGHT_SECTIONS_PER_CHUNK: usize = 24;
pub const LIGHT_MAX_LEVEL: u8 = 15;

const EMISSION_MASK: u8 = 0x0F;
const OPAQUE_BIT: u8 = 1 << 4;
const DIRECT_SKY_BIT: u8 = 1 << 6;

/// Packed optical properties for one block state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LightOpticalCell(u8);

impl LightOpticalCell {
    pub const TRANSPARENT: Self = Self(0);

    pub const fn new(
        emission: u8,
        opaque: bool,
        block_attenuation: u8,
        blocks_direct_sky: bool,
    ) -> Result<Self, KernelError> {
        if emission > LIGHT_MAX_LEVEL {
            return Err(KernelError::EmissionOutOfRange);
        }
        if block_attenuation > 1 {
            return Err(KernelError::InvalidRegistry);
        }
        let bits = emission
            | if opaque { OPAQUE_BIT } else { 0 }
            | (block_attenuation << 5)
            | if blocks_direct_sky { DIRECT_SKY_BIT } else { 0 };
        Ok(Self(bits))
    }

    #[inline]
    pub const fn emission(self) -> u8 {
        self.0 & EMISSION_MASK
    }

    #[inline]
    pub const fn is_opaque(self) -> bool {
        (self.0 & OPAQUE_BIT) != 0
    }

    #[inline]
    pub const fn block_step_cost(self) -> u8 {
        1 + ((self.0 >> 5) & 1)
    }

    #[inline]
    pub const fn blocks_direct_sky(self) -> bool {
        (self.0 & DIRECT_SKY_BIT) != 0
    }

    #[inline]
    pub const fn differs(self, other: Self) -> bool {
        self.0 != other.0
    }

    #[inline]
    pub(crate) const fn raw(self) -> u8 {
        self.0
    }

    #[inline]
    pub(crate) const fn from_raw(raw: u8) -> Self {
        Self(raw)
    }
}

/// Dense lookup table mapping block state IDs to [`LightOpticalCell`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LightOpticalTable {
    cells: Box<[LightOpticalCell]>,
}

impl LightOpticalTable {
    pub fn try_new(cells: Vec<LightOpticalCell>) -> Result<Self, KernelError> {
        if cells.is_empty() || cells.len() > usize::from(u16::MAX) + 1 {
            return Err(KernelError::InvalidRegistry);
        }
        Ok(Self {
            cells: cells.into_boxed_slice(),
        })
    }

    #[inline]
    pub fn get(&self, block: u16) -> LightOpticalCell {
        self.cells
            .get(usize::from(block))
            .copied()
            .unwrap_or(LightOpticalCell::TRANSPARENT)
    }

    #[inline]
    pub fn differs(&self, old: u16, new: u16) -> bool {
        self.get(old).differs(self.get(new))
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
}

/// Packed sky (high nibble) and block (low nibble) light for one 16x16x16 section.
///
/// Cell index order is `((y & 15) << 8) | ((z & 15) << 4) | (x & 15)`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LightSection {
    Uniform(u8),
    Dense(Box<[u8; 4096]>),
}

impl LightSection {
    #[inline]
    pub const fn uniform(packed: u8) -> Self {
        Self::Uniform(packed)
    }

    /// Compacts `values` into [`Self::Uniform`] when all 4096 cells share one value.
    pub fn from_array(values: Box<[u8; 4096]>) -> Self {
        let first = values[0];
        if values.iter().all(|&v| v == first) {
            Self::Uniform(first)
        } else {
            Self::Dense(values)
        }
    }

    pub fn to_array(&self) -> Box<[u8; 4096]> {
        match self {
            Self::Uniform(value) => Box::new([*value; 4096]),
            Self::Dense(values) => values.clone(),
        }
    }

    #[inline]
    pub fn packed(&self, cell: usize) -> u8 {
        match self {
            Self::Uniform(value) => *value,
            Self::Dense(values) => values[cell],
        }
    }

    #[inline]
    pub fn sky(&self, cell: usize) -> u8 {
        self.packed(cell) >> 4
    }

    #[inline]
    pub fn block(&self, cell: usize) -> u8 {
        self.packed(cell) & 0x0F
    }
}

/// Full-height persistent light storage for one 16x384x16 chunk column.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChunkLightColumn {
    sections: [Arc<LightSection>; LIGHT_SECTIONS_PER_CHUNK],
    sky_sources: [i16; 256],
}

impl ChunkLightColumn {
    pub fn new(
        sections: [Arc<LightSection>; LIGHT_SECTIONS_PER_CHUNK],
        sky_sources: [i16; 256],
    ) -> Self {
        Self {
            sections,
            sky_sources,
        }
    }

    pub fn uniform(packed: u8, sky_source: i16) -> Self {
        let shared = Arc::new(LightSection::Uniform(packed));
        Self {
            sections: std::array::from_fn(|_| Arc::clone(&shared)),
            sky_sources: [sky_source; 256],
        }
    }

    #[inline]
    pub fn sky_light(&self, x: i32, y: i32, z: i32) -> u8 {
        if !(LIGHT_MIN_Y..LIGHT_MAX_Y).contains(&y) {
            return 0;
        }
        let section = ((y - LIGHT_MIN_Y) >> 4) as usize;
        let cell = (((y & 15) as usize) << 8) | (((z & 15) as usize) << 4) | ((x & 15) as usize);
        self.sections[section].sky(cell)
    }

    #[inline]
    pub fn block_light(&self, x: i32, y: i32, z: i32) -> u8 {
        if !(LIGHT_MIN_Y..LIGHT_MAX_Y).contains(&y) {
            return 0;
        }
        let section = ((y - LIGHT_MIN_Y) >> 4) as usize;
        let cell = (((y & 15) as usize) << 8) | (((z & 15) as usize) << 4) | ((x & 15) as usize);
        self.sections[section].block(cell)
    }

    #[inline]
    pub fn can_see_sky(&self, x: i32, y: i32, z: i32, has_skylight: bool) -> bool {
        if !has_skylight || y < LIGHT_MIN_Y {
            return false;
        }
        if y >= LIGHT_MAX_Y {
            return true;
        }
        let col = (((z & 15) as usize) << 4) | ((x & 15) as usize);
        y >= i32::from(self.sky_sources[col])
    }

    #[inline]
    pub fn sky_source(&self, lx: usize, lz: usize) -> i16 {
        self.sky_sources[(lz << 4) | lx]
    }

    #[inline]
    pub fn set_sky_source(&mut self, lx: usize, lz: usize, y: i16) {
        self.sky_sources[(lz << 4) | lx] = y;
    }

    #[inline]
    pub fn section(&self, s: usize) -> &Arc<LightSection> {
        &self.sections[s]
    }

    #[inline]
    pub fn set_section(&mut self, s: usize, section: Arc<LightSection>) {
        self.sections[s] = section;
    }
}

#[derive(Debug)]
pub(crate) struct RelightSlot {
    pub(crate) key: (i32, usize, i32),
    pub(crate) base: Arc<LightSection>,
    pub(crate) dirty: Option<Box<[u8; 4096]>>,
    pub(crate) has_emitters: u8,
    pub(crate) uniform_opt: u8,
}

/// Reusable scratch buffers for initial chunk lighting and incremental relighting.
///
/// Capacity caps bound peak retention after large edits, and transient section
/// handles are always cleared before returning so world `Arc<LightSection>` values
/// remain uniquely owned.
#[derive(Debug)]
pub struct LightFieldScratch {
    pub(crate) cells: Vec<LightOpticalCell>,
    pub(crate) light: Vec<u8>,
    pub(crate) chunk_buckets: [Vec<u32>; 14],
    pub(crate) away: Vec<u8>,
    pub(crate) sky_lowest: Vec<i16>,
    pub(crate) section_buf: Vec<u16>,
    pub(crate) decrease: VecDeque<([i32; 3], u8)>,
    pub(crate) cleared: Vec<[i32; 3]>,
    pub(crate) increase: [Vec<([i32; 3], u8)>; 14],
    pub(crate) sky_seeds: Vec<[i32; 3]>,
    pub(crate) unique_columns: Vec<(i32, i32)>,
    pub(crate) slots: Vec<RelightSlot>,
    pub(crate) slot_index: HashMap<(i32, usize, i32), u32>,
}

impl Default for LightFieldScratch {
    fn default() -> Self {
        Self::new()
    }
}

impl LightFieldScratch {
    pub fn new() -> Self {
        Self {
            cells: Vec::new(),
            light: Vec::new(),
            chunk_buckets: std::array::from_fn(|_| Vec::new()),
            away: Vec::new(),
            sky_lowest: Vec::new(),
            section_buf: Vec::new(),
            decrease: VecDeque::new(),
            cleared: Vec::new(),
            increase: std::array::from_fn(|_| Vec::new()),
            sky_seeds: Vec::new(),
            unique_columns: Vec::new(),
            slots: Vec::new(),
            slot_index: HashMap::new(),
        }
    }

    pub(crate) fn clear_chunk_buckets(&mut self) {
        const MAX_BUCKET_CAP: usize = 8_192;
        for bucket in &mut self.chunk_buckets {
            bucket.clear();
            if bucket.capacity() > MAX_BUCKET_CAP {
                bucket.shrink_to(MAX_BUCKET_CAP);
            }
        }
    }

    pub(crate) fn clear_relight_queues(&mut self) {
        const MAX_QUEUE_CAP: usize = 16_384;
        const MAX_BUCKET_CAP: usize = 4_096;
        self.decrease.clear();
        if self.decrease.capacity() > MAX_QUEUE_CAP {
            self.decrease.shrink_to(MAX_QUEUE_CAP);
        }
        self.cleared.clear();
        if self.cleared.capacity() > MAX_QUEUE_CAP {
            self.cleared.shrink_to(MAX_QUEUE_CAP);
        }
        for bucket in &mut self.increase {
            bucket.clear();
            if bucket.capacity() > MAX_BUCKET_CAP {
                bucket.shrink_to(MAX_BUCKET_CAP);
            }
        }
    }

    pub(crate) fn clear_relight_all(&mut self) {
        const MAX_VEC_CAP: usize = 16_384;
        const MAX_SLOTS_CAP: usize = 256;
        const MAX_INDEX_CAP: usize = 512;
        self.clear_relight_queues();
        self.sky_seeds.clear();
        if self.sky_seeds.capacity() > MAX_VEC_CAP {
            self.sky_seeds.shrink_to(MAX_VEC_CAP);
        }
        self.unique_columns.clear();
        if self.unique_columns.capacity() > MAX_VEC_CAP {
            self.unique_columns.shrink_to(MAX_VEC_CAP);
        }
        self.slots.clear();
        if self.slots.capacity() > MAX_SLOTS_CAP {
            self.slots.shrink_to(MAX_SLOTS_CAP);
        }
        self.slot_index.clear();
        if self.slot_index.capacity() > MAX_INDEX_CAP {
            self.slot_index.shrink_to(MAX_INDEX_CAP);
        }
    }
}

/// Read-only block view required for initial 3x3 chunk lighting and column sky scans.
pub trait LightBlockAccess {
    fn chunk_present(&self, cx: i32, cz: i32) -> bool;
    fn section_uniform_block(&self, cx: i32, cz: i32, section: usize) -> Option<u16>;
    fn section_has_emitters(&self, cx: i32, cz: i32, section: usize) -> bool;
    /// Highest world Y holding a non-air block in `(cx, cz, lx, lz)`, or `-65` if empty.
    fn highest_non_air(&self, cx: i32, cz: i32, lx: usize, lz: usize) -> i32;
    fn block_at(&self, cx: i32, cz: i32, section: usize, cell: usize) -> u16;
    fn fill_section_blocks(&self, cx: i32, cz: i32, section: usize, dst: &mut [u16; 4096]);
}

/// Mutable light storage layered over [`LightBlockAccess`] for incremental relighting.
pub trait LightWorldAccess: LightBlockAccess {
    fn chunk_light(&self, cx: i32, cz: i32) -> Option<&ChunkLightColumn>;
    fn chunk_light_mut(&mut self, cx: i32, cz: i32) -> Option<&mut ChunkLightColumn>;
}
