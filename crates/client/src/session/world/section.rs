use crate::ClientError;
use crate::preparation::near::SectionSummary;
use domain::{
    BIOMES_PER_SECTION, BLOCKS_PER_SECTION, BiomeSection, ChunkPos, Dimension, PalettedSection,
};
use engine::native::contracts::{MeshModel, MeshRegistry};
use protocol::MIN_Y;
use std::fmt;
use std::sync::{Arc, OnceLock, Weak};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SectionRevisions {
    pub(super) center_mesh: [u64; 24],
    pub(super) neighbor_window: [u64; 24],
}

impl SectionRevisions {
    pub(super) fn uniform(revision: u64) -> Self {
        Self {
            center_mesh: [revision; 24],
            neighbor_window: [revision; 24],
        }
    }

    pub(super) fn record_local_edit(&mut self, section: usize, revision: u64) {
        self.center_mesh[section] = revision;
    }

    pub(super) fn record_optical_edit(&mut self, section: usize, revision: u64) {
        let lo = section.saturating_sub(1);
        let hi = (section + 1).min(23);
        self.center_mesh[lo..=hi].fill(revision);
        self.neighbor_window[lo..=hi].fill(revision);
    }

    pub(super) fn record_sky_shift(&mut self, section: usize, revision: u64) {
        self.center_mesh[section] = revision;
        self.neighbor_window[section] = revision;
    }
}

fn is_full_opaque_non_emitter(block: u16) -> bool {
    world::is_block_opaque(block)
        && world::block_emission(block) == 0
        && !matches!(
            block,
            domain::blocks::BARRIER | domain::blocks::FARMLAND_DRY | domain::blocks::FARMLAND_WET
        )
}

pub(super) fn same_external_optics(old: u16, new: u16) -> bool {
    old == new || (is_full_opaque_non_emitter(old) && is_full_opaque_non_emitter(new))
}

pub(super) fn surface_section_mask(heights: &[i16; 256]) -> u32 {
    let mut mask = 0u32;
    for &height in heights {
        let section = (i32::from(height) - MIN_Y).div_euclid(16);
        if (0..24).contains(&section) {
            mask |= 1u32 << section;
        }
    }
    mask
}

pub(super) fn column_heights(sections: &[Arc<ConfirmedSection>; 24]) -> ([i16; 256], u32) {
    let top_end = (0..24)
        .rev()
        .find(|&si| sections[si].blocks.as_single() != Some(0))
        .map_or(MIN_Y, |si| MIN_Y + ((si + 1) * 16) as i32);
    let heights = if top_end == MIN_Y {
        [(MIN_Y - 1) as i16; 256]
    } else {
        std::array::from_fn(|column| column_top(sections, column, top_end))
    };
    let surface_sections = surface_section_mask(&heights);
    (heights, surface_sections)
}

pub(super) fn mesh_columns(
    dimension: Dimension,
    chunk: ChunkPos,
) -> Result<[(u8, i64, i64); 9], ClientError> {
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

pub(super) fn column_top(sections: &[Arc<ConfirmedSection>; 24], column: usize, end: i32) -> i16 {
    if end <= MIN_Y {
        return (MIN_Y - 1) as i16;
    }
    let top_rel = (end - MIN_Y) as usize - 1;
    let top_si = top_rel / 16;
    for si in (0..=top_si).rev() {
        let max_ly = if si == top_si { top_rel % 16 } else { 15 };
        match sections[si].blocks.as_single() {
            Some(0) => continue,
            Some(_) => return (MIN_Y + (si * 16 + max_ly) as i32) as i16,
            None => {
                for ly in (0..=max_ly).rev() {
                    let index = ly * 256 + column;
                    if sections[si]
                        .blocks
                        .block_at(index)
                        .expect("checked section")
                        != 0
                    {
                        return (MIN_Y + (si * 16 + ly) as i32) as i16;
                    }
                }
            }
        }
    }
    (MIN_Y - 1) as i16
}

pub(super) struct ConfirmedSection {
    pub(super) blocks: PalettedSection,
    pub(super) has_fluid: bool,
    cached_summary: OnceLock<(Weak<MeshRegistry>, SectionSummary)>,
}

impl ConfirmedSection {
    pub(super) fn new(blocks: PalettedSection) -> Self {
        let has_fluid = blocks.as_single().is_some_and(world::is_water)
            || blocks
                .as_indexed()
                .is_some_and(|(_, p, _)| p.iter().copied().any(world::is_water))
            || blocks.as_direct().is_some_and(|words| {
                words
                    .iter()
                    .copied()
                    .any(|w| (0..4).any(|l| world::is_water(((w >> (l * 15)) & 0x7fff) as u16)))
            });
        Self {
            blocks,
            has_fluid,
            cached_summary: OnceLock::new(),
        }
    }

    pub(super) fn summary(&self, cells: &[u16], registry: &Arc<MeshRegistry>) -> SectionSummary {
        let classify = || match self.blocks.as_single() {
            Some(id) => SectionSummary::from_block(id, registry),
            None => SectionSummary::from_sections(cells, registry),
        };
        let (owner, summary) = self
            .cached_summary
            .get_or_init(|| (Arc::downgrade(registry), classify()));
        if owner.as_ptr() == Arc::as_ptr(registry) {
            *summary
        } else {
            classify()
        }
    }
}

impl PartialEq for ConfirmedSection {
    fn eq(&self, other: &Self) -> bool {
        self.blocks == other.blocks
    }
}

impl fmt::Debug for ConfirmedSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.blocks.fmt(f)
    }
}

