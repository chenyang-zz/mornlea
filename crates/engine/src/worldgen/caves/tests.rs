use super::super::{
    CHUNK_VOLUME, Materials, OVERWORLD_WATER_TOP, SECTION_SHIFT, SECTION_SIZE, TerrainPreset,
    WORLD_MAX_Y, WORLD_MIN_Y, WorldgenParams, dense_index,
};
use super::aquifer::{
    CarvedFill, DEEP_LAVA_MAX_Y, LAVA_SPRING_MIN_Y, WATER_SPRING_MAX_Y, aquifer_fill,
    spring_candidate, spring_cavity_matches,
};
use super::carver::{canyon_only_mask_for, cave_only_mask_for};
use super::noise::{classify_noise_cave_at, column_noise_info};
use crate::native::contracts::world::{OverworldBiomes, OverworldUnderground, OverworldVegetation};
use std::collections::{BTreeSet, VecDeque};
use std::time::Instant;

const SNOW_LAYER: u16 = 85;
const LAVA: u16 = 90;
const DEEPSLATE: u16 = 91;
const TEST_BIOMES: OverworldBiomes = OverworldBiomes {
    plains: 0,
    forest: 1,
    birch_forest: 2,
    taiga: 3,
    desert: 4,
    snowy_plains: 5,
    swamp: 6,
    ocean: 7,
    beach: 8,
    mountains: 9,
    jungle: 10,
    savanna: 11,
};
const TEST_VEGETATION: OverworldVegetation = OverworldVegetation {
    birch_log: 110,
    spruce_log: 111,
    jungle_log: 112,
    acacia_log: 113,
    birch_leaves: 114,
    spruce_leaves: 115,
    jungle_leaves: 116,
    acacia_leaves: 117,
    dandelion: 118,
    poppy: 119,
    blue_orchid: 120,
    allium: 121,
    azure_bluet: 122,
    oxeye_daisy: 123,
    cornflower: 124,
    lily_of_the_valley: 125,
    fern: 126,
    tall_grass_lower: 127,
    tall_grass_upper: 128,
    large_fern_lower: 129,
    large_fern_upper: 130,
    sugar_cane: 131,
    cactus: 132,
    brown_mushroom: 133,
    red_mushroom: 134,
    pumpkin: 135,
    melon: 136,
};
const TEST_UNDERGROUND: OverworldUnderground = OverworldUnderground {
    deepslate: DEEPSLATE,
    sandstone: 105,
    copper_ore: 93,
    gold_ore: 94,
    redstone_ore: 95,
    lapis_ore: 96,
    diamond_ore: 97,
    deepslate_coal_ore: 98,
    deepslate_iron_ore: 99,
    deepslate_copper_ore: 100,
    deepslate_gold_ore: 101,
    deepslate_redstone_ore: 102,
    deepslate_lapis_ore: 103,
    deepslate_diamond_ore: 104,
};

fn shuffled_perm(seed: i64) -> [u8; 512] {
    let mut base: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut state = (seed as u64) | 1;
    for i in (1..256usize).rev() {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let j = (state >> 33) as usize % (i + 1);
        base.swap(i, j);
    }
    std::array::from_fn(|i| base[i & 255])
}

fn overworld_params(seed: i64, fluid_enabled: bool) -> WorldgenParams {
    let materials = Materials {
        air: 0,
        stone: 1,
        dirt: 2,
        grass: 3,
        bedrock: 4,
        snow: 5,
        sand: 6,
        clay: 7,
        gravel: 8,
        iron_ore: 9,
        coal_ore: 10,
        oak_log: 11,
        leaves: 12,
        water: if fluid_enabled { 13 } else { 0 },
        short_grass: 14,
    };
    WorldgenParams {
        seed,
        preset: TerrainPreset::Overworld {
            snow_layer: SNOW_LAYER,
            lava: if fluid_enabled { LAVA } else { 0 },
            underground: TEST_UNDERGROUND,
            biomes: TEST_BIOMES,
            vegetation: TEST_VEGETATION,
            leaf_distances: None,
        },
        materials,
        perm: shuffled_perm(seed),
    }
}

