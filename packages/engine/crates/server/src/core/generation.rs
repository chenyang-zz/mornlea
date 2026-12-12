//! Off-tick terrain preparation over the checked native worldgen provider.

use domain::Dimension;
use engine::native::contracts::world::{WorldgenOp, WorldgenParams};
use engine::native::worldgen::NativeWorldgen;

use super::contracts::{ChunkKey, ServerError};
use storage::{ChestSlot, Chunk, ContainerSnapshot, DropSlot, FurnaceSlot, StorageKind};

/// Off-tick generation reuses one dense buffer across both dimensions.
/// Acquisition owns request identities, Ready preparation and publication.
pub struct ChunkGenerator {
    parameters: [WorldgenParams; 2],
    dense: Box<[u16]>,
}

impl ChunkGenerator {
    /// Prepares canonical materials and independent Go-compatible permutations.
    pub fn try_new(seed: i64, fluid_enabled: bool) -> Result<Self, ServerError> {
        let make = |dimension| {
            world::worldgen_params(seed, dimension, fluid_enabled).map_err(|_| {
                ServerError::Internal {
                    invariant: "worldgen parameters",
                }
            })
        };
        Ok(Self {
            parameters: [make(Dimension::OVERWORLD)?, make(Dimension::DEPTHS)?],
            dense: vec![0; 98_304].into_boxed_slice(),
        })
    }

    /// Returns the checked parameters for a supported dimension.
    pub fn parameters(&self, dimension: Dimension) -> &WorldgenParams {
        &self.parameters[usize::from(dimension.get())]
    }
}

impl ChunkGenerator {
    /// Produces one owned compact chunk without acquiring authoritative state.
    pub fn generate(&mut self, key: ChunkKey) -> Result<Chunk, ServerError> {
        let used = NativeWorldgen
            .generate_chunk(
                &self.parameters[usize::from(key.dimension.get())],
                [key.pos.x(), key.pos.z()],
                &mut self.dense,
            )
            .map_err(|_| ServerError::Internal {
                invariant: "worldgen kernel",
            })?;
        if used != 98_304 {
            return Err(ServerError::Internal {
                invariant: "worldgen output length",
            });
        }
        let mut sections = Vec::with_capacity(24);
        for dense in self.dense.chunks_exact(4096) {
            let dense = dense.try_into().map_err(|_| ServerError::Internal {
                invariant: "worldgen output length",
            })?;
            sections.push(compact_section(dense)?);
        }
        Ok(Chunk {
            sections,
            drops: vec![DropSlot::default(); 32],
            furnaces: vec![FurnaceSlot::default(); 32],
            chests: vec![ChestSlot::default(); 16],
        })
    }
}

// First appearance matches Go Compact; collection stops at the direct-mode
// threshold while ID validation still examines every cell. Packing never
// crosses word boundaries and starts from zero so high padding stays canonical.
fn compact_section(dense: &[u16; 4096]) -> Result<ContainerSnapshot, ServerError> {
    let mut palette = Vec::with_capacity(257);
    for &id in dense {
        if id > 32767 {
            return Err(ServerError::Internal {
                invariant: "worldgen block id",
            });
        }
        if palette.len() <= 256 && !palette.contains(&id) {
            palette.push(id);
        }
    }
    if palette.len() == 1 {
        return Ok(ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: palette[0],
            palette: Vec::new(),
            packed: Vec::new(),
        });
    }
    let (kind, bits) = match palette.len() {
        2..=16 => (StorageKind::Indexed, 4),
        17..=256 => (StorageKind::Indexed, 8),
        _ => (StorageKind::Direct, 15),
    };
    let per_word = 64 / usize::from(bits);
    let mut packed = vec![0u64; 4096usize.div_ceil(per_word)];
    for (index, &id) in dense.iter().enumerate() {
        let value = if kind == StorageKind::Direct {
            u64::from(id)
        } else {
            palette
                .iter()
                .position(|&entry| entry == id)
                .ok_or(ServerError::Internal {
                    invariant: "worldgen block id",
                })? as u64
        };
        packed[index / per_word] |= value << ((index % per_word) * usize::from(bits));
    }
    if kind == StorageKind::Direct {
        palette = Vec::new();
    }
    Ok(ContainerSnapshot {
        kind,
        bits,
        single: 0,
        palette,
        packed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_chunks_preserve_every_block_when_reusing_the_generator() {
        use domain::{BLOCKS_PER_SECTION, ChunkPos, SECTIONS_PER_CHUNK};

        let mut generator = ChunkGenerator::try_new(0x005E_ED19_537A, true).unwrap();
        let mut dense = vec![0; BLOCKS_PER_SECTION * SECTIONS_PER_CHUNK];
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
            let used = NativeWorldgen
                .generate_chunk(generator.parameters(dimension), [x, z], &mut dense)
                .unwrap();
            assert_eq!(used, dense.len());
            assert_eq!(chunk.sections.len(), SECTIONS_PER_CHUNK);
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
}
