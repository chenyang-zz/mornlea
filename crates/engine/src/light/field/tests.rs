use std::collections::{HashMap, VecDeque};

use crate::native::contracts::KernelError;
use crate::native::contracts::light::{
    ChunkLightColumn, LIGHT_MAX_LEVEL, LIGHT_MAX_Y, LIGHT_MIN_Y, LIGHT_SECTIONS_PER_CHUNK,
    LightBlockAccess, LightFieldScratch, LightOpticalCell, LightOpticalTable, LightSection,
    LightWorldAccess,
};
use crate::native::light::{
    compute_chunk_light, propagate_chunk_seams, relight_positions, relight_removed_chunk_seams,
};

const AIR: u16 = 0;
const STONE: u16 = 1;
const GLASS: u16 = 2;
const LEAVES: u16 = 3;
const WATER: u16 = 4;
const TORCH: u16 = 5;
const GLOWSTONE: u16 = 6;
const REDSTONE_TORCH: u16 = 7;
const MAGMA: u16 = 8;
const WATERLOGGED_LANTERN: u16 = 9;
const SOUL_LANTERN_WET: u16 = 10;

fn test_table() -> LightOpticalTable {
    LightOpticalTable::try_new(vec![
        LightOpticalCell::new(0, false, 0, false).unwrap(),
        LightOpticalCell::new(0, true, 0, true).unwrap(),
        LightOpticalCell::new(0, false, 0, false).unwrap(),
        LightOpticalCell::new(0, false, 0, true).unwrap(),
        LightOpticalCell::new(0, false, 1, true).unwrap(),
        LightOpticalCell::new(14, false, 0, false).unwrap(),
        LightOpticalCell::new(15, true, 0, true).unwrap(),
        LightOpticalCell::new(7, false, 0, false).unwrap(),
        LightOpticalCell::new(3, true, 0, true).unwrap(),
        LightOpticalCell::new(15, false, 1, true).unwrap(),
        LightOpticalCell::new(10, false, 1, true).unwrap(),
    ])
    .expect("valid optical table")
}

#[derive(Clone)]
struct TestChunk {
    blocks: Vec<u16>,
    light: Option<ChunkLightColumn>,
}

impl TestChunk {
    fn empty() -> Self {
        Self {
            blocks: vec![AIR; LIGHT_SECTIONS_PER_CHUNK * 4096],
            light: None,
        }
    }

    fn cell_index(lx: usize, y: i32, lz: usize) -> usize {
        let s = ((y - LIGHT_MIN_Y) >> 4) as usize;
        s * 4096 + ((((y & 15) as usize) << 8) | (lz << 4) | lx)
    }

    fn get(&self, lx: usize, y: i32, lz: usize) -> u16 {
        self.blocks[Self::cell_index(lx, y, lz)]
    }

    fn set(&mut self, lx: usize, y: i32, lz: usize, block: u16) {
        let idx = Self::cell_index(lx, y, lz);
        self.blocks[idx] = block;
    }

    fn section_slice(&self, section: usize) -> &[u16] {
        let start = section * 4096;
        &self.blocks[start..start + 4096]
    }
}

struct TestWorld {
    chunks: HashMap<(i32, i32), TestChunk>,
    table: LightOpticalTable,
}

impl TestWorld {
    fn new(table: LightOpticalTable) -> Self {
        Self {
            chunks: HashMap::new(),
            table,
        }
    }

    fn add_chunk(&mut self, cx: i32, cz: i32) {
        self.chunks.entry((cx, cz)).or_insert_with(TestChunk::empty);
    }

    fn set_block(&mut self, x: i32, y: i32, z: i32, block: u16) {
        let (cx, cz) = (x >> 4, z >> 4);
        let chunk = self.chunks.entry((cx, cz)).or_insert_with(TestChunk::empty);
        chunk.set((x & 15) as usize, y, (z & 15) as usize, block);
    }