pub(super) fn section_bytes(section: &PalettedSection) -> usize {
    let dynamic = if let Some((_, palette, words)) = section.as_indexed() {
        std::mem::size_of_val(palette) + std::mem::size_of_val(words)
    } else if let Some(words) = section.as_direct() {
        std::mem::size_of_val(words)
    } else {
        0
    };
    std::mem::size_of::<ConfirmedSection>() + 2 * std::mem::size_of::<usize>() + dynamic
}

pub(super) fn biome_section_bytes(biome: &BiomeSection) -> usize {
    if biome.as_dense().is_some() {
        BIOMES_PER_SECTION
    } else {
        0
    }
}

pub(super) fn predicted_break_block(old: u16, air: u16) -> u16 {
    if domain::blocks::state_of(old).is_some_and(domain::blocks::BlockState::is_waterlogged) {
        domain::blocks::WATER_SOURCE
    } else {
        air
    }
}

pub(super) fn unpack_section(source: &PalettedSection, cells: &mut [u16]) {
    debug_assert_eq!(cells.len(), BLOCKS_PER_SECTION);
    if let Some(id) = source.as_single() {
        cells.fill(id);
    } else if let Some((bits, palette, words)) = source.as_indexed() {
        let mask = (1 << bits) - 1;
        for (out, &word) in cells.chunks_mut(64 / usize::from(bits)).zip(words) {
            let mut word = word;
            for cell in out {
                *cell = palette[(word & mask) as usize];
                word >>= bits;
            }
        }
    } else if let Some(words) = source.as_direct() {
        for (out, &word) in cells.chunks_exact_mut(4).zip(words) {
            for (lane, cell) in out.iter_mut().enumerate() {
                *cell = ((word >> (lane * 15)) & 0x7fff) as u16;
            }
        }
    }
}

pub(super) fn is_enclosed_uniform_solid(
    center: &PalettedSection,
    neighbors: [&PalettedSection; 6],
    registry: &MeshRegistry,
) -> bool {
    let Some(first) = center.as_single() else {
        return false;
    };
    if first == registry.air() || first == registry.barrier() {
        return false;
    }
    let entries = registry.entries();
    let entry_index = |id: u16| -> Option<usize> {
        let idx = usize::from(id);
        if entries.get(idx).is_some_and(|e| e.id == id) {
            Some(idx)
        } else {
            entries.binary_search_by_key(&id, |e| e.id).ok()
        }
    };
    let Some(row) = entry_index(first) else {
        return false;
    };
    if domain::blocks::state_of(first).is_some_and(domain::blocks::BlockState::is_waterlogged) {
        return false;
    }
    let entry = &entries[row];
    if !entry.opaque
        || entry.emission != 0
        || entry.fluid_height != 0
        || entry.block_top_raw != 0
        || entry.model != MeshModel::Default
        || matches!(entry.material[0], 31..=54 | 68 | 164)
    {
        return false;
    }
    let wpr = registry.visibility().len() / entries.len();
    let vis = registry.visibility();
    let base = row * wpr;
    let face_visible = |col: usize| vis[base + (col >> 6)] & (1_u64 << (col & 63)) != 0;
    if face_visible(row) {
        return false;
    }
    let air = registry.air();
    let hides =
        |b: u16| b == first || (b != air && entry_index(b).is_some_and(|col| !face_visible(col)));

    for &neighbor in &neighbors {
        if let Some(single) = neighbor.as_single()
            && !hides(single)
        {
            return false;
        }
    }
    let [below, above, neg_x, pos_x, neg_z, pos_z] = neighbors;
    if below.as_single().is_none()
        && !(15 * 256..16 * 256).all(|idx| below.block_at(idx).is_some_and(hides))
    {
        return false;
    }
    if above.as_single().is_none() && !(0..256).all(|idx| above.block_at(idx).is_some_and(hides)) {
        return false;
    }
    if neg_x.as_single().is_none() {
        for ly in 0..16 {
            for lz in 0..16 {
                if !neg_x.block_at(ly * 256 + lz * 16 + 15).is_some_and(hides) {
                    return false;
                }
            }
        }
    }
    if pos_x.as_single().is_none() {
        for ly in 0..16 {
            for lz in 0..16 {
                if !pos_x.block_at(ly * 256 + lz * 16).is_some_and(hides) {
                    return false;
                }
            }
        }
    }
    if neg_z.as_single().is_none() {
        for ly in 0..16 {
            let row_start = ly * 256 + 15 * 16;
            if !(row_start..row_start + 16).all(|idx| neg_z.block_at(idx).is_some_and(hides)) {
                return false;
            }
        }
    }
    if pos_z.as_single().is_none() {
        for ly in 0..16 {
            let row_start = ly * 256;
            if !(row_start..row_start + 16).all(|idx| pos_z.block_at(idx).is_some_and(hides)) {
                return false;
            }
        }
    }
    true
}
