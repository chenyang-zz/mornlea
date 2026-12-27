use super::*;

/// Distinct test material IDs: `water = 13` enables flooding, `short_grass = 14`.
fn materials() -> Materials {
    materials_with_water(13)
}

/// Test material table with configurable `water` (`0 == air` disables flooding).
fn materials_with_water(water: u16) -> Materials {
    Materials {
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
        water,
        short_grass: 14,
    }
}

/// Identity permutation table for structural assertions (determinism, layers, trees).
fn params(seed: i64) -> WorldgenParams {
    let mut perm = [0u8; 512];
    for (i, entry) in perm.iter_mut().enumerate() {
        *entry = (i & 255) as u8;
    }
    WorldgenParams {
        preset: crate::worldgen::TerrainPreset::Base,
        seed,
        materials: materials(),
        perm,
    }
}

/// Deterministic LCG-shuffled permutation table that produces real elevation
/// relief (including basins below sea level) for flooding tests.
fn shuffled_perm(seed: u64) -> [u8; 512] {
    let mut base: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut state = seed | 1;
    for i in (1..256usize).rev() {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let j = (state >> 33) as usize % (i + 1);
        base.swap(i, j);
    }
    std::array::from_fn(|i| base[i & 255])
}

/// Undulating terrain parameters with a caller-selected `water` ID.
fn params_water(seed: i64, water: u16) -> WorldgenParams {
    WorldgenParams {
        preset: crate::worldgen::TerrainPreset::Base,
        seed,
        materials: materials_with_water(water),
        perm: shuffled_perm(seed as u64),
    }
}

#[test]
fn perlin_is_zero_at_lattice_points() {
    let p = params(1);
    for i in -8..8 {
        assert_eq!(p.noise_at(f64::from(i), f64::from(i * 3)), 0.0);
    }
}

#[test]
fn generate_chunk_is_deterministic() {
    let p = params(42);
    let mut a = vec![0u16; CHUNK_VOLUME];
    let mut b = vec![0u16; CHUNK_VOLUME];
    p.generate_chunk(-1, 2, &mut a);
    p.generate_chunk(-1, 2, &mut b);
    assert_eq!(a, b);
}

#[test]
fn chunk_matches_pointwise_base_block() {
    let p = params(7);
    let mut dense = vec![0u16; CHUNK_VOLUME];
    p.generate_chunk(1, -1, &mut dense);
    for y in WORLD_MIN_Y..WORLD_MAX_Y {
        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                let wx = (1 << SECTION_SHIFT) + lx;
                let wz = (-1 << SECTION_SHIFT) + lz;
                assert_eq!(
                    dense[dense_index(lx, y, lz)],
                    p.base_block_at(wx, y, wz),
                    "({wx},{y},{wz})"
                );
            }
        }
    }
}

#[test]
fn adjacent_seabed_columns_use_their_own_clay_and_gravel() {
    let p = params_water(42, 13);
    let m = p.materials;
    let mut dense = vec![m.air; CHUNK_VOLUME];
    let z = -29;
    p.generate_chunk(-425 >> SECTION_SHIFT, z >> SECTION_SHIFT, &mut dense);

    // Same height, but both material noise thresholds cross between these columns.
    for (x, soil, rock) in [(-425, m.clay, m.gravel), (-424, m.sand, m.stone)] {
        assert_eq!(p.height_at(x, z), 56);
        for depth in 0..=11 {
            let y = 56 - depth;
            let expected = match depth {
                0..=1 => m.sand,
                2..=3 => soil,
                4..=10 => rock,
                _ => m.stone,
            };
            assert_eq!(
                dense[dense_index(x & 15, y, z & 15)],
                expected,
                "({x},{y},{z})"
            );
            assert_eq!(p.terrain_block_at(x, y, z), expected, "({x},{y},{z})");
        }
    }
}

#[test]
fn terrain_layers_follow_go_rules() {
    let p = params(3);
    // Bedrock at floor, grass/snow/sand at surface, air above height.
    assert_eq!(p.terrain_layer(WORLD_MIN_Y, 80), p.materials.bedrock);
    assert_eq!(p.terrain_layer(90, 80), p.materials.air);
    assert_eq!(p.terrain_layer(80, 80), p.materials.grass);
    assert_eq!(p.terrain_layer(78, 80), p.materials.dirt);
    assert_eq!(p.terrain_layer(60, 80), p.materials.stone);
}

#[test]
fn ore_hash_is_stable_and_salt_sensitive() {
    let a = ore_hash(42, 1, 2, 3, COAL_SALT);
    assert_eq!(a, ore_hash(42, 1, 2, 3, COAL_SALT));
    assert_ne!(a, ore_hash(42, 1, 2, 3, IRON_SALT));
    assert_ne!(a, ore_hash(43, 1, 2, 3, COAL_SALT));
}

#[test]
fn tree_canopy_shape_is_log_priority() {
    let tree = OakTree {
        root_x: 0,
        root_y: 100,
        root_z: 0,
        height: 4,
        fluffy: false,
        rare: false,
        branch_count: 0,
        branch_dir: [0, 0],
    };
    let m = materials();
    // Full log trunk, plus-shaped top leaves, clipped crown corners.
    assert_eq!(oak_tree_block_at(&tree, &m, 0, 100, 0), m.oak_log);
    assert_eq!(oak_tree_block_at(&tree, &m, 0, 103, 0), m.oak_log);
    assert_eq!(oak_tree_block_at(&tree, &m, 1, 104, 0), m.leaves);
    assert_eq!(oak_tree_block_at(&tree, &m, 1, 104, 1), m.air);
    assert_eq!(oak_tree_block_at(&tree, &m, 2, 102, 2), m.air);
    assert_eq!(oak_tree_block_at(&tree, &m, 2, 102, 1), m.leaves);
}
#[test]
fn sea_level_constants_agree() {
    // Keep integer `SEA_LEVEL_Y` synchronized with float `SEA_LEVEL`.
    assert_eq!(f64::from(SEA_LEVEL_Y), SEA_LEVEL);
}