    fn fill_box(&mut self, min: [i32; 3], max: [i32; 3], block: u16) {
        for x in min[0]..=max[0] {
            for y in min[1]..=max[1] {
                for z in min[2]..=max[2] {
                    self.set_block(x, y, z, block);
                }
            }
        }
    }

    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        if !(LIGHT_MIN_Y..LIGHT_MAX_Y).contains(&y) {
            return None;
        }
        let chunk = self.chunks.get(&(x >> 4, z >> 4))?;
        Some(chunk.get((x & 15) as usize, y, (z & 15) as usize))
    }

    fn light_all_chunks(&mut self, has_skylight: bool, scratch: &mut LightFieldScratch) {
        let mut coords: Vec<(i32, i32)> = self.chunks.keys().copied().collect();
        coords.sort_unstable();
        for (cx, cz) in coords {
            let col = compute_chunk_light(self, &self.table, cx, cz, has_skylight, scratch);
            self.chunks.get_mut(&(cx, cz)).unwrap().light = Some(col);
        }
    }

    fn insert_and_light_chunk(
        &mut self,
        cx: i32,
        cz: i32,
        chunk: TestChunk,
        has_skylight: bool,
        scratch: &mut LightFieldScratch,
    ) {
        self.chunks.insert((cx, cz), chunk);
        let col = compute_chunk_light(self, &self.table, cx, cz, has_skylight, scratch);
        self.chunks.get_mut(&(cx, cz)).unwrap().light = Some(col);
        let table = self.table.clone();
        propagate_chunk_seams(self, &table, cx, cz, has_skylight, scratch);
    }

    fn remove_chunk_and_relight(
        &mut self,
        cx: i32,
        cz: i32,
        has_skylight: bool,
        scratch: &mut LightFieldScratch,
    ) {
        let removed = self
            .chunks
            .remove(&(cx, cz))
            .and_then(|c| c.light)
            .expect("lit chunk to remove");
        let table = self.table.clone();
        relight_removed_chunk_seams(self, &table, cx, cz, &removed, has_skylight, scratch);
    }
}

impl LightBlockAccess for TestWorld {
    fn chunk_present(&self, cx: i32, cz: i32) -> bool {
        self.chunks.contains_key(&(cx, cz))
    }

    fn section_uniform_block(&self, cx: i32, cz: i32, section: usize) -> Option<u16> {
        let chunk = self.chunks.get(&(cx, cz))?;
        let slice = chunk.section_slice(section);
        let first = slice[0];
        slice.iter().all(|&b| b == first).then_some(first)
    }

    fn section_has_emitters(&self, cx: i32, cz: i32, section: usize) -> bool {
        let Some(chunk) = self.chunks.get(&(cx, cz)) else {
            return false;
        };
        chunk
            .section_slice(section)
            .iter()
            .any(|&b| self.table.get(b).emission() > 0)
    }

    fn highest_non_air(&self, cx: i32, cz: i32, lx: usize, lz: usize) -> i32 {
        let Some(chunk) = self.chunks.get(&(cx, cz)) else {
            return LIGHT_MIN_Y - 1;
        };
        for y in (LIGHT_MIN_Y..LIGHT_MAX_Y).rev() {
            if chunk.get(lx, y, lz) != AIR {
                return y;
            }
        }
        LIGHT_MIN_Y - 1
    }

    fn block_at(&self, cx: i32, cz: i32, section: usize, cell: usize) -> u16 {
        self.chunks
            .get(&(cx, cz))
            .map_or(AIR, |c| c.section_slice(section)[cell])
    }

    fn fill_section_blocks(&self, cx: i32, cz: i32, section: usize, dst: &mut [u16; 4096]) {
        if let Some(chunk) = self.chunks.get(&(cx, cz)) {
            dst.copy_from_slice(chunk.section_slice(section));
        } else {
            dst.fill(AIR);
        }
    }
}

impl LightWorldAccess for TestWorld {
    fn chunk_light(&self, cx: i32, cz: i32) -> Option<&ChunkLightColumn> {
        self.chunks.get(&(cx, cz)).and_then(|c| c.light.as_ref())
    }

