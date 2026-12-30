mod bonus_chest;
pub mod worker;

use domain::{
    BIOMES_PER_CHUNK, BIOMES_PER_SECTION, BLOCKS_PER_SECTION, ChunkPos, Dimension,
    SECTIONS_PER_CHUNK, WorldGenSettings,
};
use engine::native::contracts::world::{WorldgenOp, WorldgenParams};
use engine::native::worldgen::NativeWorldgen;

use super::contracts::{ChunkKey, ServerError};
use storage::{
    BiomeSnapshot, ChestSlot, Chunk, ContainerSnapshot, DropSlot, FurnaceSlot, StorageKind,
};

/// Off-tick generation reuses one dense buffer across both dimensions.
/// Acquisition owns request identities, Ready preparation and publication.
pub struct ChunkGenerator {
    parameters: [WorldgenParams; 2],
    seed: i64,
    bonus_chest: Option<ChunkKey>,
    dense: Box<[u16]>,
    biomes: Box<[u8]>,
}

impl ChunkGenerator {
    pub fn try_new(
        settings: WorldGenSettings,
        spawn_anchor: ChunkPos,
        fluid_enabled: bool,
    ) -> Result<Self, ServerError> {
        let make = |dimension| {
            world::worldgen_params(settings.seed, settings.preset, dimension, fluid_enabled)
                .map_err(|_| ServerError::Internal {
                    invariant: "worldgen parameters",
                })
        };
        let bonus_chest = settings.bonus_chest.then_some(ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: spawn_anchor,
        });
        Ok(Self {
            parameters: [make(Dimension::OVERWORLD)?, make(Dimension::DEPTHS)?],
            seed: settings.seed,
            bonus_chest,
            dense: vec![0; BLOCKS_PER_SECTION * SECTIONS_PER_CHUNK].into_boxed_slice(),
            biomes: vec![0; BIOMES_PER_CHUNK].into_boxed_slice(),
        })
    }

    pub fn parameters(&self, dimension: Dimension) -> &WorldgenParams {
        &self.parameters[usize::from(dimension.get())]
    }

    /// Produces one owned compact chunk without acquiring authoritative state.
    pub fn generate(&mut self, key: ChunkKey) -> Result<Chunk, ServerError> {
        let (used_blocks, used_biomes) = NativeWorldgen
            .generate_chunk_with_biomes(
                &self.parameters[usize::from(key.dimension.get())],
                [key.pos.x(), key.pos.z()],
                &mut self.dense,
                &mut self.biomes,
            )
            .map_err(|_| ServerError::Internal {
                invariant: "worldgen kernel",
            })?;
        if used_blocks != self.dense.len() || used_biomes != self.biomes.len() {
            return Err(ServerError::Internal {
                invariant: "worldgen output length",
            });
        }
        let mut chests = vec![ChestSlot::default(); 16];
        if self.bonus_chest == Some(key)
            && let Some(slot) = bonus_chest::place_bonus_chest(self.seed, key.pos, &mut self.dense)
        {
            chests[0] = slot;
        }
        let (dense_sections, _) = self.dense.as_chunks::<BLOCKS_PER_SECTION>();
        let mut sections = Vec::with_capacity(SECTIONS_PER_CHUNK);
        for dense in dense_sections {
            sections.push(compact_section(dense)?);
        }
        let (dense_biomes, _) = self.biomes.as_chunks::<BIOMES_PER_SECTION>();
        let mut biomes = Vec::with_capacity(SECTIONS_PER_CHUNK);
        for dense in dense_biomes {
            biomes.push(compact_biome_section(dense)?);
        }
        Ok(Chunk {
            sections,
            biomes,
            drops: vec![DropSlot::default(); 32],
            furnaces: vec![FurnaceSlot::default(); 32],
            chests,
        })
    }
}

fn compact_biome_section(dense: &[u8; BIOMES_PER_SECTION]) -> Result<BiomeSnapshot, ServerError> {
    if dense.iter().any(|&id| !domain::registered_biome(id)) {
        return Err(ServerError::Internal {
            invariant: "worldgen biome id",
        });
    }
    if dense[1..].iter().all(|&id| id == dense[0]) {
        return Ok(BiomeSnapshot::Single(dense[0]));
    }
    Ok(BiomeSnapshot::Dense(Box::new(*dense)))
}