#[test]
fn overworld_underground_void_ratio_and_bedrock_integrity() {
    let params = overworld_params(42, true);
    let m = params.materials;
    let mut dense = vec![0u16; CHUNK_VOLUME];
    let mut total_underground = 0usize;
    let mut carved_air = 0usize;
    let mut carved_water = 0usize;
    let mut carved_lava = 0usize;

    let mut gen_secs = 0.0f64;
    let mut chunks = 0usize;
    for cz in -2..2 {
        for cx in -2..2 {
            let started = Instant::now();
            params.generate_chunk(cx, cz, &mut dense);
            gen_secs += started.elapsed().as_secs_f64();
            chunks += 1;
            let base_x = cx << SECTION_SHIFT;
            let base_z = cz << SECTION_SHIFT;
            for lz in 0..SECTION_SIZE {
                for lx in 0..SECTION_SIZE {
                    assert_eq!(
                        dense[dense_index(lx, WORLD_MIN_Y, lz)],
                        m.bedrock,
                        "bedrock broken at ({},{})",
                        base_x + lx,
                        base_z + lz
                    );
                    let height = params.height_at(base_x + lx, base_z + lz);
                    let top = (height - 4).max(WORLD_MIN_Y);
                    for y in (WORLD_MIN_Y + 1)..=top {
                        total_underground += 1;
                        let b = dense[dense_index(lx, y, lz)];
                        if b == m.air {
                            carved_air += 1;
                        } else if b == m.water {
                            carved_water += 1;
                        } else if b == LAVA {
                            carved_lava += 1;
                        }
                    }
                }
            }
        }
    }
    let elapsed_ms = gen_secs * 1000.0;
    let carved_total = carved_air + carved_water + carved_lava;
    let ratio = carved_total as f64 / total_underground as f64;
    eprintln!(
        "[cave_stats] chunks={chunks} ms_per_chunk={:.2} underground_carved={:.2}% (air={carved_air} water={carved_water} lava={carved_lava} total={total_underground})",
        elapsed_ms / chunks as f64,
        ratio * 100.0,
    );
    assert!(
        (0.08..0.38).contains(&ratio),
        "underground void ratio {ratio:.3} out of healthy range (carved={carved_total} total={total_underground})"
    );
}