    fn chunk_light_mut(&mut self, cx: i32, cz: i32) -> Option<&mut ChunkLightColumn> {
        self.chunks
            .get_mut(&(cx, cz))
            .and_then(|c| c.light.as_mut())
    }
}

struct ReferenceLight {
    sky: HashMap<(i32, i32), Vec<u8>>,
    block: HashMap<(i32, i32), Vec<u8>>,
    sky_sources: HashMap<(i32, i32), [i16; 256]>,
}

fn solve_reference(world: &TestWorld, has_skylight: bool) -> ReferenceLight {
    let mut coords: Vec<(i32, i32)> = world.chunks.keys().copied().collect();
    coords.sort_unstable();

    let mut sky: HashMap<(i32, i32), Vec<u8>> = HashMap::new();
    let mut block: HashMap<(i32, i32), Vec<u8>> = HashMap::new();
    let mut sky_sources: HashMap<(i32, i32), [i16; 256]> = HashMap::new();

    for &coord in &coords {
        sky.insert(coord, vec![0u8; LIGHT_SECTIONS_PER_CHUNK * 4096]);
        block.insert(coord, vec![0u8; LIGHT_SECTIONS_PER_CHUNK * 4096]);
        sky_sources.insert(coord, [LIGHT_MAX_Y as i16; 256]);
    }

    let mut queue: VecDeque<[i32; 3]> = VecDeque::new();
    for &(cx, cz) in &coords {
        let chunk = &world.chunks[&(cx, cz)];
        let blk_out = block.get_mut(&(cx, cz)).unwrap();
        for y in LIGHT_MIN_Y..LIGHT_MAX_Y {
            for lz in 0..16 {
                for lx in 0..16 {
                    let b = chunk.get(lx, y, lz);
                    let em = world.table.get(b).emission();
                    if em > 0 {
                        let idx = TestChunk::cell_index(lx, y, lz);
                        blk_out[idx] = em;
                        queue.push_back([(cx << 4) + lx as i32, y, (cz << 4) + lz as i32]);
                    }
                }
            }
        }
    }
    let dirs = [
        [0, -1, 0],
        [0, 1, 0],
        [0, 0, -1],
        [0, 0, 1],
        [-1, 0, 0],
        [1, 0, 0],
    ];
    while let Some(p) = queue.pop_front() {
        let level = block[&(p[0] >> 4, p[2] >> 4)]
            [TestChunk::cell_index((p[0] & 15) as usize, p[1], (p[2] & 15) as usize)];
        if level <= 1 {
            continue;
        }
        for d in dirs {
            let q = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
            let Some(qb) = world.block(q[0], q[1], q[2]) else {
                continue;
            };
            let opt = world.table.get(qb);
            if opt.is_opaque() {
                continue;
            }
            let cost = opt.block_step_cost();
            if level <= cost {
                continue;
            }
            let cand = level - cost;
            let qi = TestChunk::cell_index((q[0] & 15) as usize, q[1], (q[2] & 15) as usize);
            let slot = &mut block.get_mut(&(q[0] >> 4, q[2] >> 4)).unwrap()[qi];
            if cand > *slot {
                *slot = cand;
                queue.push_back(q);
            }
        }
    }

    if has_skylight {
        for &(cx, cz) in &coords {
            let chunk = &world.chunks[&(cx, cz)];
            let sky_out = sky.get_mut(&(cx, cz)).unwrap();
            let sources = sky_sources.get_mut(&(cx, cz)).unwrap();
            for lz in 0..16 {
                for lx in 0..16 {
                    let mut source = LIGHT_MIN_Y;
                    for y in (LIGHT_MIN_Y..LIGHT_MAX_Y).rev() {
                        if world.table.get(chunk.get(lx, y, lz)).blocks_direct_sky() {
                            source = y + 1;
                            break;
                        }
                    }
                    sources[(lz << 4) | lx] = source as i16;
                    for y in source..LIGHT_MAX_Y {
                        let idx = TestChunk::cell_index(lx, y, lz);
                        sky_out[idx] = LIGHT_MAX_LEVEL;
                    }
                    if source == LIGHT_MAX_Y {
                        let top_b = chunk.get(lx, LIGHT_MAX_Y - 1, lz);
                        if !world.table.get(top_b).is_opaque() {
                            let idx = TestChunk::cell_index(lx, LIGHT_MAX_Y - 1, lz);
                            sky_out[idx] = LIGHT_MAX_LEVEL - 1;
                            queue.push_back([
                                (cx << 4) + lx as i32,
                                LIGHT_MAX_Y - 1,
                                (cz << 4) + lz as i32,
                            ]);
                        }
                    }
                }
            }
        }
        for &(cx, cz) in &coords {
            let sources = &sky_sources[&(cx, cz)];
            let lookup_source = |wx: i32, wz: i32| -> i32 {
                sky_sources
                    .get(&(wx >> 4, wz >> 4))
                    .map_or(LIGHT_MIN_Y, |s| {
                        i32::from(s[(((wz & 15) as usize) << 4) | ((wx & 15) as usize)])
                    })
            };
            for lz in 0..16 {
                let wz = (cz << 4) + lz as i32;
                for lx in 0..16 {
                    let wx = (cx << 4) + lx as i32;
                    let own = i32::from(sources[(lz << 4) | lx]);
                    if own >= LIGHT_MAX_Y {
                        continue;
                    }
                    let max_nb = own
                        .max(lookup_source(wx - 1, wz))
                        .max(lookup_source(wx + 1, wz))
                        .max(lookup_source(wx, wz - 1))
                        .max(lookup_source(wx, wz + 1));
                    let end = if max_nb > own {
                        max_nb.min(LIGHT_MAX_Y)
                    } else if own > LIGHT_MIN_Y {
                        own + 1
                    } else {
                        own
                    };
                    for y in own..end {
                        queue.push_back([wx, y, wz]);
                    }
                }
            }
        }
        while let Some(p) = queue.pop_front() {
            let level = sky[&(p[0] >> 4, p[2] >> 4)]
                [TestChunk::cell_index((p[0] & 15) as usize, p[1], (p[2] & 15) as usize)];
            if level <= 1 {
                continue;
            }
            let cand = level - 1;
            for d in dirs {
                let q = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
                let Some(qb) = world.block(q[0], q[1], q[2]) else {
                    continue;
                };
                if world.table.get(qb).is_opaque() {
                    continue;
                }
                let qi = TestChunk::cell_index((q[0] & 15) as usize, q[1], (q[2] & 15) as usize);
                let slot = &mut sky.get_mut(&(q[0] >> 4, q[2] >> 4)).unwrap()[qi];
                if cand > *slot {
                    *slot = cand;
                    queue.push_back(q);
                }
            }
        }
    }

    ReferenceLight {
        sky,
        block,
        sky_sources,
    }
}

