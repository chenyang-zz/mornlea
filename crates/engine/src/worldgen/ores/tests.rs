use super::super::{
    CHUNK_VOLUME, Materials, SECTION_SHIFT, SECTION_SIZE, TerrainPreset, WORLD_MAX_Y, WORLD_MIN_Y,
    WorldgenParams, dense_index,
};
use super::{DEEPSLATE_FULL_MAX_Y, DEEPSLATE_TRANSITION_MAX_Y, clear_ore_cache};
use crate::native::contracts::world::{OverworldBiomes, OverworldUnderground, OverworldVegetation};
use std::collections::VecDeque;

const SNOW_LAYER: u16 = 85;
const LAVA: u16 = 90;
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
    deepslate: 91,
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
fn deepslate_covers_below_zero_with_smooth_transition_band() {
    let params = overworld_params(42, true);
    let m = params.materials;
    let u = TEST_UNDERGROUND;
    let stone_ores = [
        m.coal_ore,
        m.iron_ore,
        u.copper_ore,
        u.gold_ore,
        u.redstone_ore,
        u.lapis_ore,
        u.diamond_ore,
    ];
    let deep_ores = [
        u.deepslate_coal_ore,
        u.deepslate_iron_ore,
        u.deepslate_copper_ore,
        u.deepslate_gold_ore,
        u.deepslate_redstone_ore,
        u.deepslate_lapis_ore,
        u.deepslate_diamond_ore,
    ];

    let mut deep_band_counts = [0usize; 8];
    let mut total_band_counts = [0usize; 8];
    let mut dense = vec![0u16; CHUNK_VOLUME];

    for cz in -2..2 {
        for cx in -2..2 {
            params.generate_chunk(cx, cz, &mut dense);
            for y in (WORLD_MIN_Y + 1)..=40 {
                for lz in 0..SECTION_SIZE {
                    for lx in 0..SECTION_SIZE {
                        let b = dense[dense_index(lx, y, lz)];
                        if y <= DEEPSLATE_FULL_MAX_Y {
                            assert_ne!(b, m.stone, "stone must not appear at y={y}");
                            assert!(
                                !stone_ores.contains(&b),
                                "stone ore {b} must not appear at y={y}"
                            );
                        } else if y >= DEEPSLATE_TRANSITION_MAX_Y {
                            assert_ne!(b, u.deepslate, "deepslate must not appear at y={y}");
                            assert!(
                                !deep_ores.contains(&b),
                                "deepslate ore {b} must not appear at y={y}"
                            );
                        } else {
                            let is_deep = b == u.deepslate || deep_ores.contains(&b);
                            let is_stone = b == m.stone || stone_ores.contains(&b);
                            if is_deep || is_stone {
                                total_band_counts[y as usize] += 1;
                                deep_band_counts[y as usize] += usize::from(is_deep);
                            }
                        }
                    }
                }
            }
        }
    }

    let mut prev_ratio = 1.0f64;
    for y in 1..8usize {
        assert!(total_band_counts[y] > 100, "insufficient rock at y={y}");
        let ratio = deep_band_counts[y] as f64 / total_band_counts[y] as f64;
        assert!(
            ratio < prev_ratio,
            "deepslate ratio at y={y} ({ratio:.3}) should decrease from {prev_ratio:.3}"
        );
        prev_ratio = ratio;
    }
    assert!(
        prev_ratio > 0.05 && prev_ratio < 0.25,
        "y=7 deepslate ratio {prev_ratio:.3} out of expected ~1/8 band"
    );
}

