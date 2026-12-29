use domain::blocks::BLOCK_ID_MAX;
use domain::{
    BIOME_ID_MAX, BIOMES_PER_SECTION, BiomeId, BiomeSection, BlockChange, BlockChanges,
    BlockChangesParts, BlockPos, ChunkPos, ChunkSnapshot, ChunkSnapshotParts, Dimension,
    DomainError, ForgetChunks, ForgetChunksParts, PalettedSection, chunk_block_index,
    quart_cell_index, registered_block, uniform_biome_column,
};

const LAST_REGISTERED_BLOCK: u16 = BLOCK_ID_MAX - 1;

const SECTION_CELLS: usize = 4096;

const CHUNK_SECTIONS: usize = 24;

fn packed_words(bits: u8, slots: &[(usize, u64)]) -> Vec<u64> {
    let per_word = 64 / bits as usize;
    let mut words = vec![0u64; SECTION_CELLS.div_ceil(per_word)];
    for &(index, slot) in slots {
        words[index / per_word] |= slot << ((index % per_word) * bits as usize);
    }
    words
}

fn air_section() -> PalettedSection {
    PalettedSection::single(0).expect("air is the registered zero block")
}

fn chunk_sections(mut sections: Vec<PalettedSection>) -> Box<[PalettedSection; CHUNK_SECTIONS]> {
    sections.resize(CHUNK_SECTIONS, air_section());
    sections
        .try_into()
        .expect("exactly one section per chunk column index")
}

#[test]
fn event_world_single_air_section_is_admitted_and_reads_every_cell() {
    let section = PalettedSection::single(0).expect("air is the registered zero block");

    assert_eq!(section.as_single(), Some(0));
    assert_eq!(section.as_indexed(), None);
    assert_eq!(section.as_direct(), None);
    assert_eq!(section.block_at(0), Some(0));
    assert_eq!(section.block_at(SECTION_CELLS - 1), Some(0));
    assert_eq!(section.block_at(SECTION_CELLS), None);

    assert!(registered_block(0));
    assert!(registered_block(89));
    assert!(registered_block(104));
    assert!(registered_block(LAST_REGISTERED_BLOCK));
    assert!(!registered_block(BLOCK_ID_MAX));
    let last = PalettedSection::single(LAST_REGISTERED_BLOCK).expect("the last registered block");
    assert_eq!(last.as_single(), Some(LAST_REGISTERED_BLOCK));
    assert_eq!(
        PalettedSection::single(BLOCK_ID_MAX),
        Err(DomainError::InvalidBlock),
        "an unregistered single block must fail the conversion"
    );
}

#[test]
fn event_world_indexed4_palette_two_with_one_cell_set() {
    let words = packed_words(4, &[(1, 1)]);
    let section = PalettedSection::indexed(
        4,
        vec![0u16, 1].into_boxed_slice(),
        words.into_boxed_slice(),
    )
    .expect("a two-entry palette with 256 words is the exact 4-bit layout");

    let (bits, palette, words) = section.as_indexed().expect("the indexed union member");
    assert_eq!(bits, 4);
    assert_eq!(palette.to_vec(), vec![0, 1]);
    assert_eq!(words.len(), 256);
    assert_eq!(words[0], 1 << 4);
    assert_eq!(section.as_single(), None);
    assert_eq!(section.as_direct(), None);
    assert_eq!(section.block_at(0), Some(0));
    assert_eq!(section.block_at(1), Some(1));
    assert_eq!(section.block_at(SECTION_CELLS - 1), Some(0));
    assert_eq!(section.block_at(SECTION_CELLS), None);
}