fn assert_world_matches_reference(world: &TestWorld, has_skylight: bool, label: &str) {
    let reference = solve_reference(world, has_skylight);
    let mut coords: Vec<(i32, i32)> = world.chunks.keys().copied().collect();
    coords.sort_unstable();
    for (cx, cz) in coords {
        let col = world
            .chunk_light(cx, cz)
            .unwrap_or_else(|| panic!("{label}: chunk ({cx}, {cz}) missing light"));
        let ref_sky = &reference.sky[&(cx, cz)];
        let ref_blk = &reference.block[&(cx, cz)];
        let ref_src = &reference.sky_sources[&(cx, cz)];
        for lz in 0..16 {
            for lx in 0..16 {
                assert_eq!(
                    col.sky_source(lx, lz),
                    ref_src[(lz << 4) | lx],
                    "{label}: sky_source mismatch at ({}, {})",
                    (cx << 4) + lx as i32,
                    (cz << 4) + lz as i32
                );
            }
        }
        for y in LIGHT_MIN_Y..LIGHT_MAX_Y {
            for lz in 0..16 {
                let wz = (cz << 4) + lz as i32;
                for lx in 0..16 {
                    let wx = (cx << 4) + lx as i32;
                    let idx = TestChunk::cell_index(lx, y, lz);
                    assert_eq!(
                        col.sky_light(wx, y, wz),
                        ref_sky[idx],
                        "{label}: sky mismatch at ({wx}, {y}, {wz})"
                    );
                    assert_eq!(
                        col.block_light(wx, y, wz),
                        ref_blk[idx],
                        "{label}: block mismatch at ({wx}, {y}, {wz})"
                    );
                    let expected_see_sky = has_skylight && y >= i32::from(ref_src[(lz << 4) | lx]);
                    assert_eq!(
                        col.can_see_sky(wx, y, wz, has_skylight),
                        expected_see_sky,
                        "{label}: can_see_sky mismatch at ({wx}, {y}, {wz})"
                    );
                }
            }
        }
    }
}

