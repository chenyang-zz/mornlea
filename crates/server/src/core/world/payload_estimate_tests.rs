use super::*;
use domain::{ChunkPos, Dimension};

fn key() -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    }
}
fn single(block: u16) -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Single,
        bits: 0,
        single: block,
        palette: vec![],
        packed: vec![],
    }
}
fn chunk(section: ContainerSnapshot) -> Chunk {
    let mut sections = vec![single(0); 24];
    sections[0] = section;
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: std::iter::repeat_with(Default::default).take(32).collect(),
        furnaces: std::iter::repeat_with(Default::default).take(32).collect(),
        chests: std::iter::repeat_with(Default::default).take(16).collect(),
    }
}
fn ready(section: ContainerSnapshot) -> ReadyChunk {
    ReadyChunk::try_new(key(), 7, 5, chunk(section)).unwrap()
}
fn position(index: usize) -> BlockPos {
    BlockPos::new(
        (index % 16) as i32,
        -64 + (index / 256) as i32,
        ((index % 256) / 16) as i32,
    )
}
fn indexed(bits: u8, n: u16) -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Indexed,
        bits,
        single: 0,
        palette: (0..n).collect(),
        packed: vec![0; 4096 / (64 / usize::from(bits))],
    }
}
fn direct() -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Direct,
        bits: 15,
        single: 0,
        palette: vec![],
        packed: vec![0; 1024],
    }
}

#[test]
fn initial_source_formula_preserves_unused_palette_and_direct_storage() {
    for (section, expected) in [
        (single(89), 4144),
        (indexed(4, 16), 6352),
        (indexed(8, 90), 9140),
        (direct(), 12336),
    ] {
        let mut r = ready(section);
        assert_eq!(r.payload_estimate(), Some(expected));
        r.finish_tick(false);
        r.finish_tick(true);
        assert_eq!(r.payload_estimate(), Some(expected));
        r.set_block(position(0), r.block(position(0)).unwrap());
        r.finish_tick(false);
        assert_eq!(r.payload_estimate(), Some(expected));
    }
    let invalid_id = domain::blocks::BLOCK_ID_MAX;
    assert!(ReadyChunk::try_new(key(), 7, 5, chunk(single(invalid_id))).is_err());
    let mut invalid = indexed(4, 2);
    invalid.palette[1] = invalid_id;
    assert!(ReadyChunk::try_new(key(), 7, 5, chunk(invalid)).is_err());
    let mut invalid = direct();
    invalid.packed[0] = u64::from(invalid_id);
    assert!(ReadyChunk::try_new(key(), 7, 5, chunk(invalid)).is_err());
}

#[test]
fn compact_formula_recounts_only_changed_sections_and_preserves_pinned_metadata() {
    reset_payload_work();
    let mut r = ready(direct());
    assert_eq!(payload_work(), (24 * 4096, 0, 0, 0));
    assert!(
        r.frequencies
            .iter()
            .all(|f| f.counts.iter().map(|n| usize::from(*n)).sum::<usize>() == 4096)
    );
    let pinned = r.clone();
    let save = r.capture(None, None);
    reset_payload_work();
    reset_ready_clones();
    reset_materializations();
    r.set_block(position(0), 1);
    r.set_block(position(1), 1);
    r.set_block(position(1), 1);
    assert_eq!(payload_work(), (0, 2, BLOCK_STATE_COUNT, 0));
    for section in 0..24 {
        assert_eq!(
            Arc::ptr_eq(&r.frequencies[section], &pinned.frequencies[section]),
            section != 0
        );
    }
    r.mark_blocks_dirty();
    r.finish_tick(false);
    assert_eq!(payload_work(), (0, 2, BLOCK_STATE_COUNT, BLOCK_STATE_COUNT));
    assert_eq!(r.payload_estimate(), Some(6212));
    assert_eq!(pinned.payload_estimate(), Some(12336));
    assert_eq!(pinned.frequencies[0].counts[0], 4096);
    assert_eq!((ready_clones(), materializations()), (0, 0));
    assert_eq!(Arc::strong_count(&r.frequencies[0]), 1);
    reset_payload_work();
    r.finish_tick(false);
    r.finish_tick(true);
    r.set_block(position(1), 1);
    r.finish_tick(false);
    assert_eq!(payload_work(), (0, 0, 0, 0));
    drop(pinned);
    r.set_block(position(4096), 89);
    r.finish_tick(false);
    assert_eq!(payload_work(), (0, 1, 0, BLOCK_STATE_COUNT));
    assert_eq!(r.payload_estimate(), Some(8280));
    assert_eq!(save.revision(), 5);
}

#[test]
fn all_changed_sections_scan_at_most_fixed_frequency_records() {
    let mut r = ready(single(0));
    reset_payload_work();
    for section in 0..24 {
        r.set_block(position(section * 4096), 89);
    }
    r.finish_tick(false);
    assert_eq!(payload_work(), (0, 24, 0, 24 * BLOCK_STATE_COUNT));
    assert_eq!(r.payload_estimate(), Some(4144 + 24 * 2068));
}