#[test]
fn event_world_indexed8_full_palette_and_overflow_rejection() {
    let mut palette: Vec<u16> = (0..255u16).collect();
    palette.push(LAST_REGISTERED_BLOCK);
    let words = packed_words(8, &[(0, 255), (SECTION_CELLS - 1, 0)]);
    let section = PalettedSection::indexed(8, palette.into_boxed_slice(), words.into_boxed_slice())
        .expect("a 256-entry palette including the last registered ID fits 8 bits");

    let (bits, palette, words) = section.as_indexed().expect("the indexed union member");
    assert_eq!(bits, 8);
    assert_eq!(palette.len(), 256);
    assert_eq!(palette[255], LAST_REGISTERED_BLOCK);
    assert_eq!(words.len(), 512);
    assert_eq!(section.block_at(0), Some(LAST_REGISTERED_BLOCK));
    assert_eq!(section.block_at(SECTION_CELLS - 1), Some(0));

    let oversized: Vec<u16> = (0..257u16).collect();
    assert_eq!(
        PalettedSection::indexed(
            8,
            oversized.into_boxed_slice(),
            vec![0u64; 512].into_boxed_slice(),
        ),
        Err(DomainError::InvalidSectionPalette)
    );
}

#[test]
fn event_world_direct15_last_registered_block_at_the_last_cell() {
    let words = packed_words(15, &[(SECTION_CELLS - 1, u64::from(LAST_REGISTERED_BLOCK))]);
    let section = PalettedSection::direct(words.into_boxed_slice())
        .expect("1024 words of registered 15-bit slots is the exact direct layout");

    let words = section.as_direct().expect("the direct union member");
    assert_eq!(words.len(), 1024);
    assert_eq!(words[1023], u64::from(LAST_REGISTERED_BLOCK) << 45);
    assert_eq!(section.as_single(), None);
    assert_eq!(section.as_indexed(), None);
    assert_eq!(section.block_at(0), Some(0));
    assert_eq!(
        section.block_at(SECTION_CELLS - 1),
        Some(LAST_REGISTERED_BLOCK)
    );
    assert_eq!(section.block_at(SECTION_CELLS), None);

    let words = packed_words(15, &[(0, u64::from(BLOCK_ID_MAX))]);
    assert_eq!(
        PalettedSection::direct(words.into_boxed_slice()),
        Err(DomainError::InvalidBlock),
        "a direct slot naming an unregistered block must fail the conversion"
    );
}

#[test]
fn event_world_indexed4_word_counts_255_256_257() {
    let palette = vec![0u16, 1].into_boxed_slice();

    assert_eq!(
        PalettedSection::indexed(4, palette.clone(), vec![0u64; 255].into_boxed_slice()),
        Err(DomainError::InvalidSectionWords)
    );
    PalettedSection::indexed(4, palette.clone(), vec![0u64; 256].into_boxed_slice())
        .expect("256 words is the exact 4-bit layout");
    assert_eq!(
        PalettedSection::indexed(4, palette, vec![0u64; 257].into_boxed_slice()),
        Err(DomainError::InvalidSectionWords)
    );
}

#[test]
fn event_world_indexed_palette_rejects_duplicate_unregistered_and_oversized_entries() {
    let words = || vec![0u64; 256].into_boxed_slice();

    assert_eq!(
        PalettedSection::indexed(4, vec![0u16, 0].into_boxed_slice(), words()),
        Err(DomainError::InvalidSectionPalette)
    );
    assert_eq!(
        PalettedSection::indexed(4, vec![0u16, BLOCK_ID_MAX].into_boxed_slice(), words()),
        Err(DomainError::InvalidBlock)
    );
    assert_eq!(
        PalettedSection::indexed(
            4,
            (0..17u16).collect::<Vec<_>>().into_boxed_slice(),
            words()
        ),
        Err(DomainError::InvalidSectionPalette)
    );
    assert_eq!(
        PalettedSection::indexed(4, Vec::new().into_boxed_slice(), words()),
        Err(DomainError::InvalidSectionPalette)
    );
    assert_eq!(
        PalettedSection::indexed(5, vec![0u16, 1].into_boxed_slice(), words()),
        Err(DomainError::InvalidSectionBits)
    );
}

#[test]
fn event_world_indexed_slot_outside_the_palette_is_rejected() {
    let words = packed_words(4, &[(5, 2)]);
    assert_eq!(
        PalettedSection::indexed(
            4,
            vec![0u16, 1].into_boxed_slice(),
            words.into_boxed_slice()
        ),
        Err(DomainError::InvalidSectionSlot)
    );
}