#[test]
fn optical_contracts_validate_pack_compact_and_query_bounds() {
    assert_eq!(
        LightOpticalCell::new(16, false, 0, false),
        Err(KernelError::EmissionOutOfRange)
    );
    assert_eq!(
        LightOpticalCell::new(0, false, 2, false),
        Err(KernelError::InvalidRegistry)
    );
    assert_eq!(
        LightOpticalTable::try_new(Vec::new()),
        Err(KernelError::InvalidRegistry)
    );

    let cell = LightOpticalCell::new(13, true, 1, true).unwrap();
    assert_eq!(cell.emission(), 13);
    assert!(cell.is_opaque());
    assert_eq!(cell.block_step_cost(), 2);
    assert!(cell.blocks_direct_sky());
    assert!(cell.differs(LightOpticalCell::TRANSPARENT));

    let table = test_table();
    assert_eq!(table.get(u16::MAX), LightOpticalCell::TRANSPARENT);
    assert!(!table.differs(AIR, GLASS));
    assert!(table.differs(AIR, LEAVES));
    assert!(table.differs(AIR, WATER));
    assert!(table.differs(TORCH, GLOWSTONE));

    let uniform = LightSection::from_array(Box::new([0xA5; 4096]));
    assert_eq!(uniform, LightSection::Uniform(0xA5));
    assert_eq!(uniform.sky(123), 0xA);
    assert_eq!(uniform.block(123), 0x5);

    let mut arr = Box::new([0xF0; 4096]);
    arr[77] = 0x3C;
    let dense = LightSection::from_array(arr);
    assert!(matches!(dense, LightSection::Dense(_)));
    assert_eq!(dense.sky(77), 3);
    assert_eq!(dense.block(77), 12);

    let col = ChunkLightColumn::uniform(0xF0, 10);
    assert_eq!(col.sky_light(-1, LIGHT_MIN_Y - 1, -1), 0);
    assert_eq!(col.sky_light(-1, LIGHT_MAX_Y, -1), 0);
    assert_eq!(col.block_light(-1, LIGHT_MIN_Y - 1, -1), 0);
    assert_eq!(col.block_light(-1, LIGHT_MAX_Y, -1), 0);
    assert!(!col.can_see_sky(-1, LIGHT_MIN_Y - 1, -1, true));
    assert!(col.can_see_sky(-1, LIGHT_MAX_Y, -1, true));
    assert!(!col.can_see_sky(-1, LIGHT_MAX_Y, -1, false));
    assert!(!col.can_see_sky(-1, 9, -1, true));
    assert!(col.can_see_sky(-1, 10, -1, true));
}