#[test]
fn overworld_generates_all_seven_ores_in_stone_and_deepslate_variants() {
    let params = overworld_params(42, true);
    let m = params.materials;
    let u = TEST_UNDERGROUND;
    let mut dense = vec![0u16; CHUNK_VOLUME];
    let mut counts = [0usize; 14];
    let targets = [
        m.coal_ore,
        m.iron_ore,
        u.copper_ore,
        u.gold_ore,
        u.redstone_ore,
        u.lapis_ore,
        u.diamond_ore,
        u.deepslate_coal_ore,
        u.deepslate_iron_ore,
        u.deepslate_copper_ore,
        u.deepslate_gold_ore,
        u.deepslate_redstone_ore,
        u.deepslate_lapis_ore,
        u.deepslate_diamond_ore,
    ];
    let mut diamond_deep_y_sum = 0i64;
    let mut diamond_count = 0i64;
    let mut copper_y_sum = 0i64;
    let mut copper_count = 0i64;

    for cz in -3..3 {
        for cx in -3..3 {
            params.generate_chunk(cx, cz, &mut dense);
            for y in (WORLD_MIN_Y + 1)..WORLD_MAX_Y {
                for lz in 0..SECTION_SIZE {
                    for lx in 0..SECTION_SIZE {
                        let b = dense[dense_index(lx, y, lz)];
                        if let Some(pos) = targets.iter().position(|&id| id == b) {
                            counts[pos] += 1;
                            if b == u.diamond_ore || b == u.deepslate_diamond_ore {
                                diamond_deep_y_sum += i64::from(y);
                                diamond_count += 1;
                            } else if b == u.copper_ore || b == u.deepslate_copper_ore {
                                copper_y_sum += i64::from(y);
                                copper_count += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    for (id, count) in targets.iter().zip(counts) {
        assert!(count > 0, "expected ore block {id} in 6x6 Overworld survey");
    }
    let avg_diamond_y = diamond_deep_y_sum as f64 / diamond_count as f64;
    let avg_copper_y = copper_y_sum as f64 / copper_count as f64;
    assert!(
        avg_diamond_y < -25.0,
        "diamond average Y should be deep, got {avg_diamond_y:.1}"
    );
    assert!(
        avg_copper_y > 10.0,
        "copper average Y should be upper/mid underground, got {avg_copper_y:.1}"
    );
}

#[test]
fn ores_form_multi_voxel_3d_clusters_spanning_chunk_boundaries() {
    let params = overworld_params(42, true);
    let m = params.materials;
    let u = TEST_UNDERGROUND;
    const SPAN: usize = 3;
    const SIZE_XZ: usize = SPAN * 16;
    const Y_LO: i32 = -63;
    const Y_HI: i32 = 80;
    const SIZE_Y: usize = (Y_HI - Y_LO + 1) as usize;

    let ore_group = |b: u16| -> u8 {
        if b == m.coal_ore || b == u.deepslate_coal_ore {
            1
        } else if b == m.iron_ore || b == u.deepslate_iron_ore {
            2
        } else if b == u.copper_ore || b == u.deepslate_copper_ore {
            3
        } else if b == u.gold_ore || b == u.deepslate_gold_ore {
            4
        } else if b == u.redstone_ore || b == u.deepslate_redstone_ore {
            5
        } else if b == u.lapis_ore || b == u.deepslate_lapis_ore {
            6
        } else if b == u.diamond_ore || b == u.deepslate_diamond_ore {
            7
        } else {
            0
        }
    };

    let mut grid = vec![0u8; SIZE_XZ * SIZE_Y * SIZE_XZ];
    let idx = |x: usize, y: usize, z: usize| (y * SIZE_XZ + z) * SIZE_XZ + x;
    let mut dense = vec![0u16; CHUNK_VOLUME];
    for dz in 0..SPAN {
        for dx in 0..SPAN {
            params.generate_chunk(dx as i32 - 1, dz as i32 - 1, &mut dense);
            for y in Y_LO..=Y_HI {
                for lz in 0..16usize {
                    for lx in 0..16usize {
                        let g = ore_group(dense[dense_index(lx as i32, y, lz as i32)]);
                        if g != 0 {
                            grid[idx(dx * 16 + lx, (y - Y_LO) as usize, dz * 16 + lz)] = g;
                        }
                    }
                }
            }
        }
    }

    let mut visited = vec![false; grid.len()];
    let mut queue = VecDeque::new();
    let mut max_cluster = [0usize; 8];
    let mut cross_boundary_clusters = 0usize;
    let mut multi_voxel_clusters = 0usize;
    let mut total_clusters = 0usize;

    for y in 0..SIZE_Y {
        for z in 0..SIZE_XZ {
            for x in 0..SIZE_XZ {
                let start = idx(x, y, z);
                let g = grid[start];
                if g == 0 || visited[start] {
                    continue;
                }
                visited[start] = true;
                queue.push_back((x, y, z));
                let mut count = 0usize;
                let mut min_cx = x / 16;
                let mut max_cx = x / 16;
                let mut min_cz = z / 16;
                let mut max_cz = z / 16;
                while let Some((cx, cy, cz)) = queue.pop_front() {
                    count += 1;
                    min_cx = min_cx.min(cx / 16);
                    max_cx = max_cx.max(cx / 16);
                    min_cz = min_cz.min(cz / 16);
                    max_cz = max_cz.max(cz / 16);
                    for (nx, ny, nz) in [
                        (cx.wrapping_sub(1), cy, cz),
                        (cx + 1, cy, cz),
                        (cx, cy.wrapping_sub(1), cz),
                        (cx, cy + 1, cz),
                        (cx, cy, cz.wrapping_sub(1)),
                        (cx, cy, cz + 1),
                    ] {
                        if nx >= SIZE_XZ || ny >= SIZE_Y || nz >= SIZE_XZ {
                            continue;
                        }
                        let ni = idx(nx, ny, nz);
                        if !visited[ni] && grid[ni] == g {
                            visited[ni] = true;
                            queue.push_back((nx, ny, nz));
                        }
                    }
                }
                total_clusters += 1;
                if count >= 2 {
                    multi_voxel_clusters += 1;
                }
                if min_cx != max_cx || min_cz != max_cz {
                    cross_boundary_clusters += 1;
                }
                max_cluster[g as usize] = max_cluster[g as usize].max(count);
            }
        }
    }

    for kind in 1..=7usize {
        assert!(
            max_cluster[kind] >= 3,
            "ore kind {kind} failed to form multi-voxel clusters: max={}",
            max_cluster[kind]
        );
    }
    assert!(
        multi_voxel_clusters * 2 > total_clusters,
        "majority of veins should be multi-voxel clusters ({multi_voxel_clusters}/{total_clusters})"
    );
    assert!(
        cross_boundary_clusters > 0,
        "ore veins should seamlessly span chunk boundaries"
    );
}

#[test]
fn cold_cache_pointwise_matches_generate_chunk_for_wet_and_dry_overworld() {
    for fluid_enabled in [true, false] {
        let params = overworld_params(42, fluid_enabled);
        for (cx, cz) in [(0, 0), (-1, -1), (1, -2)] {
            clear_ore_cache();
            let mut dense = vec![0u16; CHUNK_VOLUME];
            params.generate_chunk(cx, cz, &mut dense);
            clear_ore_cache();

            let base_x = cx << SECTION_SHIFT;
            let base_z = cz << SECTION_SHIFT;
            for y in WORLD_MIN_Y..WORLD_MAX_Y {
                for lz in 0..SECTION_SIZE {
                    for lx in 0..SECTION_SIZE {
                        let wx = base_x + lx;
                        let wz = base_z + lz;
                        assert_eq!(
                            dense[dense_index(lx, y, lz)],
                            params.base_block_at(wx, y, wz),
                            "cold-cache mismatch fluid={fluid_enabled} at ({wx},{y},{wz})"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn ore_height_bounds_and_air_exposure_discard_match_horizon_profile() {
    let params = overworld_params(42, true);
    let m = params.materials;
    let u = TEST_UNDERGROUND;
    let mut dense = vec![0u16; CHUNK_VOLUME];

    let mut max_diamond_y = WORLD_MIN_Y;
    let mut max_redstone_y = WORLD_MIN_Y;
    let mut max_gold_y = WORLD_MIN_Y;
    let mut max_lapis_y = WORLD_MIN_Y;
    let mut diamond_total = 0usize;
    let mut diamond_exposed = 0usize;
    let mut iron_total = 0usize;
    let mut iron_exposed = 0usize;

    for cz in -3..3 {
        for cx in -3..3 {
            params.generate_chunk(cx, cz, &mut dense);
            for y in (WORLD_MIN_Y + 1)..WORLD_MAX_Y {
                for lz in 0..SECTION_SIZE {
                    for lx in 0..SECTION_SIZE {
                        let b = dense[dense_index(lx, y, lz)];
                        if b == u.diamond_ore || b == u.deepslate_diamond_ore {
                            max_diamond_y = max_diamond_y.max(y);
                        } else if b == u.redstone_ore || b == u.deepslate_redstone_ore {
                            max_redstone_y = max_redstone_y.max(y);
                        } else if b == u.gold_ore || b == u.deepslate_gold_ore {
                            max_gold_y = max_gold_y.max(y);
                        } else if b == u.lapis_ore || b == u.deepslate_lapis_ore {
                            max_lapis_y = max_lapis_y.max(y);
                        }

                        if !(WORLD_MIN_Y + 2..=16).contains(&y)
                            || !(1..SECTION_SIZE - 1).contains(&lx)
                            || !(1..SECTION_SIZE - 1).contains(&lz)
                        {
                            continue;
                        }
                        let exposed = [
                            dense[dense_index(lx - 1, y, lz)],
                            dense[dense_index(lx + 1, y, lz)],
                            dense[dense_index(lx, y - 1, lz)],
                            dense[dense_index(lx, y + 1, lz)],
                            dense[dense_index(lx, y, lz - 1)],
                            dense[dense_index(lx, y, lz + 1)],
                        ]
                        .contains(&m.air);
                        if b == u.diamond_ore || b == u.deepslate_diamond_ore {
                            diamond_total += 1;
                            diamond_exposed += usize::from(exposed);
                        } else if b == m.iron_ore || b == u.deepslate_iron_ore {
                            iron_total += 1;
                            iron_exposed += usize::from(exposed);
                        }
                    }
                }
            }
        }
    }

    assert!(
        max_diamond_y <= 22,
        "diamond should stay in deep/lower strata, got max y={max_diamond_y}"
    );
    assert!(
        max_redstone_y <= 20,
        "redstone should stay in deep/lower strata, got max y={max_redstone_y}"
    );
    assert!(
        max_gold_y <= 36,
        "gold should stay at or below mid strata, got max y={max_gold_y}"
    );
    assert!(
        max_lapis_y <= 68,
        "lapis should stay at or below y=64+radius, got max y={max_lapis_y}"
    );
    assert!(diamond_total > 20 && iron_total > 100);
    let diamond_exposure_rate = diamond_exposed as f64 / diamond_total as f64;
    let iron_exposure_rate = iron_exposed as f64 / iron_total as f64;
    assert!(
        diamond_exposure_rate < iron_exposure_rate,
        "air-exposure discard should keep diamond exposure ({diamond_exposure_rate:.3}) below zero-discard iron ({iron_exposure_rate:.3})"
    );
}