#[test]
fn event_world_direct_word_high_bits_are_rejected() {
    let mut words = packed_words(15, &[(0, 89)]);
    words[7] |= 1 << 60;
    assert_eq!(
        PalettedSection::direct(words.into_boxed_slice()),
        Err(DomainError::InvalidSectionHighBits)
    );
    assert_eq!(
        PalettedSection::direct(vec![0u64; 1023].into_boxed_slice()),
        Err(DomainError::InvalidSectionWords)
    );
}

#[test]
fn event_world_chunk_snapshot_preserves_section_23() {
    let mut sections = vec![air_section(); CHUNK_SECTIONS - 1];
    let last =
        PalettedSection::direct(packed_words(15, &[(SECTION_CELLS - 1, 89)]).into_boxed_slice())
            .expect("the exact direct layout");
    sections.push(last.clone());

    let admitted = ChunkSnapshot::try_new(ChunkSnapshotParts {
        dimension: Dimension::DEPTHS,
        chunk: ChunkPos::new(-1, -1),
        revision: 41,
        sections: chunk_sections(sections),
        biomes: uniform_biome_column(BiomeId::DEPTHS),
    })
    .expect("a nonzero revision with a full column is admitted");

    assert_eq!(admitted.dimension(), Dimension::DEPTHS);
    assert_eq!(admitted.chunk(), ChunkPos::new(-1, -1));
    assert_eq!(admitted.revision(), 41);
    let sections = admitted.sections();
    assert_eq!(sections.len(), CHUNK_SECTIONS);
    assert_eq!(sections[0].as_single(), Some(0));
    assert_eq!(sections[CHUNK_SECTIONS - 1], last);
    assert_eq!(
        sections[CHUNK_SECTIONS - 1].block_at(SECTION_CELLS - 1),
        Some(89)
    );
    assert_eq!(admitted.biomes().len(), CHUNK_SECTIONS);
    assert!(
        admitted
            .biomes()
            .iter()
            .all(|section| section.as_single() == Some(BiomeId::DEPTHS))
    );

    assert_eq!(
        ChunkSnapshot::try_new(ChunkSnapshotParts {
            dimension: Dimension::OVERWORLD,
            chunk: ChunkPos::new(0, 0),
            revision: 0,
            sections: chunk_sections(Vec::new()),
            biomes: uniform_biome_column(BiomeId::PLAINS),
        }),
        Err(DomainError::InvalidRevision)
    );
    let short: Result<Box<[PalettedSection; CHUNK_SECTIONS]>, _> =
        vec![air_section(); CHUNK_SECTIONS - 1].try_into();
    assert!(
        short.is_err(),
        "a 23-section column must not convert into the fixed array"
    );
}

#[test]
fn event_world_chunk_snapshot_preserves_single_and_dense_biome_sections() {
    let mut mixed_cells = [BiomeId::PLAINS; BIOMES_PER_SECTION];
    mixed_cells[quart_cell_index(1, 2, 3)] = BiomeId::BIRCH_FOREST;
    mixed_cells[BIOMES_PER_SECTION - 1] = BiomeId::MOUNTAINS;
    let dense = BiomeSection::from_dense(mixed_cells);
    assert!(dense.as_dense().is_some());

    let mut biomes = uniform_biome_column(BiomeId::FOREST);
    biomes[0] = BiomeSection::single(BiomeId::TAIGA);
    biomes[7] = dense.clone();
    biomes[CHUNK_SECTIONS - 1] = BiomeSection::single(BiomeId::DESERT);

    let snapshot = ChunkSnapshot::try_new(ChunkSnapshotParts {
        dimension: Dimension::OVERWORLD,
        chunk: ChunkPos::new(2, -4),
        revision: 9,
        sections: chunk_sections(Vec::new()),
        biomes: biomes.clone(),
    })
    .expect("snapshot with mixed single and dense biomes is admitted");

    assert_eq!(snapshot.biomes().len(), CHUNK_SECTIONS);
    assert_eq!(snapshot.biomes()[0].as_single(), Some(BiomeId::TAIGA));
    assert_eq!(snapshot.biomes()[1].as_single(), Some(BiomeId::FOREST));
    assert_eq!(snapshot.biomes()[7], dense);
    assert_eq!(
        snapshot.biomes()[7].biome_at(quart_cell_index(1, 2, 3)),
        Some(BiomeId::BIRCH_FOREST)
    );
    assert_eq!(
        snapshot.biomes()[7].biome_at(BIOMES_PER_SECTION - 1),
        Some(BiomeId::MOUNTAINS)
    );
    assert_eq!(
        snapshot.biomes()[CHUNK_SECTIONS - 1].as_single(),
        Some(BiomeId::DESERT)
    );

    let parts = snapshot.into_parts();
    assert_eq!(parts.biomes, biomes);

    assert_eq!(
        BiomeSection::from_raw_single(BIOME_ID_MAX),
        Err(DomainError::InvalidBiome)
    );
    let mut bad_dense = [BiomeId::PLAINS.get(); BIOMES_PER_SECTION];
    bad_dense[11] = BIOME_ID_MAX;
    assert_eq!(
        BiomeSection::from_raw_dense(&bad_dense),
        Err(DomainError::InvalidBiome)
    );
}