/// Generates dry (`water == air`) and wet (`water == 13`) dense chunks for the
/// same seed/coords, returning `(dry, wet, changed_cells)`.
fn dry_and_wet(seed: i64, cx: i32, cz: i32) -> (Vec<u16>, Vec<u16>, usize) {
    let mut dry = vec![0u16; CHUNK_VOLUME];
    let mut wet = vec![0u16; CHUNK_VOLUME];
    params_water(seed, 0).generate_chunk(cx, cz, &mut dry);
    params_water(seed, 13).generate_chunk(cx, cz, &mut wet);
    let changed = dry.iter().zip(&wet).filter(|(a, b)| a != b).count();
    (dry, wet, changed)
}

#[test]
fn flooding_only_replaces_air_at_or_below_sea_level() {
    let (dry, wet, changed) = dry_and_wet(42, 3, -5);
    // Fixture precondition: chunk must contain floodable air below sea level.
    assert!(changed > 0, "夹具失效:该区块没有可注水的格");
    for y in WORLD_MIN_Y..WORLD_MAX_Y {
        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                let index = dense_index(lx, y, lz);
                // In dry mode, qualifying grass at `surface == 63` places short
                // grass at `y == 64`; in wet mode, water takes precedence there.
                let expected = if y <= SEA_LEVEL_Y && (dry[index] == 0 || dry[index] == 14) {
                    13
                } else {
                    dry[index]
                };
                assert_eq!(wet[index], expected, "({lx},{y},{lz})");
            }
        }
    }
}

#[test]
fn flooding_preserves_terrain_ore_and_trees() {
    let (dry, wet, changed) = dry_and_wet(42, 3, -5);
    assert!(changed > 0, "夹具失效:该区块没有可注水的格");
    // Every terrain, ore, and tree cell stays identical (short grass at sea level yields to water).
    let mut seen_ore = false;
    let mut seen_tree = false;
    for (index, &block) in dry.iter().enumerate() {
        if block == 0 || block == 14 {
            continue;
        }
        assert_eq!(wet[index], block, "注水改写了非空气格 index={index}");
        seen_ore |= block == 9 || block == 10;
        seen_tree |= block == 11 || block == 12;
    }
    // Fixture precondition: chunk must contain both ore and trees.
    assert!(seen_ore, "夹具失效:该区块没有矿石");
    assert!(seen_tree, "夹具失效:该区块没有树木");
}

#[test]
fn gate_off_leaves_every_floodable_cell_as_air() {
    // With `water == air`, flooding is a no-op: every cell flooded in wet mode
    // remains air (or sea-level short grass) in dry mode, and ID 13 never appears.
    let (dry, wet, changed) = dry_and_wet(42, 3, -5);
    // Check absence of water before `changed > 0` so a hardcoded water ID fails directly.
    assert!(!dry.contains(&13), "门控关闭时输出里出现了水");
    assert!(changed > 0, "夹具失效:该区块没有可注水的格");
    let mut checked = 0;
    for (index, &block) in wet.iter().enumerate() {
        if block == 13 {
            assert!(
                dry[index] == 0 || dry[index] == 14,
                "门控关闭时 index={index} 本应仍是空气或短草"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, changed, "两态差异应当恰好是被注水的格");
}

#[test]
fn chunk_and_pointwise_agree_on_water() {
    let p = params_water(7, 13);
    let mut dense = vec![0u16; CHUNK_VOLUME];
    p.generate_chunk(1, -1, &mut dense);
    let mut water_cells = 0;
    for y in WORLD_MIN_Y..WORLD_MAX_Y {
        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                let wx = (1 << SECTION_SHIFT) + lx;
                let wz = (-1 << SECTION_SHIFT) + lz;
                let block = dense[dense_index(lx, y, lz)];
                assert_eq!(block, p.base_block_at(wx, y, wz), "({wx},{y},{wz})");
                if block == 13 {
                    water_cells += 1;
                    assert!(y <= SEA_LEVEL_Y, "海平面以上出现水 ({wx},{y},{wz})");
                }
            }
        }
    }
    assert!(water_cells > 0, "夹具失效:该区块没有水");
}

#[test]
fn header_allows_water_equal_to_air_but_rejects_other_duplicates() {
    // `water == air` disables flooding and must be accepted.
    assert!(parse_header(&layout_three_header(42, 1, 14)).is_some());
    // Distinct `water = 15` must be accepted.
    assert!(parse_header(&layout_three_header(42, 15, 14)).is_some());
    // `water == stone (2)` is a material table collision and must be rejected.
    assert!(parse_header(&layout_three_header(42, 2, 14)).is_none());
}

// ---- Natural short-grass layer contract tests ----------------------

/// Frozen short-grass placement salt pinned as a literal to detect drift.
const SHORT_GRASS_SALT_FOR_TEST: u64 = 0x5348_4F52_5447_5253;

/// Writes material entry `index` into a 15-entry `MGW1` layout-3 header.
fn put_material(bytes: &mut [u8], index: usize, id: u16) {
    bytes[24 + index * 2..26 + index * 2].copy_from_slice(&id.to_le_bytes());
}

/// Builds a 566-byte `MGW1` layout-3 header with materials `1..=13`, caller
/// `water`/`short_grass` IDs, and shuffled `perm` at offset 54.
fn layout_three_header(seed: i64, water: u16, short_grass: u16) -> Vec<u8> {
    let mut bytes = vec![0u8; 566];
    bytes[0..4].copy_from_slice(b"MGW1");
    bytes[4..8].copy_from_slice(&3u32.to_le_bytes());
    bytes[8..16].copy_from_slice(&seed.to_le_bytes());
    bytes[16..20].copy_from_slice(&WORLD_MIN_Y.to_le_bytes());
    bytes[20..24].copy_from_slice(&WORLD_MAX_Y.to_le_bytes());
    for index in 0..13usize {
        put_material(&mut bytes, index, index as u16 + 1);
    }
    put_material(&mut bytes, 13, water);
    put_material(&mut bytes, 14, short_grass);
    bytes[54..566].copy_from_slice(&shuffled_perm(seed as u64));
    bytes
}

/// Parses worldgen parameters from a layout-3 header fixture.
fn grass_params(seed: i64, water: u16, short_grass: u16) -> WorldgenParams {
    parse_header(&layout_three_header(seed, water, short_grass))
        .expect("layout 3 header 必须可解析")
}

