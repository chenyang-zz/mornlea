use std::sync::Arc;

use domain::blocks::{BlockId, block_id};
use domain::mining::is_snow_layer;

use super::{ReadyChunk, SectionFrequencies};

const ALL_SECTIONS_MASK: u32 = (1u32 << 24) - 1;

#[derive(Clone)]
pub(super) struct RandomTickSectionIndex {
    core_random_counts: [u16; 24],
    core_random_sections: u32,
    snow_ground_counts: [u16; 24],
    snow_ground_sections: u32,
    snow_canopy_counts: [u16; 24],
    snow_canopy_sections: u32,
    snow_layer_counts: [u16; 24],
    snow_layer_sections: u32,
    fluid_counts: [u16; 24],
    fluid_sections: u32,
    fire_counts: [u16; 24],
    fire_sections: u32,
    emitter_counts: [u16; 24],
    emitter_sections: u32,
    surface_section_counts: [u16; 24],
    surface_sections: u32,
}

fn adjust_section_count(
    counts: &mut [u16; 24],
    mask: &mut u32,
    section: usize,
    old: bool,
    new: bool,
) {
    if old == new {
        return;
    }
    if new {
        counts[section] += 1;
        *mask |= 1u32 << section;
    } else {
        counts[section] -= 1;
        if counts[section] == 0 {
            *mask &= !(1u32 << section);
        }
    }
}

fn height_section(y: i32) -> Option<usize> {
    (-64..320).contains(&y).then(|| ((y + 64) >> 4) as usize)
}

impl RandomTickSectionIndex {
    pub(super) fn from_frequencies(frequencies: &[Arc<SectionFrequencies>; 24]) -> Self {
        let mut index = Self {
            core_random_counts: [0; 24],
            core_random_sections: 0,
            snow_ground_counts: [0; 24],
            snow_ground_sections: 0,
            snow_canopy_counts: [0; 24],
            snow_canopy_sections: 0,
            snow_layer_counts: [0; 24],
            snow_layer_sections: 0,
            fluid_counts: [0; 24],
            fluid_sections: 0,
            fire_counts: [0; 24],
            fire_sections: 0,
            emitter_counts: [0; 24],
            emitter_sections: 0,
            surface_section_counts: [0; 24],
            surface_sections: 0,
        };
        for (section, freq) in frequencies.iter().enumerate() {
            let bit = 1u32 << section;
            for (id, &count) in freq.counts.iter().enumerate() {
                if count == 0 {
                    continue;
                }
                let block = id as u16;
                if world::is_core_random_tick_block(block) {
                    index.core_random_counts[section] += count;
                    index.core_random_sections |= bit;
                }
                if world::is_snow_ground_block(block) {
                    index.snow_ground_counts[section] += count;
                    index.snow_ground_sections |= bit;
                }
                if world::is_snow_canopy_block(block) {
                    index.snow_canopy_counts[section] += count;
                    index.snow_canopy_sections |= bit;
                }
                if is_snow_layer(block) {
                    index.snow_layer_counts[section] += count;
                    index.snow_layer_sections |= bit;
                }
                if world::is_fluid(block) {
                    index.fluid_counts[section] += count;
                    index.fluid_sections |= bit;
                }
                if block_id(block) == Some(BlockId::Fire) {
                    index.fire_counts[section] += count;
                    index.fire_sections |= bit;
                }
                if world::block_emission(block) > 0 {
                    index.emitter_counts[section] += count;
                    index.emitter_sections |= bit;
                }
            }
        }
        index
    }

