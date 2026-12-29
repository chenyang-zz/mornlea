use crate::preparation::near::SectionSummary;
use domain::{BIOMES_PER_SECTION, BLOCKS_PER_SECTION, BiomeSection, PalettedSection};
use engine::native::contracts::MeshRegistry;
use std::fmt;
use std::sync::{Arc, OnceLock, Weak};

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

pub(super) fn same_external_optics(old: u16, new: u16) -> bool {
    old == new || (is_full_opaque_non_emitter(old) && is_full_opaque_non_emitter(new))
}

fn is_full_opaque_non_emitter(block: u16) -> bool {
    world::is_block_opaque(block)
        && world::block_emission(block) == 0
        && !matches!(
            block,
            domain::blocks::BARRIER | domain::blocks::FARMLAND_DRY | domain::blocks::FARMLAND_WET
        )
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