#[test]
fn overworld_caves_form_connected_multi_chunk_network() {
    let params = overworld_params(42, true);
    let m = params.materials;
    const SPAN: usize = 4;
    const ORIGIN_CX: i32 = -2;
    const ORIGIN_CZ: i32 = -2;
    const SIZE_XZ: usize = SPAN * (SECTION_SIZE as usize);
    const MIN_Y: i32 = WORLD_MIN_Y + 1;
    const MAX_Y: i32 = 80;
    const SIZE_Y: usize = (MAX_Y - MIN_Y + 1) as usize;

    let mut is_air = vec![false; SIZE_XZ * SIZE_Y * SIZE_XZ];
    let idx = |x: usize, y: usize, z: usize| (y * SIZE_XZ + z) * SIZE_XZ + x;
    let mut dense = vec![0u16; CHUNK_VOLUME];
    for dz in 0..SPAN {
        for dx in 0..SPAN {
            let cx = ORIGIN_CX + dx as i32;
            let cz = ORIGIN_CZ + dz as i32;
            params.generate_chunk(cx, cz, &mut dense);
            let base_x = cx << SECTION_SHIFT;
            let base_z = cz << SECTION_SHIFT;
            for lz in 0..SECTION_SIZE {
                for lx in 0..SECTION_SIZE {
                    let gx = dx * 16 + lx as usize;
                    let gz = dz * 16 + lz as usize;
                    let top = (params.height_at(base_x + lx, base_z + lz) - 3).min(MAX_Y);
                    for y in MIN_Y..=top {
                        if dense[dense_index(lx, y, lz)] == m.air {
                            is_air[idx(gx, (y - MIN_Y) as usize, gz)] = true;
                        }
                    }
                }
            }
        }
    }

    let mut visited = vec![false; is_air.len()];
    let mut queue = VecDeque::new();
    let mut best_voxels = 0usize;
    let mut best_chunks = 0usize;
    let mut best_y_span = 0i32;

    for y in 0..SIZE_Y {
        for z in 0..SIZE_XZ {
            for x in 0..SIZE_XZ {
                let start = idx(x, y, z);
                if !is_air[start] || visited[start] {
                    continue;
                }
                visited[start] = true;
                queue.push_back((x, y, z));
                let mut count = 0usize;
                let mut min_y = i32::MAX;
                let mut max_y = i32::MIN;
                let mut touched_chunks = BTreeSet::new();
                while let Some((cx, cy, cz)) = queue.pop_front() {
                    count += 1;
                    let wy = MIN_Y + cy as i32;
                    min_y = min_y.min(wy);
                    max_y = max_y.max(wy);
                    touched_chunks.insert((cx / 16, cz / 16));
                    let neighbors = [
                        (cx.wrapping_sub(1), cy, cz),
                        (cx + 1, cy, cz),
                        (cx, cy.wrapping_sub(1), cz),
                        (cx, cy + 1, cz),
                        (cx, cy, cz.wrapping_sub(1)),
                        (cx, cy, cz + 1),
                    ];
                    for (nx, ny, nz) in neighbors {
                        if nx >= SIZE_XZ || ny >= SIZE_Y || nz >= SIZE_XZ {
                            continue;
                        }
                        let ni = idx(nx, ny, nz);
                        if is_air[ni] && !visited[ni] {
                            visited[ni] = true;
                            queue.push_back((nx, ny, nz));
                        }
                    }
                }
                if count > best_voxels {
                    best_voxels = count;
                    best_chunks = touched_chunks.len();
                    best_y_span = max_y - min_y + 1;
                }
            }
        }
    }

    eprintln!(
        "[cave_bfs] largest_component={best_voxels} chunks_spanned={best_chunks}/16 y_span={best_y_span}"
    );
    assert!(
        best_voxels >= 2000,
        "largest cave component too small: {best_voxels}"
    );
    assert!(
        best_chunks >= 4,
        "cave network should cross multiple chunk boundaries, spanned={best_chunks}"
    );
    assert!(
        best_y_span >= 25,
        "cave network vertical span too shallow: {best_y_span}"
    );
}