    pub(super) fn update_block(&mut self, section: usize, previous: u16, block: u16) {
        adjust_section_count(
            &mut self.core_random_counts,
            &mut self.core_random_sections,
            section,
            world::is_core_random_tick_block(previous),
            world::is_core_random_tick_block(block),
        );
        adjust_section_count(
            &mut self.snow_ground_counts,
            &mut self.snow_ground_sections,
            section,
            world::is_snow_ground_block(previous),
            world::is_snow_ground_block(block),
        );
        adjust_section_count(
            &mut self.snow_canopy_counts,
            &mut self.snow_canopy_sections,
            section,
            world::is_snow_canopy_block(previous),
            world::is_snow_canopy_block(block),
        );
        adjust_section_count(
            &mut self.snow_layer_counts,
            &mut self.snow_layer_sections,
            section,
            is_snow_layer(previous),
            is_snow_layer(block),
        );
        adjust_section_count(
            &mut self.fluid_counts,
            &mut self.fluid_sections,
            section,
            world::is_fluid(previous),
            world::is_fluid(block),
        );
        adjust_section_count(
            &mut self.fire_counts,
            &mut self.fire_sections,
            section,
            block_id(previous) == Some(BlockId::Fire),
            block_id(block) == Some(BlockId::Fire),
        );
        adjust_section_count(
            &mut self.emitter_counts,
            &mut self.emitter_sections,
            section,
            world::block_emission(previous) > 0,
            world::block_emission(block) > 0,
        );
    }

    pub(super) fn update_height(&mut self, previous: i32, next: i32) {
        let old_section = height_section(previous);
        let new_section = height_section(next);
        if old_section == new_section {
            return;
        }
        if let Some(section) = old_section {
            self.surface_section_counts[section] -= 1;
            if self.surface_section_counts[section] == 0 {
                self.surface_sections &= !(1u32 << section);
            }
        }
        if let Some(section) = new_section {
            self.surface_section_counts[section] += 1;
            self.surface_sections |= 1u32 << section;
        }
    }

    pub(super) fn section_mask(
        &self,
        snow_precip_active: bool,
        section_can_freeze: impl Fn(usize) -> bool,
    ) -> u32 {
        let mut mask = self.core_random_sections;
        let thaw_or_stack = self.snow_layer_sections | (self.snow_layer_sections >> 1);
        mask |= (self.snow_ground_sections | self.snow_canopy_sections) & thaw_or_stack;
        if snow_precip_active {
            let mut candidates = self.snow_ground_sections & self.surface_sections & !mask;
            while candidates != 0 {
                let section = candidates.trailing_zeros() as usize;
                candidates &= candidates - 1;
                if section_can_freeze(section) {
                    mask |= 1u32 << section;
                }
            }
        }
        mask
    }
}

impl ReadyChunk {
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
        section < 24 && (self.random_sections.fluid_sections & (1u32 << section)) != 0
    }

    pub(crate) fn fire_section_mask(&self) -> u32 {
        if !self.estimate_valid {
            return ALL_SECTIONS_MASK;
        }
        self.random_sections.fire_sections
    }

    pub(crate) fn emitter_section_mask(&self) -> u32 {
        if !self.estimate_valid {
            return ALL_SECTIONS_MASK;
        }
        self.random_sections.emitter_sections
    }

    pub(crate) fn section_min_precip_temp_offset_c(&self, section: usize) -> Option<i8> {
        let snapshot = self.base.biomes.get(section)?;
        match snapshot {
            storage::BiomeSnapshot::Single(id) => {
                let profile = world::biome_profile(domain::BiomeId::new(*id).ok()?);
                (profile.precipitation != world::BiomePrecipitation::None)
                    .then_some(profile.temperature_offset_c)
            }
            storage::BiomeSnapshot::Dense(cells) => cells
                .iter()
                .filter_map(|id| {
                    let profile = world::biome_profile(domain::BiomeId::new(*id).ok()?);
                    (profile.precipitation != world::BiomePrecipitation::None)
                        .then_some(profile.temperature_offset_c)
                })
                .min(),
        }
    }

    fn section_and_above_min_precip_temp_offset_c(&self, section: usize) -> Option<i8> {
        match (
            self.section_min_precip_temp_offset_c(section),
            self.section_min_precip_temp_offset_c(section + 1),
        ) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    pub(crate) fn random_tick_section_mask(
        &self,
        snow_precip_active: bool,
        section_can_freeze: impl Fn(usize, i8) -> bool,
    ) -> u32 {
        if !self.estimate_valid {
            return ALL_SECTIONS_MASK;
        }
        self.random_sections
            .section_mask(snow_precip_active, |section| {
                self.section_and_above_min_precip_temp_offset_c(section)
                    .is_some_and(|offset| section_can_freeze(section, offset))
            })
    }
}