#[test]
fn initial_chunk_light_matches_reference_across_emitters_canopies_water_and_dimensions() {
    let table = test_table();
    let mut world = TestWorld::new(table);
    for cz in -1..=1 {
        for cx in -1..=1 {
            world.add_chunk(cx, cz);
        }
    }

    world.fill_box([-16, 0, -16], [31, 0, 31], STONE);
    world.fill_box([2, 6, 2], [18, 6, 14], STONE);
    world.fill_box([2, 1, 2], [2, 5, 14], STONE);
    world.fill_box([2, 1, 2], [18, 5, 2], STONE);
    world.fill_box([2, 1, 14], [18, 5, 14], STONE);
    world.fill_box([14, 1, 3], [14, 5, 13], WATER);

    world.fill_box([-6, 10, -6], [-2, 10, -2], GLASS);
    world.fill_box([-6, 1, -6], [-6, 9, -2], STONE);
    world.fill_box([-2, 1, -6], [-2, 9, -2], STONE);
    world.fill_box([4, 12, -10], [10, 12, -4], LEAVES);

    world.fill_box([4, 319, 4], [7, 319, 7], LEAVES);
    world.fill_box([8, 319, 4], [10, 319, 7], STONE);

    world.set_block(4, 2, 8, TORCH);
    world.set_block(8, 2, 8, GLOWSTONE);
    world.set_block(12, 2, 8, MAGMA);
    world.set_block(17, 2, 8, REDSTONE_TORCH);
    world.set_block(14, 3, 8, WATERLOGGED_LANTERN);
    world.set_block(14, 3, 10, SOUL_LANTERN_WET);
    world.set_block(-1, 2, 5, GLOWSTONE);

    let mut scratch = LightFieldScratch::new();
    world.light_all_chunks(true, &mut scratch);
    assert_world_matches_reference(&world, true, "overworld initial 3x3");

    let center = world.chunk_light(0, 0).unwrap();
    assert_eq!(center.sky_source(5, 5), 320);
    assert_eq!(center.sky_light(5, 319, 5), 14);
    assert_eq!(center.sky_light(5, 318, 5), 13);
    assert_eq!(center.sky_light(9, 319, 5), 0);
    assert_eq!(center.block_light(8, 2, 8), 15);
    assert_eq!(center.block_light(12, 2, 8), 3);

    world.light_all_chunks(false, &mut scratch);
    assert_world_matches_reference(&world, false, "depths initial 3x3");
    assert_eq!(world.chunk_light(0, 0).unwrap().sky_light(0, 200, 0), 0);
    assert!(
        !world
            .chunk_light(0, 0)
            .unwrap()
            .can_see_sky(0, 200, 0, false)
    );
}

#[test]
fn initial_chunk_light_handles_all_leaves_top_of_world_and_uniform_emitting_section() {
    let table = test_table();
    let mut world = TestWorld::new(table);
    world.add_chunk(0, 0);
    world.fill_box([0, 319, 0], [15, 319, 15], LEAVES);
    world.fill_box([0, -64, 0], [15, -49, 15], GLOWSTONE);

    let mut scratch = LightFieldScratch::new();
    world.light_all_chunks(true, &mut scratch);
    assert_world_matches_reference(&world, true, "all-leaves y=319 + uniform glowstone");
    let col = world.chunk_light(0, 0).unwrap();
    assert_eq!(col.sky_light(8, 319, 8), 14);
    assert_eq!(col.sky_light(8, 318, 8), 13);
    assert_eq!(col.block_light(8, -48, 8), 14);
}