#[test]
fn overworld_caves_include_cheese_spaghetti_noodle_worm_and_canyon() {
    let params = overworld_params(42, true);
    let mut cheese_hits = 0usize;
    let mut spag_hits = 0usize;
    let mut noodle_hits = 0usize;
    let mut pillar_blocks = 0usize;
    let mut inland_cols = 0usize;
    let mut entrance_cols = 0usize;
    let mut surface_openings = 0usize;

    for cz in -3..3 {
        for cx in -3..3 {
            let base_x = cx << SECTION_SHIFT;
            let base_z = cz << SECTION_SHIFT;
            for lz in (0..SECTION_SIZE).step_by(2) {
                for lx in (0..SECTION_SIZE).step_by(2) {
                    let wx = base_x + lx;
                    let wz = base_z + lz;
                    let surface_y = params.height_at(wx, wz);
                    if surface_y > OVERWORLD_WATER_TOP + 3 {
                        inland_cols += 1;
                        let info = column_noise_info(&params, wx, wz, surface_y);
                        if info.entrance {
                            entrance_cols += 1;
                        }
                        if params.overworld_surface_carved(wx, surface_y, wz) {
                            surface_openings += 1;
                        }
                        if info.pillar_pen > 0.0 {
                            pillar_blocks += 1;
                        }
                    }
                    for y in (-56..=44).step_by(4) {
                        if y > surface_y {
                            break;
                        }
                        let (c, s, n) = classify_noise_cave_at(&params, wx, y, wz, surface_y);
                        cheese_hits += usize::from(c);
                        spag_hits += usize::from(s);
                        noodle_hits += usize::from(n);
                    }
                }
            }
        }
    }

    let mut worm_carved = 0usize;
    let mut canyon_carved = 0usize;
    let mut max_canyon_col_height = 0i32;
    for cz in -5..5 {
        for cx in -5..5 {
            let worm = cave_only_mask_for(params.seed, cx, cz);
            let canyon = canyon_only_mask_for(params.seed, cx, cz);
            if !worm.is_empty() {
                for lz in 0..SECTION_SIZE {
                    for lx in 0..SECTION_SIZE {
                        for y in (WORLD_MIN_Y + 1)..=70 {
                            worm_carved += usize::from(worm.is_carved(lx, y, lz));
                        }
                    }
                }
            }
            if !canyon.is_empty() {
                for lz in 0..SECTION_SIZE {
                    for lx in 0..SECTION_SIZE {
                        let mut col_h = 0i32;
                        for y in (WORLD_MIN_Y + 1)..=90 {
                            if canyon.is_carved(lx, y, lz) {
                                canyon_carved += 1;
                                col_h += 1;
                            }
                        }
                        max_canyon_col_height = max_canyon_col_height.max(col_h);
                    }
                }
            }
        }
    }

    let entrance_ratio = entrance_cols as f64 / inland_cols.max(1) as f64;
    eprintln!(
        "[cave_types] cheese={cheese_hits} spag={spag_hits} noodle={noodle_hits} worm={worm_carved} canyon={canyon_carved} max_canyon_h={max_canyon_col_height} entrance_ratio={:.2}% surface_openings={surface_openings}",
        entrance_ratio * 100.0,
    );
    assert!(cheese_hits > 0, "expected cheese caverns");
    assert!(spag_hits > 0, "expected spaghetti tunnels");
    assert!(noodle_hits > 0, "expected noodle tunnels");
    assert!(pillar_blocks > 0, "expected stone pillar columns");
    assert!(worm_carved > 0, "expected worm CaveCarver tunnels");
    assert!(canyon_carved > 0, "expected CanyonCarver ravines");
    assert!(
        max_canyon_col_height >= 15,
        "canyon should carve tall vertical ravines, max_h={max_canyon_col_height}"
    );
    assert!(
        (0.06..0.28).contains(&entrance_ratio),
        "inland entrance gate ratio {entrance_ratio:.3} out of sparse range"
    );
    assert!(surface_openings > 0, "expected walk-in surface cave mouths");
}