fn compact_section(dense: &[u16; BLOCKS_PER_SECTION]) -> Result<ContainerSnapshot, ServerError> {
    if dense.iter().any(|&id| id > 32767) {
        return Err(ServerError::Internal {
            invariant: "worldgen block id",
        });
    }
    if dense.iter().all(|&id| id == dense[0]) {
        return Ok(ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: dense[0],
            palette: Vec::new(),
            packed: Vec::new(),
        });
    }

    let mut palette = Vec::with_capacity(16);
    let mut slots = [0u8; BLOCKS_PER_SECTION];
    let mut offset = 0;
    for run in dense.chunk_by(|a, b| a == b) {
        let id = run[0];
        let slot = match palette.iter().position(|&entry| entry == id) {
            Some(slot) => slot,
            None if palette.len() == 256 => {
                return Ok(ContainerSnapshot {
                    kind: StorageKind::Direct,
                    bits: 15,
                    single: 0,
                    palette: Vec::new(),
                    packed: pack_words(dense, 15),
                });
            }
            None => {
                palette.push(id);
                palette.len() - 1
            }
        };
        slots[offset..offset + run.len()].fill(slot as u8);
        offset += run.len();
    }

    let bits = if palette.len() <= 16 { 4 } else { 8 };
    Ok(ContainerSnapshot {
        kind: StorageKind::Indexed,
        bits,
        single: 0,
        palette,
        packed: pack_words(&slots, bits),
    })
}