#[test]
fn event_world_block_changes_empty_batch_is_a_revision_barrier() {
    let changes = BlockChanges::try_new(BlockChangesParts {
        dimension: Dimension::OVERWORLD,
        chunk: ChunkPos::new(0, 0),
        base_revision: 5,
        new_revision: 6,
        changes: Vec::new().into_boxed_slice(),
    })
    .expect("an empty batch is a legal revision barrier");

    assert_eq!(changes.dimension(), Dimension::OVERWORLD);
    assert_eq!(changes.chunk(), ChunkPos::new(0, 0));
    assert_eq!(changes.base_revision(), 5);
    assert_eq!(changes.new_revision(), 6);
    assert!(changes.changes().is_empty());
}

#[test]
fn event_world_block_changes_negative_chunk_and_world_local_index() {
    assert_eq!(chunk_block_index(BlockPos::new(-16, -64, -16)), 0);
    assert_eq!(chunk_block_index(BlockPos::new(-1, -64, -1)), 255);
    assert_eq!(
        chunk_block_index(BlockPos::new(-1, 319, -1)),
        SECTION_CELLS as u32 * CHUNK_SECTIONS as u32 - 1
    );

    let changes = BlockChanges::try_new(BlockChangesParts {
        dimension: Dimension::OVERWORLD,
        chunk: ChunkPos::new(-1, -1),
        base_revision: 1,
        new_revision: 2,
        changes: vec![
            BlockChange::try_new(BlockPos::new(-16, -64, -16), 2).expect("stone is registered"),
            BlockChange::try_new(BlockPos::new(-1, -64, -1), 3).expect("a registered block"),
        ]
        .into_boxed_slice(),
    })
    .expect("the negative column orders by its local index");

    assert_eq!(changes.chunk(), ChunkPos::new(-1, -1));
    assert_eq!(changes.changes().len(), 2);
    assert_eq!(changes.changes()[0].block(), 2);
    assert_eq!(
        changes.changes()[0].position(),
        BlockPos::new(-16, -64, -16)
    );
    assert_eq!(changes.changes()[1].position(), BlockPos::new(-1, -64, -1));
    assert_eq!(changes.changes()[1].block(), 3);
}

#[test]
fn event_world_block_changes_reject_duplicate_and_unsorted_positions() {
    for changes in [
        vec![
            BlockChange::try_new(BlockPos::new(-16, -64, -16), 2).expect("stone is registered"),
            BlockChange::try_new(BlockPos::new(-16, -64, -16), 3).expect("a registered block"),
        ],
        vec![
            BlockChange::try_new(BlockPos::new(-1, -64, -1), 2).expect("stone is registered"),
            BlockChange::try_new(BlockPos::new(-16, -64, -16), 3).expect("a registered block"),
        ],
    ] {
        assert_eq!(
            BlockChanges::try_new(BlockChangesParts {
                dimension: Dimension::OVERWORLD,
                chunk: ChunkPos::new(-1, -1),
                base_revision: 1,
                new_revision: 2,
                changes: changes.into_boxed_slice(),
            }),
            Err(DomainError::InvalidChangeOrder)
        );
    }
}