#[test]
fn physical_slot_values_do_not_change_fixed_source_estimate() {
    let mut c = chunk(single(0));
    c.drops[31].generation = 19;
    c.furnaces[31].generation = 20;
    c.chests[15].generation = 21;
    assert_eq!(
        ReadyChunk::try_new(key(), 7, 5, c)
            .unwrap()
            .payload_estimate(),
        Some(4144)
    );
    let mut r = ready(single(0));
    r.set_block(position(0), 11);
    r.set_block(position(1), 9);
    r.finish_tick(true);
    let mut containers = r.container_state();
    containers.chests[0].generation = 1;
    containers.chests[0].active = true;
    containers.chests[0].block_index = 0;
    containers.furnaces[0].generation = 1;
    containers.furnaces[0].active = true;
    containers.furnaces[0].block_index = 1;
    let mut drops = DropState::new(key(), std::array::from_fn(|_| Default::default()));
    drops.slots[31] = storage::DropSlot {
        generation: 19,
        active: true,
        stack: storage::ItemStack {
            components: None,
            item: 2,
            count: 1,
            durability: 0,
        },
        block_index: 4095,
        age_ticks: 7,
        pickup_delay_ticks: 5,
    };
    let capture = r.capture(Some(&drops), Some(&containers));
    assert_eq!(r.payload_estimate(), Some(6222));
    assert!(capture.materialize().chunk.drops[31].active);
    assert!(capture.materialize().chunk.chests[0].active);
    assert!(capture.materialize().chunk.furnaces[0].active);
}

#[test]
fn unregistered_private_writes_refuse_estimates_without_breaking_pages() {
    let mut r = ready(single(0));
    reset_payload_work();
    r.set_block(position(1), 1);
    r.set_block(position(0), 32767);
    r.mark_blocks_dirty();
    r.finish_tick(false);
    assert_eq!(r.revision, 6);
    assert_eq!(r.changed_sections, 0);
    assert_eq!(payload_work(), (0, 1, 0, 0));
    assert_eq!(r.payload_estimate(), None);
    assert_eq!(r.block(position(0)), Some(32767));
    assert_eq!(
        section_block(&r.capture(None, None).materialize().chunk.sections[0], 0),
        32767
    );
    reset_payload_work();
    r.set_block(position(0), 1);
    r.mark_blocks_dirty();
    r.finish_tick(false);
    assert_eq!(r.revision, 7);
    assert_eq!(r.block(position(0)), Some(1));
    assert_eq!(payload_work(), (0, 0, 0, 0));
    assert_eq!(r.payload_estimate(), None);
}

#[test]
fn chunk_set_compact_matches_expected_payload_sequence() {
    let expected = [4144, 6212, 6352, 8410, 4144];
    let mut r = ready(single(0));
    let mut estimates = vec![r.payload_estimate().unwrap()];
    r.set_block(position(0), 1);
    r.finish_tick(false);
    estimates.push(r.payload_estimate().unwrap());
    for i in 1..15 {
        r.set_block(position(i), (i + 1) as u16);
    }
    r.finish_tick(false);
    estimates.push(r.payload_estimate().unwrap());
    r.set_block(position(15), 16);
    r.finish_tick(false);
    estimates.push(r.payload_estimate().unwrap());
    for i in 0..4096 {
        r.set_block(position(i), 1);
    }
    r.finish_tick(false);
    estimates.push(r.payload_estimate().unwrap());
    assert_eq!(estimates, expected);
}

#[test]
fn dense_biomes_add_sixty_three_bytes_per_section_and_survive_block_edits() {
    let dense_cells: [u8; domain::BIOMES_PER_SECTION] =
        std::array::from_fn(|i| (i as u8) % domain::BIOME_ID_MAX);
    for dense_count in [0usize, 1, 5, 24] {
        let mut c = chunk(single(0));
        for section in 0..dense_count {
            c.biomes[section] = storage::BiomeSnapshot::Dense(Box::new(dense_cells));
        }
        let mut r = ReadyChunk::try_new(key(), 7, 5, c).unwrap();
        let expected = 4144 + dense_count * 63;
        assert_eq!(r.payload_estimate(), Some(expected));
        r.set_block(position(0), 1);
        r.finish_tick(false);
        assert_eq!(r.payload_estimate(), Some(expected + 2068));
        if dense_count > 0 {
            let cell = domain::quart_cell_index(2, 1, 3);
            assert_eq!(
                r.biome(BlockPos::new(8, -60, 12)),
                Some(domain::BiomeId::new(dense_cells[cell]).unwrap())
            );
            assert_eq!(
                r.biome_section(0),
                Some(&storage::BiomeSnapshot::Dense(Box::new(dense_cells)))
            );
        } else {
            assert_eq!(
                r.biome(BlockPos::new(8, -60, 12)),
                Some(domain::BiomeId::PLAINS)
            );
        }
        assert_eq!(r.biome(BlockPos::new(16, 0, 0)), None);
        assert_eq!(r.biome(BlockPos::new(0, -65, 0)), None);
        assert_eq!(r.biome(BlockPos::new(0, 320, 0)), None);
        assert_eq!(r.biome_section(24), None);
    }
}