#[test]
fn mgw1_layout_three_framing_is_frozen() {
    // Frozen layout-3 frame sizes: header 566, chunk 574, probe `570 + 16 * N`.
    assert_eq!(WORLDGEN_HEADER_BYTES, 566);
    assert_eq!(WORLDGEN_CHUNK_INPUT_BYTES, 574);
    let header = layout_three_header(42, 15, 14);
    assert!(
        parse_header(&header).is_some(),
        "layout 3 + 15 项互异材料必须被接受"
    );

    // Legacy layout-2 564-byte header must be rejected.
    let mut legacy = header[..564].to_vec();
    legacy[4..8].copy_from_slice(&2u32.to_le_bytes());
    assert!(
        parse_header(&legacy).is_none(),
        "旧 layout 2 header 必须被拒绝"
    );

    // Legacy 572-byte chunk frame must be rejected.
    let mut legacy_chunk = legacy.clone();
    legacy_chunk.extend_from_slice(&0i32.to_le_bytes());
    legacy_chunk.extend_from_slice(&0i32.to_le_bytes());
    assert_eq!(legacy_chunk.len(), 572);
    assert!(
        parse_chunk_input(&legacy_chunk).is_none(),
        "旧 572 字节 chunk 输入必须被拒绝"
    );

    // Layout-3 chunk (574) and probe (`570 + 16 * N`) frames must be accepted.
    let mut chunk_input = header.clone();
    chunk_input.extend_from_slice(&0i32.to_le_bytes());
    chunk_input.extend_from_slice(&0i32.to_le_bytes());
    assert_eq!(chunk_input.len(), 574);
    assert!(parse_chunk_input(&chunk_input).is_some());

    let mut probe_input = header;
    probe_input.extend_from_slice(&1u32.to_le_bytes());
    probe_input.extend_from_slice(&2u32.to_le_bytes());
    probe_input.extend_from_slice(&0i32.to_le_bytes());
    probe_input.extend_from_slice(&0i32.to_le_bytes());
    probe_input.extend_from_slice(&0i32.to_le_bytes());
    assert_eq!(probe_input.len(), 586);
    assert!(
        parse_probe_input(&probe_input).is_some(),
        "570+16N probe 帧必须被接受"
    );

    // Legacy layout-2 probe frame (584 bytes) must be rejected.
    let mut legacy_probe = legacy;
    legacy_probe.extend_from_slice(&1u32.to_le_bytes());
    legacy_probe.extend_from_slice(&[0u8; 16]);
    assert_eq!(legacy_probe.len(), 584);
    assert!(
        parse_probe_input(&legacy_probe).is_none(),
        "旧 564 帧probe输入必须被拒绝"
    );
}

#[test]
fn mgw1_short_grass_is_not_exempt_from_uniqueness() {
    // Only `water == air` is exempt from material distinctness; duplicating
    // `short_grass` with any material (including `air` or `water`) is rejected.
    assert!(
        parse_header(&layout_three_header(42, 1, 14)).is_some(),
        "water == air 的门控豁免必须保留"
    );
    assert!(
        parse_header(&layout_three_header(42, 15, 1)).is_none(),
        "short_grass == air 不在豁免内"
    );
    assert!(
        parse_header(&layout_three_header(42, 1, 1)).is_none(),
        "short_grass 与 water 同为 air 编号仍构成重复"
    );
    assert!(
        parse_header(&layout_three_header(42, 15, 2)).is_none(),
        "short_grass == stone 是材料表漂移"
    );
    assert!(
        parse_header(&layout_three_header(42, 15, 15)).is_none(),
        "short_grass == water(门控开启)也必须拒绝"
    );
}

/// Audits all 256 columns in a chunk against the short-grass placement rule:
/// decorated cells must sit on grass with a hash hit; empty air cells above
/// grass must be hash misses. Returns `(undecorated_grass_columns, decorated)`.
fn audit_short_grass(
    params: &WorldgenParams,
    chunk_x: i32,
    chunk_z: i32,
    dense: &[u16],
    short_grass: u16,
) -> (usize, usize) {
    let air = params.materials.air;
    let grass = params.materials.grass;
    let mut grass_columns = 0;
    let mut decorated = 0;
    for lz in 0..SECTION_SIZE {
        for lx in 0..SECTION_SIZE {
            let wx = (chunk_x << SECTION_SHIFT) + lx;
            let wz = (chunk_z << SECTION_SHIFT) + lz;
            let mut surface = params.height_at(wx, wz);
            if surface >= WORLD_MAX_Y {
                surface = WORLD_MAX_Y - 1;
            }
            let target = dense[dense_index(lx, surface + 1, lz)];
            let hash_hit = ore_hash(params.seed, wx, 0, wz, SHORT_GRASS_SALT_FOR_TEST) & 3 == 0;
            if target == short_grass {
                // Decorated cell must stand on grass and satisfy the placement hash.
                assert_eq!(
                    dense[dense_index(lx, surface, lz)],
                    grass,
                    "({wx},{wz}) 短草下方不是草地表面"
                );
                assert!(hash_hit, "({wx},{wz}) 未命中列出现短草");
                decorated += 1;
            } else if target == air {
                if dense[dense_index(lx, surface, lz)] == grass {
                    grass_columns += 1;
                    assert!(!hash_hit, "({wx},{wz}) 命中的空草地列未被装饰");
                }
            } else {
                // Trees or water already occupy this cell; short grass must yield.
                assert_ne!(target, short_grass);
            }
        }
    }
    (grass_columns, decorated)
}