#[test]
fn incremental_relight_positions_matches_reference_across_all_edit_kinds() {
    let table = test_table();
    let mut world = TestWorld::new(table.clone());
    for cz in 0..=1 {
        for cx in 0..=1 {
            world.add_chunk(cx, cz);
        }
    }
    world.fill_box([0, 0, 0], [31, 0, 31], STONE);
    world.fill_box([10, 6, 10], [22, 6, 22], STONE);
    world.fill_box([10, 1, 10], [10, 5, 22], STONE);
    world.fill_box([22, 1, 10], [22, 5, 22], STONE);
    world.fill_box([10, 1, 10], [22, 5, 10], STONE);
    world.fill_box([10, 1, 22], [22, 5, 22], STONE);

    let mut scratch = LightFieldScratch::new();
    world.light_all_chunks(true, &mut scratch);
    assert_world_matches_reference(&world, true, "relight base");

    let mut apply = |world: &mut TestWorld, edits: &[([i32; 3], u16)], label: &str| {
        let mut positions = Vec::with_capacity(edits.len());
        for &(pos, block) in edits {
            world.set_block(pos[0], pos[1], pos[2], block);
            positions.push(pos);
        }
        relight_positions(world, &table, &positions, true, &mut scratch);
        assert_world_matches_reference(world, true, label);
    };

    apply(&mut world, &[([15, 2, 16], TORCH)], "place torch");
    apply(&mut world, &[([15, 2, 16], AIR)], "break torch");
    assert!(matches!(
        **world.chunk_light(0, 0).unwrap().section(20),
        LightSection::Uniform(0xF0)
    ));

    apply(
        &mut world,
        &[
            ([15, 2, 16], GLOWSTONE),
            ([16, 2, 16], MAGMA),
            ([14, 2, 16], TORCH),
        ],
        "place overlapping emitters",
    );
    apply(
        &mut world,
        &[([16, 2, 16], REDSTONE_TORCH)],
        "magma -> redstone torch next to glowstone",
    );
    apply(
        &mut world,
        &[([15, 2, 16], AIR)],
        "break glowstone leaving torch and redstone torch",
    );
    apply(
        &mut world,
        &[([14, 2, 16], AIR), ([15, 2, 16], GLOWSTONE)],
        "batch swap emitters",
    );

    let mut wall_edits = Vec::new();
    for y in 1..=5 {
        for z in 11..=21 {
            wall_edits.push(([17, y, z], STONE));
        }
    }
    apply(&mut world, &wall_edits, "place stone wall");
    for (_, b) in &mut wall_edits {
        *b = WATER;
    }
    apply(&mut world, &wall_edits, "replace wall with water");
    for (_, b) in &mut wall_edits {
        *b = AIR;
    }
    apply(&mut world, &wall_edits, "clear water curtain");

    apply(
        &mut world,
        &[([15, 6, 16], AIR), ([16, 6, 16], AIR)],
        "open roof",
    );
    apply(
        &mut world,
        &[([15, 6, 16], LEAVES), ([16, 6, 16], GLASS)],
        "roof leaves + glass",
    );
    apply(
        &mut world,
        &[([15, 6, 16], STONE), ([16, 6, 16], STONE)],
        "close roof",
    );

    let mut crater = Vec::new();
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                crater.push(([15 + dx, 5 + dy, 16 + dz], AIR));
            }
        }
    }
    apply(&mut world, &crater, "explosion crater batch");

    apply(
        &mut world,
        &[([15, 319, 16], LEAVES)],
        "y=319 air -> leaves",
    );
    apply(
        &mut world,
        &[([15, 319, 16], STONE)],
        "y=319 leaves -> stone",
    );
    apply(
        &mut world,
        &[([15, 319, 16], LEAVES)],
        "y=319 stone -> leaves",
    );
    apply(&mut world, &[([15, 319, 16], AIR)], "y=319 leaves -> air");

    world.light_all_chunks(false, &mut scratch);
    world.set_block(15, 2, 16, AIR);
    world.set_block(18, 2, 18, TORCH);
    relight_positions(
        &mut world,
        &table,
        &[[15, 2, 16], [18, 2, 18]],
        false,
        &mut scratch,
    );
    assert_world_matches_reference(&world, false, "depths incremental relight");
}

#[test]
fn propagate_chunk_seams_converges_in_any_load_order_including_u_tunnel() {
    let table = test_table();
    let mut full = TestWorld::new(table.clone());
    for cz in 0..=1 {
        for cx in 0..=1 {
            full.add_chunk(cx, cz);
        }
    }
    full.fill_box([0, 0, 0], [31, 0, 31], STONE);
    full.fill_box([8, 5, 8], [24, 5, 24], STONE);
    full.fill_box([8, 1, 8], [8, 4, 24], STONE);
    full.fill_box([24, 1, 8], [24, 4, 24], STONE);
    full.fill_box([8, 1, 8], [24, 4, 8], STONE);
    full.fill_box([8, 1, 24], [24, 4, 24], STONE);
    full.fill_box([12, 1, 9], [12, 4, 15], STONE);
    full.set_block(10, 2, 15, GLOWSTONE);
    full.set_block(16, 5, 16, AIR);
    full.set_block(16, 2, 15, TORCH);

    let orders = [
        [(0, 0), (1, 0), (1, 1), (0, 1)],
        [(1, 1), (0, 1), (1, 0), (0, 0)],
        [(0, 0), (1, 1), (1, 0), (0, 1)],
    ];
    let mut scratch = LightFieldScratch::new();
    for (idx, order) in orders.iter().enumerate() {
        let mut streaming = TestWorld::new(table.clone());
        for &(cx, cz) in order {
            let chunk = full.chunks[&(cx, cz)].clone();
            streaming.insert_and_light_chunk(cx, cz, chunk, true, &mut scratch);
        }
        assert_world_matches_reference(&streaming, true, &format!("stream order {idx}"));
    }
}