#[test]
fn event_world_block_changes_revision_relations_are_exact() {
    let batch = |base_revision: u64, new_revision: u64| {
        BlockChanges::try_new(BlockChangesParts {
            dimension: Dimension::OVERWORLD,
            chunk: ChunkPos::new(0, 0),
            base_revision,
            new_revision,
            changes: Vec::new().into_boxed_slice(),
        })
    };

    assert!(batch(1, 2).is_ok());
    assert_eq!(batch(0, 1).unwrap_err(), DomainError::InvalidRevision);
    assert_eq!(
        batch(u64::MAX, 0).unwrap_err(),
        DomainError::InvalidRevision
    );
    assert_eq!(batch(1, 3).unwrap_err(), DomainError::InvalidRevision);
    assert_eq!(batch(1, 1).unwrap_err(), DomainError::InvalidRevision);
}

#[test]
fn event_world_block_changes_reject_positions_outside_the_chunk_or_the_world() {
    let batch = |position: BlockPos| {
        BlockChanges::try_new(BlockChangesParts {
            dimension: Dimension::OVERWORLD,
            chunk: ChunkPos::new(0, 0),
            base_revision: 1,
            new_revision: 2,
            changes: vec![BlockChange::try_new(position, 2).expect("stone is registered")]
                .into_boxed_slice(),
        })
    };

    assert_eq!(
        batch(BlockPos::new(0, -65, 0)).unwrap_err(),
        DomainError::InvalidBlockY
    );
    assert_eq!(
        batch(BlockPos::new(0, 320, 0)).unwrap_err(),
        DomainError::InvalidBlockY
    );
    assert_eq!(
        batch(BlockPos::new(16, 64, 0)).unwrap_err(),
        DomainError::InvalidBlockChunk
    );
    assert_eq!(
        batch(BlockPos::new(0, 64, -1)).unwrap_err(),
        DomainError::InvalidBlockChunk
    );
    assert!(batch(BlockPos::new(0, -64, 0)).is_ok());
    assert!(batch(BlockPos::new(15, 319, 15)).is_ok());
}

#[test]
fn event_world_block_change_rejects_an_unregistered_block() {
    let admitted = BlockChange::try_new(BlockPos::new(0, 64, 0), LAST_REGISTERED_BLOCK)
        .expect("the last registered block is publishable");
    assert_eq!(admitted.position(), BlockPos::new(0, 64, 0));
    assert_eq!(admitted.block(), LAST_REGISTERED_BLOCK);

    assert_eq!(
        BlockChange::try_new(BlockPos::new(0, 64, 0), BLOCK_ID_MAX),
        Err(DomainError::InvalidBlock),
        "a change naming the sentinel must fail the conversion"
    );
}

#[test]
fn event_world_forget_chunks_preserves_reversed_unique_order() {
    let forget = ForgetChunks::try_new(ForgetChunksParts {
        dimension: Dimension::DEPTHS,
        chunks: vec![
            ChunkPos::new(5, 5),
            ChunkPos::new(-1, -1),
            ChunkPos::new(0, 0),
        ]
        .into_boxed_slice(),
    })
    .expect("three distinct chunks are a legal batch");

    assert_eq!(forget.dimension(), Dimension::DEPTHS);
    assert_eq!(
        forget.chunks().to_vec(),
        vec![
            ChunkPos::new(5, 5),
            ChunkPos::new(-1, -1),
            ChunkPos::new(0, 0),
        ]
    );
}

#[test]
fn event_world_forget_chunks_reject_an_empty_batch_and_a_duplicate() {
    assert_eq!(
        ForgetChunks::try_new(ForgetChunksParts {
            dimension: Dimension::OVERWORLD,
            chunks: Vec::new().into_boxed_slice(),
        }),
        Err(DomainError::InvalidForgetChunks),
        "an empty batch retires nothing"
    );
    assert_eq!(
        ForgetChunks::try_new(ForgetChunksParts {
            dimension: Dimension::OVERWORLD,
            chunks: vec![ChunkPos::new(0, 0), ChunkPos::new(0, 0)].into_boxed_slice(),
        }),
        Err(DomainError::InvalidForgetChunks),
        "a duplicated chunk is named twice"
    );
}