#[test]
fn overworld_underground_fluids_aquifers_and_springs_respect_fluid_gate() {
    let wet = overworld_params(42, true);
    let dry = overworld_params(42, false);
    let m = wet.materials;
    let mut dense_wet = vec![0u16; CHUNK_VOLUME];
    let mut dense_dry = vec![0u16; CHUNK_VOLUME];

    let mut deep_lava = 0usize;
    let mut elevated_lava = 0usize;
    let mut underground_water = 0usize;
    let mut water_springs = 0usize;
    let mut lava_springs = 0usize;
    let mut barriers = 0usize;

    for cz in -3..3 {
        for cx in -3..3 {
            wet.generate_chunk(cx, cz, &mut dense_wet);
            dry.generate_chunk(cx, cz, &mut dense_dry);
            assert!(
                !dense_dry.contains(&m.water) && !dense_dry.contains(&LAVA),
                "dry overworld chunk ({cx},{cz}) must not contain water or lava"
            );
            let base_x = cx << SECTION_SHIFT;
            let base_z = cz << SECTION_SHIFT;
            for lz in 0..SECTION_SIZE {
                for lx in 0..SECTION_SIZE {
                    let wx = base_x + lx;
                    let wz = base_z + lz;
                    let height = wet.height_at(wx, wz);
                    for y in (WORLD_MIN_Y + 1)..=height {
                        let b = dense_wet[dense_index(lx, y, lz)];
                        if y <= DEEP_LAVA_MAX_Y {
                            if b == LAVA {
                                deep_lava += 1;
                            }
                            assert_ne!(
                                b, m.air,
                                "deep cave cell ({wx},{y},{wz}) must be filled with lava"
                            );
                        } else if y <= height - 6 {
                            if b == LAVA {
                                elevated_lava += 1;
                                if y >= LAVA_SPRING_MIN_Y
                                    && spring_candidate(wet.seed, wx, y, wz, m.water, LAVA, m.air)
                                        == Some(LAVA)
                                {
                                    let above = wet.overworld_pre_spring_block(wx, y + 1, wz, LAVA);
                                    let below = wet.overworld_pre_spring_block(wx, y - 1, wz, LAVA);
                                    let horiz = [
                                        wet.overworld_pre_spring_block(wx - 1, y, wz, LAVA),
                                        wet.overworld_pre_spring_block(wx + 1, y, wz, LAVA),
                                        wet.overworld_pre_spring_block(wx, y, wz - 1, LAVA),
                                        wet.overworld_pre_spring_block(wx, y, wz + 1, LAVA),
                                    ];
                                    if spring_cavity_matches(
                                        above, below, horiz, m.air, m.water, LAVA,
                                    ) {
                                        lava_springs += 1;
                                    }
                                }
                            } else if b == m.water {
                                underground_water += 1;
                                if y <= WATER_SPRING_MAX_Y
                                    && spring_candidate(wet.seed, wx, y, wz, m.water, LAVA, m.air)
                                        == Some(m.water)
                                {
                                    let above = wet.overworld_pre_spring_block(wx, y + 1, wz, LAVA);
                                    let below = wet.overworld_pre_spring_block(wx, y - 1, wz, LAVA);
                                    let horiz = [
                                        wet.overworld_pre_spring_block(wx - 1, y, wz, LAVA),
                                        wet.overworld_pre_spring_block(wx + 1, y, wz, LAVA),
                                        wet.overworld_pre_spring_block(wx, y, wz - 1, LAVA),
                                        wet.overworld_pre_spring_block(wx, y, wz + 1, LAVA),
                                    ];
                                    if spring_cavity_matches(
                                        above, below, horiz, m.air, m.water, LAVA,
                                    ) {
                                        water_springs += 1;
                                    }
                                }
                            } else if (b == m.stone || b == DEEPSLATE)
                                && (-54..=36).contains(&y)
                                && aquifer_fill(&wet, wx, y, wz, height) == CarvedFill::Barrier
                            {
                                barriers += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    eprintln!(
        "[cave_fluids] deep_lava={deep_lava} elevated_lava={elevated_lava} underground_water={underground_water} water_springs={water_springs} lava_springs={lava_springs} barriers={barriers}"
    );
    assert!(deep_lava > 0, "expected deep lava sea at y <= -55");
    assert!(elevated_lava > 0, "expected elevated lava pools/springs");
    assert!(underground_water > 0, "expected underground water aquifers");
    assert!(water_springs > 0, "expected cave-wall water springs");
    assert!(lava_springs > 0, "expected cave-wall lava springs");
    assert!(barriers > 0, "expected Voronoi rock barrier dams");
}

#[test]
fn overworld_ocean_seabed_is_sealed() {
    let params = overworld_params(12345, true);
    let m = params.materials;
    let mut dense = vec![0u16; CHUNK_VOLUME];
    let mut submerged_columns = 0usize;
    for cz in -1..=1 {
        for cx in -1..=1 {
            params.generate_chunk(cx, cz, &mut dense);
            let base_x = cx << SECTION_SHIFT;
            let base_z = cz << SECTION_SHIFT;
            for lz in 0..SECTION_SIZE {
                for lx in 0..SECTION_SIZE {
                    let height = params.height_at(base_x + lx, base_z + lz);
                    if height > OVERWORLD_WATER_TOP {
                        continue;
                    }
                    submerged_columns += 1;
                    let seal_lo = (height - 3).max(WORLD_MIN_Y);
                    for y in seal_lo..=height {
                        let b = dense[dense_index(lx, y, lz)];
                        assert_ne!(
                            b,
                            m.air,
                            "ocean seabed breach at ({},{},{})",
                            base_x + lx,
                            y,
                            base_z + lz
                        );
                        assert_ne!(
                            b,
                            m.water,
                            "seabed replaced with water at ({},{},{})",
                            base_x + lx,
                            y,
                            base_z + lz
                        );
                    }
                    for y in (height + 1)..=OVERWORLD_WATER_TOP {
                        assert_eq!(
                            dense[dense_index(lx, y, lz)],
                            m.water,
                            "ocean column missing water at ({},{},{})",
                            base_x + lx,
                            y,
                            base_z + lz
                        );
                    }
                }
            }
        }
    }
    assert!(submerged_columns > 500, "fixture must cover ocean columns");
}

#[test]
fn overworld_has_zero_floating_surface_decorations() {
    let mut surface_openings = 0usize;
    let mut snow_checked = 0usize;
    let mut grass_checked = 0usize;
    let mut trunks_checked = 0usize;
    let mut dense = vec![0u16; CHUNK_VOLUME];

    for (seed, chunks) in [
        (
            42,
            vec![(-2, 0), (-1, 0), (0, 0), (1, 0), (-1, -1), (2, -1)],
        ),
        (
            12345,
            vec![(120, 96), (40, 40), (-16, 16), (-17, 16), (6, -2)],
        ),
    ] {
        let params = overworld_params(seed, true);
        let m = params.materials;
        for (cx, cz) in chunks {
            params.generate_chunk(cx, cz, &mut dense);
            let base_x = cx << SECTION_SHIFT;
            let base_z = cz << SECTION_SHIFT;
            for lz in 0..SECTION_SIZE {
                for lx in 0..SECTION_SIZE {
                    let wx = base_x + lx;
                    let wz = base_z + lz;
                    let height = params.height_at(wx, wz);
                    if height > OVERWORLD_WATER_TOP && dense[dense_index(lx, height, lz)] == m.air {
                        surface_openings += 1;
                    }
                    for y in (WORLD_MIN_Y + 1)..WORLD_MAX_Y {
                        let b = dense[dense_index(lx, y, lz)];
                        let below = dense[dense_index(lx, y - 1, lz)];
                        if b == SNOW_LAYER {
                            snow_checked += 1;
                            assert!(
                                below != m.air
                                    && below != m.water
                                    && below != LAVA
                                    && below != m.short_grass
                                    && below != SNOW_LAYER
                                    && !TEST_VEGETATION.is_snow_blocked_flora(below),
                                "floating snow at ({wx},{y},{wz}) over {below}"
                            );
                        } else if b == m.short_grass {
                            grass_checked += 1;
                            assert_eq!(
                                below, m.grass,
                                "floating short grass at ({wx},{y},{wz}) over {below}"
                            );
                        } else if (b == m.oak_log || TEST_VEGETATION.is_log(b))
                            && y == height + 1
                            && below != b
                        {
                            trunks_checked += 1;
                            assert_eq!(
                                below, m.grass,
                                "floating tree trunk {b} at ({wx},{y},{wz}) over {below}"
                            );
                        }
                    }
                }
            }
        }
    }
    assert!(surface_openings > 0, "corpus should include cave mouths");
    assert!(snow_checked > 0, "corpus should include snow layers");
    assert!(grass_checked > 0, "corpus should include short grass");
    assert!(trunks_checked > 0, "corpus should include oak trees");
}

#[test]
fn overworld_chunk_matches_pointwise_determinism_and_order_independence() {
    let params = overworld_params(42, true);
    let other = overworld_params(99, true);
    let m = params.materials;
    let coords = [(-1, -1), (0, 0), (1, -2), (-2, 0)];

    let mut forward = Vec::new();
    for &(cx, cz) in &coords {
        let mut dense = vec![u16::MAX; CHUNK_VOLUME];
        params.generate_chunk(cx, cz, &mut dense);
        forward.push(dense);
    }

    let mut backward = Vec::new();
    for &(cx, cz) in coords.iter().rev() {
        let mut dense = vec![u16::MAX; CHUNK_VOLUME];
        params.generate_chunk(cx, cz, &mut dense);
        backward.push(dense);
    }
    backward.reverse();
    assert_eq!(
        forward, backward,
        "chunk generation must be order-independent"
    );

    let mut other_dense = vec![0u16; CHUNK_VOLUME];
    other.generate_chunk(0, 0, &mut other_dense);
    assert_ne!(forward[1], other_dense, "different seed must differ");

    for (&(cx, cz), dense) in coords.iter().zip(&forward) {
        let base_x = cx << SECTION_SHIFT;
        let base_z = cz << SECTION_SHIFT;
        for y in WORLD_MIN_Y..WORLD_MAX_Y {
            for lz in 0..SECTION_SIZE {
                for lx in 0..SECTION_SIZE {
                    let wx = base_x + lx;
                    let wz = base_z + lz;
                    let chunk_b = dense[dense_index(lx, y, lz)];
                    let point_b = params.base_block_at(wx, y, wz);
                    assert_eq!(
                        chunk_b, point_b,
                        "chunk vs base_block_at mismatch at ({wx},{y},{wz}) chunk=({cx},{cz})"
                    );
                }
            }
        }
    }

    let snowy = overworld_params(12345, true);
    for (cx, cz) in [(-16, 16), (40, 40)] {
        let mut dense = vec![0u16; CHUNK_VOLUME];
        snowy.generate_chunk(cx, cz, &mut dense);
        let base_x = cx << SECTION_SHIFT;
        let base_z = cz << SECTION_SHIFT;
        for y in WORLD_MIN_Y..WORLD_MAX_Y {
            for lz in 0..SECTION_SIZE {
                for lx in 0..SECTION_SIZE {
                    let wx = base_x + lx;
                    let wz = base_z + lz;
                    assert_eq!(
                        dense[dense_index(lx, y, lz)],
                        snowy.base_block_at(wx, y, wz),
                        "snowy chunk vs base_block_at mismatch at ({wx},{y},{wz})"
                    );
                }
            }
        }
    }

    let mut dense0 = vec![0u16; CHUNK_VOLUME];
    params.generate_chunk(0, 0, &mut dense0);
    let mut saw_cave_air = false;
    let mut saw_lava = false;
    for y in WORLD_MIN_Y..WORLD_MAX_Y {
        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                let height = params.height_at(lx, lz);
                let tb = params.terrain_block_at(lx, y, lz);
                if y > height {
                    assert_eq!(tb, m.air, "terrain_block_at above ground must be air");
                } else {
                    if tb == m.air {
                        saw_cave_air = true;
                    }
                    if tb == LAVA {
                        saw_lava = true;
                    }
                    assert_ne!(tb, m.oak_log);
                    assert_ne!(tb, m.leaves);
                    assert_ne!(tb, m.short_grass);
                    assert_ne!(tb, SNOW_LAYER);
                }
            }
        }
    }
    assert!(saw_cave_air && saw_lava);
}

#[test]
fn overworld_extreme_boundary_chunks_generate_without_wraparound_and_match_pointwise() {
    let params = overworld_params(42, true);
    let m = params.materials;
    let min_chunk = i32::MIN >> SECTION_SHIFT;
    let max_chunk = i32::MAX >> SECTION_SHIFT;
    let mut dense = vec![0u16; CHUNK_VOLUME];

    for (cx, cz) in [
        (min_chunk, 0),
        (0, min_chunk),
        (max_chunk, 0),
        (0, max_chunk),
        (min_chunk, min_chunk),
        (max_chunk, max_chunk),
    ] {
        params.generate_chunk(cx, cz, &mut dense);
        let base_x = cx.wrapping_shl(SECTION_SHIFT);
        let base_z = cz.wrapping_shl(SECTION_SHIFT);
        for lz in [0, 4, 5, 15] {
            for lx in [0, 4, 5, 15] {
                let wx = base_x.wrapping_add(lx);
                let wz = base_z.wrapping_add(lz);
                assert_eq!(
                    dense[dense_index(lx, WORLD_MIN_Y, lz)],
                    m.bedrock,
                    "bedrock broken at extreme chunk ({cx},{cz}) ({wx},{wz})"
                );
                let height = params.height_at(wx, wz);
                for y in (WORLD_MIN_Y..=96)
                    .chain((height - 2).max(WORLD_MIN_Y)..=(height + 2).min(WORLD_MAX_Y - 1))
                {
                    assert_eq!(
                        dense[dense_index(lx, y, lz)],
                        params.base_block_at(wx, y, wz),
                        "extreme boundary mismatch at chunk=({cx},{cz}) pos=({wx},{y},{wz})"
                    );
                }
            }
        }
    }

    params.generate_chunk(i32::MIN, i32::MAX, &mut dense);
    assert_eq!(dense[dense_index(0, WORLD_MIN_Y, 0)], m.bedrock);
}
