use super::*;
use domain::{ChunkPos, Dimension};

fn ready() -> ReadyChunk {
    ReadyChunk::try_new(
        ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(-2, -3),
        },
        7,
        5,
        Chunk {
            sections: vec![
                ContainerSnapshot {
                    kind: StorageKind::Single,
                    bits: 0,
                    single: 2,
                    palette: Vec::new(),
                    packed: Vec::new()
                };
                24
            ],
            biomes: storage::uniform_biome_sections(0),
            drops: vec![Default::default(); 32],
            furnaces: vec![Default::default(); 32],
            chests: vec![Default::default(); 16],
        },
    )
    .unwrap()
}
fn position(index: usize) -> BlockPos {
    BlockPos::new(
        -32 + (index % 16) as i32,
        -64 + (index / 256) as i32,
        -48 + ((index % 256) / 16) as i32,
    )
}
fn work() -> (usize, usize, usize, usize) {
    PAGE_WORK.with(std::cell::Cell::get)
}
fn reset_work() {
    PAGE_WORK.with(|count| count.set((0, 0, 0, 0)));
}
fn count(root: &Option<Arc<PageNode>>) -> (usize, usize) {
    match root.as_deref() {
        None => (0, 0),
        Some(PageNode::Leaf(_)) => (1, 1),
        Some(PageNode::Branch { left, right }) => {
            let (ln, ll) = count(left);
            let (rn, rl) = count(right);
            (1 + ln + rn, ll + rl)
        }
    }
}
#[test]
fn persistent_page_writes_measure_fixed_route_and_preserve_pinned_pages() {
    let mut ready = ready();
    reset_work();
    ready.set_block(position(0), 4);
    assert_eq!(work(), (10, 1, 128, 10));
    let old = ready.capture(None, None);
    reset_work();
    ready.set_block(position(1), 5);
    assert_eq!(work(), (10, 1, 0, 10));
    let same_page = ready.capture(None, None);
    let unchanged = page_leaf(&same_page.0.pages, 0).unwrap().as_ptr();
    reset_work();
    ready.set_block(position(128), 6);
    assert_eq!(work(), (10, 1, 128, 10));
    assert_eq!(page_leaf(&ready.pages, 0).unwrap().as_ptr(), unchanged);
    assert_ne!(old, same_page);
    assert_eq!(old, old.clone());
    assert_eq!(section_block(&old.materialize().chunk.sections[0], 1), 2);
    assert_eq!(
        section_block(&same_page.materialize().chunk.sections[0], 1),
        5
    );
    assert_eq!(
        section_block(&same_page.materialize().chunk.sections[0], 128),
        2
    );
    for edit in 0..10_000 {
        ready.set_block(position(0), (edit % 100 + 1) as u16);
    }
    assert_eq!(count(&ready.pages), (12, 2));
    assert_eq!(ready.block(position(0)), Some(100));
}
#[test]
fn every_page_and_world_boundary_materializes_final_values_without_history() {
    let mut ready = ready();
    for page in 0..768 {
        ready.set_block(position(page * 128), (page + 1) as u16);
        ready.set_block(position(page * 128 + 127), (page + 2) as u16);
    }
    assert_eq!(count(&ready.pages), (1536, 768));
    let view = ready.capture(None, None);
    let saved = view.materialize();
    for page in 0..768 {
        for (offset, expected) in [(0, (page + 1) as u16), (127, (page + 2) as u16), (1, 2)] {
            let index = page * 128 + offset;
            assert_eq!(ready.block(position(index)), Some(expected));
            assert_eq!(
                section_block(&saved.chunk.sections[index / 4096], index % 4096),
                expected
            );
        }
    }
    assert_eq!(position(0), BlockPos::new(-32, -64, -48));
    assert_eq!(position(98_303), BlockPos::new(-17, 319, -33));
    assert_eq!(
        ready.snapshot(std::iter::empty(), None, None).3,
        saved.chunk
    );
    assert_ne!(view, ready.capture(None, None));
    assert_eq!(view.materialize(), ready.capture(None, None).materialize());
}
#[test]
fn untouched_sections_preserve_original_compact_layout() {
    let mut ready = ready();
    let original = ready.base.sections[1].clone();
    ready.set_block(position(0), 32767);
    let saved = ready.capture(None, None).materialize();
    assert_eq!(saved.chunk.sections[1], original);
    assert_eq!(saved.chunk.sections[0].bits, 15);
    assert_eq!(saved.chunk.sections[0].packed.len(), 1024);
    assert_eq!(section_block(&saved.chunk.sections[0], 0), 32767);
}
#[test]
fn section_has_fluid_tracks_pure_water_waterlogged_and_lava_blocks_incrementally() {
    use domain::blocks::{BlockId, BlockState, LAVA_FALLING, LAVA_SOURCE, SlabType, WATER_SOURCE};
    let wet_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let dry_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let mut chunk = ready();
    assert!(!chunk.section_has_fluid(0));
    assert!(!chunk.section_has_fluid(24));

    chunk.set_block(position(0), wet_slab);
    assert!(chunk.section_has_fluid(0));
    assert!(!chunk.section_has_fluid(1));

    chunk.set_block(position(1), WATER_SOURCE);
    assert!(chunk.section_has_fluid(0));

    chunk.set_block(position(1), dry_slab);
    assert!(chunk.section_has_fluid(0));

    chunk.set_block(position(0), dry_slab);
    assert!(!chunk.section_has_fluid(0));

    chunk.set_block(position(2), LAVA_SOURCE);
    assert!(chunk.section_has_fluid(0));
    chunk.set_block(position(2), LAVA_FALLING);
    assert!(chunk.section_has_fluid(0));
    chunk.set_block(position(2), dry_slab);
    assert!(!chunk.section_has_fluid(0));

    for uniform_fluid in [wet_slab, LAVA_SOURCE, LAVA_FALLING] {
        let single_fluid = ReadyChunk::try_new(
            ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(0, 0),
            },
            1,
            1,
            Chunk {
                sections: std::iter::once(ContainerSnapshot {
                    kind: StorageKind::Single,
                    bits: 0,
                    single: uniform_fluid,
                    palette: Vec::new(),
                    packed: Vec::new(),
                })
                .chain((1..24).map(|_| ContainerSnapshot {
                    kind: StorageKind::Single,
                    bits: 0,
                    single: 0,
                    palette: Vec::new(),
                    packed: Vec::new(),
                }))
                .collect(),
                biomes: storage::uniform_biome_sections(0),
                drops: vec![Default::default(); 32],
                furnaces: vec![Default::default(); 32],
                chests: vec![Default::default(); 16],
            },
        )
        .unwrap();
        assert!(single_fluid.section_has_fluid(0));
        assert!(!single_fluid.section_has_fluid(1));
    }
}