fn pack_words<T: Copy + Into<u64>>(values: &[T; BLOCKS_PER_SECTION], bits: u8) -> Vec<u64> {
    values
        .chunks_exact(64 / usize::from(bits))
        .map(|cells| {
            cells
                .iter()
                .rev()
                .fold(0, |word, &value| (word << bits) | value.into())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_chunks_preserve_every_block_when_reusing_the_generator() {
        use domain::{BiomeId, ChunkPos};

        let mut generator = ChunkGenerator::try_new(
            WorldGenSettings::with_defaults(0x005E_ED19_537A),
            ChunkPos::new(0, 0),
            true,
        )
        .unwrap();
        let mut dense = vec![0; BLOCKS_PER_SECTION * SECTIONS_PER_CHUNK];
        let mut dense_biomes = vec![0; BIOMES_PER_CHUNK];
        for (dimension, x, z) in [
            (Dimension::OVERWORLD, -1, 0),
            (Dimension::DEPTHS, 0, -1),
            (Dimension::OVERWORLD, 0, 0),
        ] {
            let key = ChunkKey {
                dimension,
                pos: ChunkPos::new(x, z),
            };
            let chunk = generator.generate(key).unwrap();
            let (used_blocks, used_biomes) = NativeWorldgen
                .generate_chunk_with_biomes(
                    generator.parameters(dimension),
                    [x, z],
                    &mut dense,
                    &mut dense_biomes,
                )
                .unwrap();
            assert_eq!(used_blocks, dense.len());
            assert_eq!(used_biomes, dense_biomes.len());
            assert_eq!(chunk.sections.len(), SECTIONS_PER_CHUNK);
            assert_eq!(chunk.biomes.len(), SECTIONS_PER_CHUNK);
            for (section, blocks) in chunk
                .sections
                .iter()
                .zip(dense.chunks_exact(BLOCKS_PER_SECTION))
            {
                let view = storage::checked_section(section).unwrap();
                for (index, &block) in blocks.iter().enumerate() {
                    assert_eq!(view.block_at(index), Some(block), "{key:?}, cell {index}");
                }
            }
            for (section_index, (biome_section, expected)) in chunk
                .biomes
                .iter()
                .zip(dense_biomes.chunks_exact(BIOMES_PER_SECTION))
                .enumerate()
            {
                if dimension == Dimension::DEPTHS {
                    assert_eq!(biome_section, &BiomeSnapshot::Single(BiomeId::DEPTHS.get()));
                }
                for (cell, &want) in expected.iter().enumerate() {
                    let got = match biome_section {
                        BiomeSnapshot::Single(id) => *id,
                        BiomeSnapshot::Dense(cells) => cells[cell],
                    };
                    assert_eq!(
                        got, want,
                        "{key:?}, biome section {section_index}, cell {cell}"
                    );
                }
            }
        }
    }

    #[test]
    fn compact_biome_section_handles_uniform_mixed_and_unregistered_ids() {
        use domain::{BIOME_ID_MAX, BiomeId};

        assert_eq!(
            compact_biome_section(&[BiomeId::TAIGA.get(); BIOMES_PER_SECTION]),
            Ok(BiomeSnapshot::Single(BiomeId::TAIGA.get()))
        );

        let mut mixed = [BiomeId::PLAINS.get(); BIOMES_PER_SECTION];
        mixed[BIOMES_PER_SECTION - 1] = BiomeId::MOUNTAINS.get();
        assert_eq!(
            compact_biome_section(&mixed),
            Ok(BiomeSnapshot::Dense(Box::new(mixed)))
        );

        assert_eq!(
            compact_biome_section(&[BIOME_ID_MAX; BIOMES_PER_SECTION]),
            Err(ServerError::Internal {
                invariant: "worldgen biome id"
            })
        );
        for index in [0, BIOMES_PER_SECTION - 1] {
            let mut invalid = [BiomeId::FOREST.get(); BIOMES_PER_SECTION];
            invalid[index] = BIOME_ID_MAX;
            assert_eq!(
                compact_biome_section(&invalid),
                Err(ServerError::Internal {
                    invariant: "worldgen biome id"
                })
            );
        }
    }

    fn cell(section: &ContainerSnapshot, index: usize) -> u16 {
        if section.kind == StorageKind::Single {
            return section.single;
        }
        let per_word = 64 / usize::from(section.bits);
        let raw = ((section.packed[index / per_word]
            >> ((index % per_word) * usize::from(section.bits)))
            & ((1 << section.bits) - 1)) as u16;
        if section.kind == StorageKind::Indexed {
            section.palette[usize::from(raw)]
        } else {
            raw
        }
    }

    #[test]
    fn compact_uniform_air() {
        assert_eq!(
            compact_section(&[0; 4096]).expect("section"),
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: Vec::new(),
                packed: Vec::new(),
            }
        );
    }

    #[test]
    fn compact_palette_follows_first_appearance() {
        let dense: [u16; 4096] = std::array::from_fn(|i| [19, 2, 19, 84][i % 4]);
        let section = compact_section(&dense).expect("section");
        assert_eq!(section.kind, StorageKind::Indexed);
        assert_eq!(section.bits, 4);
        assert_eq!(section.single, 0);
        assert_eq!(section.palette, [19, 2, 84]);
        assert_eq!(section.packed[0], 0x2010201020102010);
        for (i, value) in dense.iter().enumerate() {
            assert_eq!(cell(&section, i), *value);
        }
    }

    #[test]
    fn compact_mode_transitions_and_noncrossing_padding() {
        for (distinct, kind, bits) in [
            (16, StorageKind::Indexed, 4),
            (17, StorageKind::Indexed, 8),
            (256, StorageKind::Indexed, 8),
            (257, StorageKind::Direct, 15),
        ] {
            let dense: [u16; 4096] = std::array::from_fn(|i| (i % distinct) as u16);
            let section = compact_section(&dense).expect("section");
            assert_eq!(
                (section.kind, section.bits, section.single),
                (kind, bits, 0)
            );
            if kind == StorageKind::Indexed {
                assert_eq!(section.palette, (0..distinct as u16).collect::<Vec<_>>());
            } else {
                assert!(section.palette.is_empty());
            }
            let per_word = 64 / usize::from(bits);
            assert_eq!(section.packed.len(), 4096usize.div_ceil(per_word));
            if bits == 15 {
                assert!(section.packed.iter().all(|word| word >> 60 == 0));
            }
            for (i, value) in dense.iter().enumerate() {
                assert_eq!(cell(&section, i), *value, "distinct {distinct}, cell {i}");
            }
        }
    }

    #[test]
    fn compact_rejects_out_of_domain_ids_even_after_direct_transition() {
        assert!(compact_section(&[32768; 4096]).is_err());
        for index in [0, 4095] {
            let mut dense: [u16; 4096] = std::array::from_fn(|i| (i % 257) as u16);
            dense[index] = 32768;
            assert_eq!(
                compact_section(&dense),
                Err(ServerError::Internal {
                    invariant: "worldgen block id"
                })
            );
        }
    }

    #[test]
    fn flat_anchor_chunk_places_single_valid_bonus_chest_and_torch() {
        use domain::WorldPreset;
        use domain::blocks::{CHEST, TORCH_STANDING};
        use domain::items::ITEM_STONE_PICKAXE;

        let anchor = ChunkPos::new(0, 0);
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: anchor,
        };
        let with_chest = WorldGenSettings {
            seed: 42,
            preset: WorldPreset::Flat,
            generate_structures: true,
            bonus_chest: true,
        };
        let mut generator = ChunkGenerator::try_new(with_chest, anchor, true).unwrap();
        let chunk = generator.generate(key).unwrap();
        let mut chest_positions = Vec::new();
        let mut torches = 0usize;
        for (section_idx, section) in chunk.sections.iter().enumerate() {
            for local in 0..BLOCKS_PER_SECTION {
                let block = cell(section, local);
                if block == CHEST {
                    chest_positions.push((section_idx * BLOCKS_PER_SECTION + local) as u32);
                } else if block == TORCH_STANDING {
                    torches += 1;
                }
            }
        }
        assert_eq!(chest_positions.len(), 1);
        assert!(torches >= 1);
        let slot = &chunk.chests[0];
        assert!(slot.active);
        assert!(slot.is_valid());
        assert_eq!(slot.block_index, chest_positions[0]);
        assert!(
            slot.items
                .iter()
                .any(|stack| stack.item == ITEM_STONE_PICKAXE)
        );

        let other = generator
            .generate(ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(1, 0),
            })
            .unwrap();
        assert!(other.chests.iter().all(|c| !c.active));

        let without = WorldGenSettings {
            bonus_chest: false,
            ..with_chest
        };
        let mut gen_no_chest = ChunkGenerator::try_new(without, anchor, true).unwrap();
        let plain = gen_no_chest.generate(key).unwrap();
        assert!(plain.chests.iter().all(|c| !c.active));
    }
}