#[test]
fn short_grass_decorates_qualifying_columns_with_gaps() {
    // Dry world (`water == air`): qualifying grass columns decorate sparsely.
    let params = grass_params(42, 1, 14);
    let mut dense = vec![0u16; CHUNK_VOLUME];
    params.generate_chunk(3, -5, &mut dense);
    let (gaps, decorated) = audit_short_grass(&params, 3, -5, &dense, 14);
    assert!(decorated > 0, "夹具失效:该区块没有任何短草");
    assert!(gaps > 0, "夹具失效:该区块没有空隙列,无法证明稀疏分布");

    // Material-driven ID: changing `short_grass` swaps exactly the decorated cells.
    let other = grass_params(42, 1, 20);
    let mut dense_other = vec![0u16; CHUNK_VOLUME];
    other.generate_chunk(3, -5, &mut dense_other);
    let cells = dense
        .iter()
        .zip(&dense_other)
        .filter(|&(a, b)| a != b)
        .count();
    assert_eq!(cells, decorated, "两份输出差异格数必须恰为装饰格数");
    assert!(
        dense_other.contains(&20),
        "装饰格必须使用请求的 short_grass 编号"
    );
}

#[test]
fn short_grass_density_is_quarter_over_corpus() {
    // Over a multi-chunk corpus, hit ratio must sit near 1/4 (`hash & 3 == 0`).
    let params = grass_params(42, 1, 14);
    let mut grass_columns = 0usize;
    let mut decorated = 0usize;
    for (cx, cz) in [(3, -5), (0, 0), (-1, -1), (37, -104)] {
        let mut dense = vec![0u16; CHUNK_VOLUME];
        params.generate_chunk(cx, cz, &mut dense);
        let (gaps, hits) = audit_short_grass(&params, cx, cz, &dense, 14);
        grass_columns += gaps + hits;
        decorated += hits;
    }
    assert!(decorated > 0, "夹具失效:语料没有任何短草");
    let ratio = decorated as f64 / grass_columns as f64;
    assert!(
        (0.15..0.35).contains(&ratio),
        "短草密度 {ratio:.3} 偏离 1/4 邻域(装饰={decorated}, 草地列={grass_columns})"
    );
}

#[test]
fn short_grass_yields_to_trees_and_sea() {
    // Wet world (`water = 15`): short grass must never appear at or below `SEA_LEVEL_Y`.
    let wet = grass_params(42, 15, 14);
    let corpus = [(3, -5), (0, 0), (1, 1), (-1, -1), (37, -104)];
    let short_grass = 14u16;
    let water = wet.materials.water;
    let mut wet_cells = 0;
    let mut yielded = 0;
    for (cx, cz) in corpus {
        let mut dense = vec![0u16; CHUNK_VOLUME];
        wet.generate_chunk(cx, cz, &mut dense);
        for y in WORLD_MIN_Y..=SEA_LEVEL_Y {
            let layer =
                (y - WORLD_MIN_Y) as usize * (SECTION_SIZE as usize) * (SECTION_SIZE as usize);
            for cell in &dense[layer..layer + (SECTION_SIZE as usize) * (SECTION_SIZE as usize)] {
                assert_ne!(*cell, short_grass, "y={y} 出现短草,海水优先被破坏");
                if *cell == water {
                    wet_cells += 1;
                }
            }
        }

        // Trees take precedence: even on hash hits, tree blocks remain logs/leaves.
        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                let wx = (cx << SECTION_SHIFT) + lx;
                let wz = (cz << SECTION_SHIFT) + lz;
                let mut surface = wet.height_at(wx, wz);
                if surface >= WORLD_MAX_Y {
                    surface = WORLD_MAX_Y - 1;
                }
                let tree = wet.tree_block_at(wx, surface + 1, wz).0;
                if tree == wet.materials.air {
                    continue;
                }
                let hash_hit = ore_hash(wet.seed, wx, 0, wz, SHORT_GRASS_SALT_FOR_TEST) & 3 == 0;
                let target = dense[dense_index(lx, surface + 1, lz)];
                if hash_hit {
                    assert_eq!(target, tree, "({wx},{wz}) 命中列的树被短草覆盖");
                    yielded += 1;
                }
            }
        }
    }
    assert!(wet_cells > 0, "夹具失效:湿语料没有水");
    assert!(
        yielded > 0,
        "夹具失效:语料没有 hash 命中的树列,树优先是空断言"
    );
}

#[test]
fn short_grass_chunk_and_pointwise_parity_spans_boundaries() {
    // Full-chunk generation and pointwise `base_block_at` must match cell-for-cell.
    let params = grass_params(7, 1, 14);
    let mut total = 0;
    for (cx, cz) in [(0, 0), (1, 0), (-1, -1), (37, -104)] {
        let mut dense = vec![0u16; CHUNK_VOLUME];
        params.generate_chunk(cx, cz, &mut dense);
        for y in WORLD_MIN_Y..WORLD_MAX_Y {
            for lz in 0..SECTION_SIZE {
                for lx in 0..SECTION_SIZE {
                    let wx = (cx << SECTION_SHIFT) + lx;
                    let wz = (cz << SECTION_SHIFT) + lz;
                    assert_eq!(
                        dense[dense_index(lx, y, lz)],
                        params.base_block_at(wx, y, wz),
                        "({wx},{y},{wz})"
                    );
                }
            }
        }
        total += dense.iter().filter(|&&b| b == 14).count();
    }
    assert!(total > 0, "夹具失效:语料没有任何短草");
}