#[test]
fn relight_removed_chunk_seams_clears_leaked_light_and_preserves_local_sources() {
    let table = test_table();
    let mut world = TestWorld::new(table.clone());
    for cz in 0..=1 {
        for cx in 0..=1 {
            world.add_chunk(cx, cz);
        }
    }
    world.fill_box([0, 0, 0], [31, 0, 31], STONE);

    world.fill_box([16, 6, 0], [31, 6, 15], STONE);
    world.fill_box([16, 319, 2], [20, 319, 6], LEAVES);
    world.set_block(15, 2, 8, GLOWSTONE);
    world.set_block(16, 2, 8, REDSTONE_TORCH);
    world.set_block(15, 2, 15, TORCH);
    world.fill_box([0, 6, 16], [31, 6, 31], STONE);

    let mut scratch = LightFieldScratch::new();
    world.light_all_chunks(true, &mut scratch);
    assert_world_matches_reference(&world, true, "before chunk retirement");

    assert!(world.chunk_light(1, 0).unwrap().sky_light(16, 3, 4) > 0);
    assert_eq!(world.chunk_light(1, 0).unwrap().block_light(16, 2, 8), 14);

    world.remove_chunk_and_relight(0, 0, true, &mut scratch);
    assert_world_matches_reference(&world, true, "after chunk (0, 0) retirement");

    assert_eq!(world.chunk_light(1, 0).unwrap().block_light(16, 2, 8), 7);
    assert_eq!(world.chunk_light(1, 0).unwrap().sky_light(16, 3, 4), 0);
    assert_eq!(world.chunk_light(1, 0).unwrap().sky_light(16, 319, 4), 14);
}

#[test]
fn coordinate_boundaries_do_not_overflow_at_i32_limits() {
    let table = test_table();
    let mut world = TestWorld::new(table.clone());
    let mut scratch = LightFieldScratch::new();

    for (cx, cz) in [(i32::MAX, 0), (i32::MIN, 0), (i32::MAX >> 4, i32::MIN >> 4)] {
        world.insert_and_light_chunk(cx, cz, TestChunk::empty(), true, &mut scratch);
    }

    let edge_cx = i32::MAX >> 4;
    let edge_cz = i32::MIN >> 4;
    let edge_x = i32::MAX;
    let edge_z = i32::MIN;
    world.set_block(edge_x, 64, edge_z, GLOWSTONE);
    relight_positions(
        &mut world,
        &table,
        &[[edge_x, 64, edge_z]],
        true,
        &mut scratch,
    );
    let edge_col = world.chunk_light(edge_cx, edge_cz).expect("edge chunk lit");
    assert_eq!(edge_col.block_light(edge_x, 64, edge_z), 15);
    assert_eq!(edge_col.block_light(edge_x - 1, 64, edge_z), 14);
    assert_eq!(edge_col.block_light(edge_x, 64, edge_z + 1), 14);

    world.set_block(edge_x, 64, edge_z, AIR);
    relight_positions(
        &mut world,
        &table,
        &[[edge_x, 64, edge_z]],
        true,
        &mut scratch,
    );
    assert_eq!(
        world
            .chunk_light(edge_cx, edge_cz)
            .unwrap()
            .block_light(edge_x - 1, 64, edge_z),
        0
    );

    world.remove_chunk_and_relight(i32::MAX, 0, true, &mut scratch);
}