#[test]
fn height_and_terrain_queries_ignore_short_grass() {
    // Short grass is decoration-only: `height_at` stays at the grass surface,
    // `terrain_block_at` returns air at `surface + 1`, and `surface + 2` stays air.
    let params = grass_params(42, 1, 14);
    let mut dense = vec![0u16; CHUNK_VOLUME];
    params.generate_chunk(3, -5, &mut dense);
    let mut checked = 0;
    for lz in 0..SECTION_SIZE {
        for lx in 0..SECTION_SIZE {
            let wx = (3 << SECTION_SHIFT) + lx;
            let wz = (-5 << SECTION_SHIFT) + lz;
            let mut surface = params.height_at(wx, wz);
            if surface >= WORLD_MAX_Y {
                surface = WORLD_MAX_Y - 1;
            }
            if dense[dense_index(lx, surface + 1, lz)] != 14 {
                continue;
            }
            assert_eq!(params.height_at(wx, wz), surface, "短草不得抬高高度图");
            assert_eq!(
                params.terrain_block_at(wx, surface + 1, wz),
                params.materials.air,
                "TerrainBlockAt 必须忽略装饰短草"
            );
            assert_eq!(
                params.base_block_at(wx, surface + 2, wz),
                params.materials.air,
                "短草必须只有单格"
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "夹具失效:该区块没有短草");
}

#[test]
fn short_grass_is_independent_of_generation_order() {
    // Placement depends only on seed and world coordinates, never chunk order.
    let params = grass_params(42, 1, 14);
    let chunks = [(0, 0), (-1, -1), (1, 0), (37, -104)];
    let mut forward = Vec::new();
    for (cx, cz) in chunks {
        let mut dense = vec![0u16; CHUNK_VOLUME];
        params.generate_chunk(cx, cz, &mut dense);
        forward.push(dense);
    }
    let mut backward = Vec::new();
    for &(cx, cz) in chunks.iter().rev() {
        let mut dense = vec![0u16; CHUNK_VOLUME];
        params.generate_chunk(cx, cz, &mut dense);
        backward.push(dense);
    }
    backward.reverse();
    assert_eq!(forward, backward);
}

// ---- Oak height, canopy, and rare-tree contract tests --------------

/// Collects all valid oak trees in `[-cell_range, cell_range]^2` for `seed`.
fn collect_oaks(seed: i64, cell_range: i32) -> Vec<OakTree> {
    let p = params(seed);
    let mut out = Vec::new();
    for cz in -cell_range..=cell_range {
        for cx in -cell_range..=cell_range {
            if let Some(tree) = p.oak_tree_for_cell(cx, cz) {
                out.push(tree);
            }
        }
    }
    out
}

#[test]
fn normal_oak_heights_cover_five_to_seven() {
    // Normal oak heights span `5..=7` roughly uniformly, covering both standard and fluffy crowns.
    let oaks = collect_oaks(11, 30);
    assert!(!oaks.is_empty(), "夹具失效:语料没有任何橡树");
    let mut heights = [0usize; 3];
    let mut standard = false;
    let mut fluffy = false;
    let mut normals = 0;
    for tree in &oaks {
        if tree.rare {
            continue;
        }
        normals += 1;
        assert!(
            (5..=7).contains(&tree.height),
            "普通树高 {} 越界",
            tree.height
        );
        heights[(tree.height - 5) as usize] += 1;
        fluffy |= tree.fluffy;
        standard |= !tree.fluffy;
    }
    assert!(normals > 0, "夹具失效:语料没有任何普通橡树");
    assert!(
        heights.iter().all(|&c| c > 0),
        "普通树高未取满 5/6/7:{heights:?}"
    );
    // 7-bit field mod 3 yields a near-uniform ~1/3 split across heights 5/6/7.
    for (grade, count) in heights.iter().enumerate() {
        let ratio = *count as f64 / normals as f64;
        assert!(
            (0.28..0.39).contains(&ratio),
            "树高 {} 档比例 {ratio:.3} 偏离均匀分布",
            grade + 5,
        );
    }
    assert!(
        standard && fluffy,
        "冠形两档必须都出现(标准={standard}, 蓬松={fluffy})"
    );
}

#[test]
fn rare_big_trees_appear_at_small_rate() {
    // Rare trees appear at ~8% with trunk height `8..=12` and `1..=2` branches; normal trees have 0.
    let oaks = collect_oaks(11, 30);
    assert!(!oaks.is_empty(), "夹具失效:语料没有任何橡树");
    let mut rare = 0;
    for tree in &oaks {
        if !tree.rare {
            assert_eq!(tree.branch_count, 0, "普通树不应带分杈");
            continue;
        }
        rare += 1;
        assert!(
            (8..=12).contains(&tree.height),
            "珍异树高 {} 越界",
            tree.height
        );
        assert!(
            (1..=2).contains(&tree.branch_count),
            "珍异分杈条数 {} 越界",
            tree.branch_count
        );
        for dir in tree.branch_dir {
            assert!(dir < 4, "分杈方向 {dir} 越界");
        }
    }
    assert!(rare > 0, "语料没有任何珍异大树");
    let ratio = rare as f64 / oaks.len() as f64;
    // Threshold is `21 / 256` (~8.2%); tighten corpus check to `5%..12%`.
    assert!(
        (0.05..0.12).contains(&ratio),
        "珍异比例 {ratio:.3} 偏离约 8% 的小概率"
    );
}

#[test]
fn fluffy_crown_has_extra_top_layer() {
    // Fluffy crowns add an extra leaf layer at `root_y + height + 1`.
    let oaks = collect_oaks(11, 30);
    assert!(!oaks.is_empty(), "夹具失效:语料没有任何橡树");
    let m = materials();
    let fluffy = oaks
        .iter()
        .filter(|t| {
            oak_tree_block_at(t, &m, t.root_x, t.root_y + t.height + 1, t.root_z) == m.leaves
        })
        .count();
    assert!(fluffy > 0, "语料没有任何带顶层的蓬松橡树");
}

#[test]
fn oak_candidate_gate_and_layout_are_hash_determined() {
    // Candidate gate, root offset, height, crown, rarity, and branches derive
    // from disjoint hash bitfields; odd hashes produce no tree.
    let p = params(11);
    let mut generated = 0;
    let mut odd_seen = 0;
    for cz in -8..=8 {
        for cx in -8..=8 {
            let hash = ore_hash(11, cx, 0, cz, OAK_TREE_SALT);
            let first = p.oak_tree_for_cell(cx, cz);
            let second = p.oak_tree_for_cell(cx, cz);
            match (&first, &second) {
                (Some(a), Some(b)) => assert_eq!(
                    (
                        a.root_x,
                        a.root_y,
                        a.root_z,
                        a.height,
                        a.fluffy,
                        a.rare,
                        a.branch_count,
                        a.branch_dir,
                    ),
                    (
                        b.root_x,
                        b.root_y,
                        b.root_z,
                        b.height,
                        b.fluffy,
                        b.rare,
                        b.branch_count,
                        b.branch_dir,
                    ),
                    "候选格 ({cx},{cz}) 两次查询不一致",
                ),
                (None, None) => {}
                _ => panic!("候选格 ({cx},{cz}) 两次查询不一致"),
            }
            if hash & 1 == 1 {
                odd_seen += 1;
                assert!(first.is_none(), "奇数哈希候选格 ({cx},{cz}) 必须不生成");
                continue;
            }
            let Some(tree) = first else { continue };
            generated += 1;
            assert_eq!(
                tree.root_x,
                (cx << OAK_TREE_CELL_SHIFT).wrapping_add(((hash >> 1) & 7) as i32),
                "根 X 偏移必须取哈希 1..3 位",
            );
            assert_eq!(
                tree.root_z,
                (cz << OAK_TREE_CELL_SHIFT).wrapping_add(((hash >> 4) & 7) as i32),
                "根 Z 偏移必须取哈希 4..6 位",
            );
            let rare = ((hash >> 14) & 0xFF) < 21;
            assert_eq!(tree.rare, rare, "珍异判定必须取哈希 14..21 位约 8% 门槛");
            if rare {
                assert_eq!(
                    tree.height,
                    (8 + ((hash >> 23) & 7) % 5) as i32,
                    "珍异树高必须取 8..12",
                );
                assert_eq!(
                    tree.branch_count,
                    (1 + ((hash >> 26) & 1)) as u8,
                    "分杈条数必须取 1..2",
                );
                assert_eq!(
                    tree.branch_dir,
                    [((hash >> 27) & 3) as u8, ((hash >> 29) & 3) as u8],
                    "分杈方向必须取哈希高位",
                );
            } else {
                assert_eq!(
                    tree.height,
                    (5 + ((hash >> 7) & 0x7F) % 3) as i32,
                    "普通树高必须取 5..7",
                );
                assert_eq!(
                    tree.fluffy,
                    (hash >> 22) & 1 == 1,
                    "冠形档必须由哈希第 22 位独立确定",
                );
                assert_eq!(tree.branch_count, 0, "普通树不应带分杈");
            }
        }
    }
    assert!(generated > 0, "夹具失效:语料没有任何橡树");
    assert!(odd_seen > 0, "夹具失效:语料没有任何奇数哈希候选格");
}

/// Normal oak fixture differing only in the `fluffy` flag.
fn crown_fixture(fluffy: bool) -> OakTree {
    OakTree {
        root_x: 0,
        root_y: 100,
        root_z: 0,
        height: 6,
        fluffy,
        rare: false,
        branch_count: 0,
        branch_dir: [0, 0],
    }
}

#[test]
fn fluffy_crown_adds_decornered_top_layer() {
    // Fluffy adds a corner-clipped 3x3 (5-cell plus) layer at `top + 2`.
    let m = materials();
    let std = crown_fixture(false);
    let lush = crown_fixture(true);
    let top = 100 + 6 - 1;
    // Standard four tiers: two clipped 5x5s, full 3x3, and top plus.
    assert_eq!(oak_tree_block_at(&std, &m, 2, top - 1, 1), m.leaves);
    assert_eq!(oak_tree_block_at(&std, &m, 2, top - 1, 2), m.air);
    assert_eq!(oak_tree_block_at(&std, &m, 1, top, 1), m.leaves);
    assert_eq!(oak_tree_block_at(&std, &m, 1, top + 1, 0), m.leaves);
    assert_eq!(oak_tree_block_at(&std, &m, 1, top + 1, 1), m.air);
    // Extra `top + 2` tier: empty on standard, 5-cell plus on fluffy.
    assert_eq!(oak_tree_block_at(&std, &m, 0, top + 2, 0), m.air);
    assert_eq!(oak_tree_block_at(&lush, &m, 0, top + 2, 0), m.leaves);
    assert_eq!(oak_tree_block_at(&lush, &m, 1, top + 2, 0), m.leaves);
    assert_eq!(oak_tree_block_at(&lush, &m, 0, top + 2, 1), m.leaves);
    assert_eq!(oak_tree_block_at(&lush, &m, 1, top + 2, 1), m.air);
    // Lower tiers stay identical between both variants.
    for (dx, dz) in [(2, 1), (1, 1), (1, 0)] {
        for dy in -2..=1 {
            assert_eq!(
                oak_tree_block_at(&std, &m, dx, top + dy, dz),
                oak_tree_block_at(&lush, &m, dx, top + dy, dz),
                "({dx},{dy},{dz})",
            );
        }
    }
}

#[test]
fn rare_crown_reaches_three_with_air_only_branches() {
    // Rare crown reaches radius 3 with clipped corners and 3-block horizontal log branches.
    let m = materials();
    let tree = OakTree {
        root_x: 0,
        root_y: 100,
        root_z: 0,
        height: 10,
        fluffy: false,
        rare: true,
        branch_count: 2,
        branch_dir: [0, 2],
    };
    let top = 100 + 10 - 1;
    // Trunk takes precedence over leaves through the crown.
    for y in 100..=top {
        assert_eq!(oak_tree_block_at(&tree, &m, 0, y, 0), m.oak_log);
    }
    // Large crown: clipped 7x7, full 5x5, full 3x3, and top plus.
    assert_eq!(oak_tree_block_at(&tree, &m, 3, top - 2, 0), m.leaves);
    assert_eq!(oak_tree_block_at(&tree, &m, 0, top - 2, 3), m.leaves);
    assert_eq!(oak_tree_block_at(&tree, &m, 3, top - 2, 3), m.air);
    assert_eq!(oak_tree_block_at(&tree, &m, 3, top - 1, 1), m.leaves);
    assert_eq!(oak_tree_block_at(&tree, &m, 2, top, 2), m.leaves);
    assert_eq!(oak_tree_block_at(&tree, &m, 1, top + 1, 1), m.leaves);
    assert_eq!(oak_tree_block_at(&tree, &m, 0, top + 2, 0), m.leaves);
    assert_eq!(oak_tree_block_at(&tree, &m, 1, top + 2, 1), m.air);
    // Branches: branch 0 extends +X at `top - 4`, branch 1 extends +Z at `top - 5` (length 3).
    for step in 1..=3 {
        assert_eq!(oak_tree_block_at(&tree, &m, step, top - 4, 0), m.oak_log);
        assert_eq!(oak_tree_block_at(&tree, &m, 0, top - 5, step), m.oak_log);
    }
    assert_eq!(oak_tree_block_at(&tree, &m, 4, top - 4, 0), m.air);
    assert_eq!(oak_tree_block_at(&tree, &m, 0, top - 5, 4), m.air);
}

/// Finds the first deterministic rare tree in a fixed seed range.
fn first_rare_tree() -> (WorldgenParams, OakTree) {
    for seed in 1..=60 {
        let p = params(seed);
        for cz in -8..=8 {
            for cx in -8..=8 {
                if let Some(tree) = p.oak_tree_for_cell(cx, cz)
                    && tree.rare
                {
                    return (p, tree);
                }
            }
        }
    }
    panic!("夹具失效:语料里找不到珍异树");
}

#[test]
fn tree_writes_never_replace_solid() {
    // Trees and branches only overwrite air: a solid-stone chunk stays intact,
    // while an all-air chunk receives every branch log.
    let (p, tree) = first_rare_tree();
    assert!((8..=12).contains(&tree.height));
    assert!((1..=2).contains(&tree.branch_count));
    let cx = tree.root_x >> SECTION_SHIFT;
    let cz = tree.root_z >> SECTION_SHIFT;
    let stone = p.materials.stone;
    let mut dense = vec![stone; CHUNK_VOLUME];
    p.apply_oak_trees(cx, cz, &mut dense, &mut HeightMap::default());
    assert!(
        dense.iter().all(|&b| b == stone),
        "落笔改写了固体格(含分杈只替换空气语义被破坏)"
    );
    // Control: on an air chunk, branch cells actually write `oak_log`.
    let mut air = vec![p.materials.air; CHUNK_VOLUME];
    p.apply_oak_trees(cx, cz, &mut air, &mut HeightMap::default());
    let top = tree.root_y + tree.height - 1;
    for i in 0..tree.branch_count {
        let (dx, dz) = branch_offset(tree.branch_dir[i as usize]);
        let by = top - 4 - i32::from(i);
        for step in 1..=3 {
            let (wx, wz) = (tree.root_x + dx * step, tree.root_z + dz * step);
            if (wx >> SECTION_SHIFT) != cx || (wz >> SECTION_SHIFT) != cz {
                continue;
            }
            assert_eq!(
                air[dense_index(wx & (SECTION_SIZE - 1), by, wz & (SECTION_SIZE - 1))],
                p.materials.oak_log,
                "分杈格 ({wx},{by},{wz}) 未落为原木",
            );
        }
    }
}

/// Finds a deterministic rare tree whose radius-3 crown crosses a chunk boundary.
fn boundary_crossing_rare_tree() -> (WorldgenParams, OakTree) {
    for seed in 1..=60 {
        let p = params(seed);
        for cz in -16..=16 {
            for cx in -16..=16 {
                if let Some(tree) = p.oak_tree_for_cell(cx, cz) {
                    if !tree.rare {
                        continue;
                    }
                    if (tree.root_x - 3) >> SECTION_SHIFT != (tree.root_x + 3) >> SECTION_SHIFT
                        || (tree.root_z - 3) >> SECTION_SHIFT != (tree.root_z + 3) >> SECTION_SHIFT
                    {
                        return (p, tree);
                    }
                }
            }
        }
    }
    panic!("夹具失效:语料里找不到跨界珍异树");
}

#[test]
fn extended_reach_tree_matches_pointwise_across_boundary() {
    // Radius-3 crowns/branches crossing chunk boundaries must match pointwise queries.
    let (p, tree) = boundary_crossing_rare_tree();
    let top = tree.root_y + tree.height - 1;
    let mut touched = Vec::new();
    for cz in ((tree.root_z - 3) >> SECTION_SHIFT)..=((tree.root_z + 3) >> SECTION_SHIFT) {
        for cx in ((tree.root_x - 3) >> SECTION_SHIFT)..=((tree.root_x + 3) >> SECTION_SHIFT) {
            touched.push((cx, cz));
        }
    }
    assert!(touched.len() > 1, "夹具失效:该树未真正跨界");
    for (cx, cz) in touched {
        let mut dense = vec![p.materials.air; CHUNK_VOLUME];
        p.generate_chunk(cx, cz, &mut dense);
        for y in tree.root_y..=(top + 2) {
            for z in tree.root_z - 3..=tree.root_z + 3 {
                for x in tree.root_x - 3..=tree.root_x + 3 {
                    if (x >> SECTION_SHIFT) != cx || (z >> SECTION_SHIFT) != cz {
                        continue;
                    }
                    assert_eq!(
                        dense[dense_index(x & (SECTION_SIZE - 1), y, z & (SECTION_SIZE - 1))],
                        p.base_block_at(x, y, z),
                        "({x},{y},{z})",
                    );
                }
            }
        }
    }
}

/// Verifies every non-air cell of a max-height rare tree stays within the
/// `+/-3` horizontal and `[root_y, top + 2]` vertical envelope while hitting
/// radius 3 along all four branch directions and the crown.
#[test]
fn rare_shape_fits_radius_three_box() {
    let m = materials();
    let mut reached_axial = [false; 4];
    let mut reached_crown = false;
    for dir in 0..4u8 {
        let tree = OakTree {
            root_x: 0,
            root_y: 100,
            root_z: 0,
            height: 12,
            fluffy: false,
            rare: true,
            branch_count: 1,
            branch_dir: [dir, 0],
        };
        let top = 100 + 12 - 1;
        let (step_x, step_z) = branch_offset(dir);
        for y in 99..=(top + 3) {
            for z in -4..=4 {
                for x in -4..=4 {
                    let block = oak_tree_block_at(&tree, &m, x, y, z);
                    if block == m.air {
                        continue;
                    }
                    let dx = x.abs();
                    let dz = z.abs();
                    assert!(dx <= 3 && dz <= 3, "({x},{y},{z}) 水平伸出 ±3");
                    assert!((100..=(top + 2)).contains(&y), "({x},{y},{z}) 竖直伸出包络");
                    if block == m.oak_log
                        && y == top - 4
                        && x * step_x + z * step_z == 3
                        && (z * step_x - x * step_z) == 0
                    {
                        reached_axial[usize::from(dir)] = true;
                    }
                    if block == m.leaves && dx.max(dz) == 3 {
                        reached_crown = true;
                    }
                }
            }
        }
    }
    assert!(
        reached_axial.iter().all(|&hit| hit),
        "四个方向的分杈都必须打满 3 格:{reached_axial:?}"
    );
    assert!(reached_crown, "大冠旁侧必须有 3 格伸展");
}

/// Upper-bound guard: any tree whose `root_y + height + 1` reaches `WORLD_MAX_Y`
/// evaluates to air across its entire box (one block lower generates normally).
#[test]
fn crown_top_guard_rejects_at_upper_bound() {
    let m = materials();
    // Rare height 12: `root_y = 306` fits (`top + 2 = 319`), `root_y = 307` is rejected.
    let fitting = OakTree {
        root_x: 0,
        root_y: 306,
        root_z: 0,
        height: 12,
        fluffy: false,
        rare: true,
        branch_count: 2,
        branch_dir: [0, 2],
    };
    let top = 306 + 12 - 1;
    assert_eq!(oak_tree_block_at(&fitting, &m, 0, top + 2, 0), m.leaves);
    let touching = OakTree {
        root_x: 0,
        root_y: 307,
        root_z: 0,
        height: 12,
        fluffy: false,
        rare: true,
        branch_count: 2,
        branch_dir: [0, 2],
    };
    for y in 307..WORLD_MAX_Y {
        for z in -3..=3 {
            for x in -3..=3 {
                assert_eq!(
                    oak_tree_block_at(&touching, &m, x, y, z),
                    m.air,
                    "触界珍异树 ({x},{y},{z}) 必须为空"
                );
            }
        }
    }
    // Standard height 7: `root_y = 311` fits, `root_y = 312` is rejected.
    let std_fitting = OakTree {
        root_x: 0,
        root_y: 311,
        root_z: 0,
        height: 7,
        fluffy: false,
        rare: false,
        branch_count: 0,
        branch_dir: [0, 0],
    };
    let std_top = 311 + 7 - 1;
    assert_eq!(
        oak_tree_block_at(&std_fitting, &m, 0, std_top + 1, 0),
        m.leaves
    );
    assert_eq!(
        oak_tree_block_at(&std_fitting, &m, 0, std_top + 2, 0),
        m.air
    );
    let std_touching = OakTree {
        root_x: 0,
        root_y: 312,
        root_z: 0,
        height: 7,
        fluffy: false,
        rare: false,
        branch_count: 0,
        branch_dir: [0, 0],
    };
    for y in 312..WORLD_MAX_Y {
        for z in -3..=3 {
            for x in -3..=3 {
                assert_eq!(
                    oak_tree_block_at(&std_touching, &m, x, y, z),
                    m.air,
                    "触界普通树 ({x},{y},{z}) 必须为空"
                );
            }
        }
    }
}

/// Finds a deterministic rare tree with negative root coordinates crossing a chunk boundary.
fn negative_boundary_crossing_rare_tree() -> (WorldgenParams, OakTree) {
    for seed in 1..=60 {
        let p = params(seed);
        for cz in -16..=16 {
            for cx in -16..=16 {
                if let Some(tree) = p.oak_tree_for_cell(cx, cz) {
                    if !tree.rare {
                        continue;
                    }
                    if tree.root_x >= 0 && tree.root_z >= 0 {
                        continue;
                    }
                    if (tree.root_x - 3) >> SECTION_SHIFT != (tree.root_x + 3) >> SECTION_SHIFT
                        || (tree.root_z - 3) >> SECTION_SHIFT != (tree.root_z + 3) >> SECTION_SHIFT
                    {
                        return (p, tree);
                    }
                }
            }
        }
    }
    panic!("夹具失效:语料里找不到负坐标跨界珍异树");
}

#[test]
fn negative_extended_reach_tree_matches_pointwise_across_boundary() {
    // Negative-coordinate boundary-crossing rare tree matches pointwise queries.
    let (p, tree) = negative_boundary_crossing_rare_tree();
    assert!(
        tree.root_x < 0 || tree.root_z < 0,
        "夹具失效:该树不在负坐标"
    );
    let top = tree.root_y + tree.height - 1;
    let mut touched = Vec::new();
    for cz in ((tree.root_z - 3) >> SECTION_SHIFT)..=((tree.root_z + 3) >> SECTION_SHIFT) {
        for cx in ((tree.root_x - 3) >> SECTION_SHIFT)..=((tree.root_x + 3) >> SECTION_SHIFT) {
            touched.push((cx, cz));
        }
    }
    assert!(touched.len() > 1, "夹具失效:该树未真正跨界");
    for (cx, cz) in touched {
        let mut dense = vec![p.materials.air; CHUNK_VOLUME];
        p.generate_chunk(cx, cz, &mut dense);
        for y in tree.root_y..=(top + 2) {
            for z in tree.root_z - 3..=tree.root_z + 3 {
                for x in tree.root_x - 3..=tree.root_x + 3 {
                    if (x >> SECTION_SHIFT) != cx || (z >> SECTION_SHIFT) != cz {
                        continue;
                    }
                    assert_eq!(
                        dense[dense_index(x & (SECTION_SIZE - 1), y, z & (SECTION_SIZE - 1))],
                        p.base_block_at(x, y, z),
                        "({x},{y},{z})",
                    );
                }
            }
        }
    }
}
/// Pointwise probe queries can hand the tree layer a Y coordinate outside
/// the world range before any guard runs. Debug overflow checks must not
/// panic on the crown-layer Y comparison, and wrapped comparison keeps
/// out-of-reach layers air instead of matching a wrapped offset.
#[test]
fn extreme_probe_y_stays_air_without_overflow() {
    let (p, tree) = first_rare_tree();
    let m = &p.materials;
    assert_eq!(
        oak_tree_block_at(&tree, m, tree.root_x, i32::MIN, tree.root_z),
        m.air
    );
    assert_eq!(p.base_block_at(tree.root_x, i32::MIN, tree.root_z), m.air);
    assert_eq!(p.base_block_at(tree.root_x, i32::MAX, tree.root_z), m.air);
}
