use crate::worldgen_params;
use domain::blocks::{AIR, BEDROCK, LAVA_SOURCE, WATER_SOURCE};
use domain::{BiomeId, Dimension, MAX_Y, MIN_Y, WorldPreset};
use engine::native::{
    contracts::world::{ProbeOp, ProbeQuery, ProbeValue, WorldgenOp, WorldgenParams},
    world_probe::NativeWorldProbe,
    worldgen::NativeWorldgen,
};

fn chunk(p: &WorldgenParams, at: [i32; 2]) -> Vec<u16> {
    let mut blocks = vec![0; ((MAX_Y - MIN_Y) * 256) as usize];
    NativeWorldgen.generate_chunk(p, at, &mut blocks).unwrap();
    blocks
}

#[test]
fn overworld_underground_has_caves_deep_lava_water_and_probe_parity() {
    let wet = worldgen_params(42, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    let dry = worldgen_params(42, WorldPreset::Default, Dimension::OVERWORLD, false).unwrap();

    let mut cave_air = 0usize;
    let mut deep_lava = 0usize;
    let mut underground_water = 0usize;
    let mut probed = 0usize;

    for (cx, cz) in [(0, 0), (-1, -1), (1, 0), (-2, 0)] {
        let blocks = chunk(&wet, [cx, cz]);
        let dry_blocks = chunk(&dry, [cx, cz]);
        assert!(!dry_blocks.contains(&WATER_SOURCE));
        assert!(!dry_blocks.contains(&LAVA_SOURCE));

        let base_x = cx * 16;
        let base_z = cz * 16;
        for lz in 0..16 {
            for lx in 0..16 {
                let wx = base_x + lx;
                let wz = base_z + lz;
                let mut h_val = [ProbeValue::default(); 1];
                NativeWorldProbe
                    .probe(&wet, &[ProbeQuery::Height { x: wx, z: wz }], &mut h_val)
                    .unwrap();
                let ProbeValue::Height(height) = h_val[0] else {
                    panic!("missing height");
                };
                let idx = |y: i32| ((y - MIN_Y) as usize) * 256 + (lz * 16 + lx) as usize;
                assert_eq!(blocks[idx(MIN_Y)], BEDROCK);
                for y in (MIN_Y + 1)..=(height - 4) {
                    let b = blocks[idx(y)];
                    if b == AIR {
                        cave_air += 1;
                    } else if b == LAVA_SOURCE && y <= -55 {
                        deep_lava += 1;
                    } else if b == WATER_SOURCE && y <= height - 6 {
                        underground_water += 1;
                    }
                    if probed < 64 && matches!(b, AIR | WATER_SOURCE | LAVA_SOURCE) {
                        let mut out = [ProbeValue::default(); 2];
                        NativeWorldProbe
                            .probe(
                                &wet,
                                &[
                                    ProbeQuery::Base {
                                        position: [wx, y, wz],
                                    },
                                    ProbeQuery::Terrain {
                                        position: [wx, y, wz],
                                    },
                                ],
                                &mut out,
                            )
                            .unwrap();
                        assert_eq!(
                            out,
                            [ProbeValue::Block(b), ProbeValue::Block(b)],
                            "probe parity mismatch at ({wx},{y},{wz})"
                        );
                        probed += 1;
                    }
                }
            }
        }
    }
    assert!(
        cave_air > 1000 && deep_lava > 100 && underground_water > 50,
        "cave_air={cave_air} deep_lava={deep_lava} underground_water={underground_water}"
    );
    assert_eq!(probed, 64);
}

#[test]
fn overworld_generates_deepslate_and_full_ore_tier_with_probe_parity() {
    use domain::blocks::{
        COAL_ORE, COPPER_ORE, DEEPSLATE, DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE,
        DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE, DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE,
        DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, GOLD_ORE, IRON_ORE, LAPIS_ORE, REDSTONE_ORE, STONE,
    };

    let wet = worldgen_params(42, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    let expected_ores = [
        COAL_ORE,
        IRON_ORE,
        COPPER_ORE,
        GOLD_ORE,
        REDSTONE_ORE,
        LAPIS_ORE,
        DIAMOND_ORE,
        DEEPSLATE_COAL_ORE,
        DEEPSLATE_IRON_ORE,
        DEEPSLATE_COPPER_ORE,
        DEEPSLATE_GOLD_ORE,
        DEEPSLATE_REDSTONE_ORE,
        DEEPSLATE_LAPIS_ORE,
        DEEPSLATE_DIAMOND_ORE,
    ];
    let mut seen_ores = [0usize; 14];
    let mut deepslate_count = 0usize;
    let mut probed = 0usize;

    for cz in -3..3 {
        for cx in -3..3 {
            let blocks = chunk(&wet, [cx, cz]);
            let base_x = cx * 16;
            let base_z = cz * 16;
            for y in (MIN_Y + 1)..=96 {
                let layer = ((y - MIN_Y) as usize) * 256;
                for lz in 0..16 {
                    for lx in 0..16 {
                        let b = blocks[layer + lz * 16 + lx];
                        if y <= 0 {
                            assert_ne!(
                                b,
                                STONE,
                                "stone below y=0 at ({},{},{})",
                                base_x + lx as i32,
                                y,
                                base_z + lz as i32
                            );
                        }
                        if b == DEEPSLATE {
                            deepslate_count += 1;
                        } else if let Some(slot) = expected_ores.iter().position(|&id| id == b) {
                            seen_ores[slot] += 1;
                            if probed < 32 {
                                let wx = base_x + lx as i32;
                                let wz = base_z + lz as i32;
                                let mut out = [ProbeValue::default(); 2];
                                NativeWorldProbe
                                    .probe(
                                        &wet,
                                        &[
                                            ProbeQuery::Base {
                                                position: [wx, y, wz],
                                            },
                                            ProbeQuery::Terrain {
                                                position: [wx, y, wz],
                                            },
                                        ],
                                        &mut out,
                                    )
                                    .unwrap();
                                assert_eq!(
                                    out,
                                    [ProbeValue::Block(b), ProbeValue::Block(b)],
                                    "ore probe mismatch at ({wx},{y},{wz})"
                                );
                                probed += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    assert!(deepslate_count > 10_000, "expected deep deepslate layer");
    for (ore, count) in expected_ores.iter().zip(seen_ores) {
        assert!(count > 0, "expected ore block {ore} in Overworld");
    }
    assert_eq!(probed, 32);
}

fn chunk_with_biomes(p: &WorldgenParams, at: [i32; 2]) -> (Vec<u16>, Vec<u8>) {
    use engine::native::contracts::world::CHUNK_BIOME_VOLUME;
    let mut blocks = vec![0; ((MAX_Y - MIN_Y) * 256) as usize];
    let mut biomes = vec![0; CHUNK_BIOME_VOLUME];
    NativeWorldgen
        .generate_chunk_with_biomes(p, at, &mut blocks, &mut biomes)
        .unwrap();
    (blocks, biomes)
}

#[test]
fn overworld_separates_ocean_floor_from_water_and_high_ground() {
    use domain::{BIOMES_PER_SECTION, BiomeId, BlockPos, chunk_biome_cell};

    let p = worldgen_params(12345, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    let (ocean, ocean_biomes) = chunk_with_biomes(&p, [0, 0]);
    let dry = chunk(
        &worldgen_params(12345, WorldPreset::Default, Dimension::OVERWORLD, false).unwrap(),
        [0, 0],
    );
    let (mountains, mountain_biomes) = chunk_with_biomes(&p, [-16, 16]);
    let sea = (62 - MIN_Y) as usize * 256;
    for i in 0..256 {
        assert_eq!((ocean[sea + i], ocean[sea + 256 + i]), (WATER_SOURCE, AIR));
        assert_eq!(dry[sea + i], AIR);
        assert_ne!(mountains[(80 - MIN_Y) as usize * 256 + i], AIR);
    }
    let (sec, cell) = chunk_biome_cell(BlockPos::new(0, 62, 0)).unwrap();
    assert_eq!(
        ocean_biomes[sec * BIOMES_PER_SECTION + cell],
        BiomeId::OCEAN.get()
    );
    let (msec, mcell) = chunk_biome_cell(BlockPos::new(-256, 100, 256)).unwrap();
    assert_eq!(
        mountain_biomes[msec * BIOMES_PER_SECTION + mcell],
        BiomeId::MOUNTAINS.get()
    );

    let mut probe = [ProbeValue::default(); 3];
    NativeWorldProbe
        .probe(
            &p,
            &[
                ProbeQuery::Height { x: 0, z: 0 },
                ProbeQuery::Base {
                    position: [0, 62, 0],
                },
                ProbeQuery::Biome {
                    position: [0, 62, 0],
                },
            ],
            &mut probe,
        )
        .unwrap();
    let ProbeValue::Height(floor) = probe[0] else {
        panic!("missing height")
    };
    assert!(floor < 62);
    assert_eq!(probe[1], ProbeValue::Block(WATER_SOURCE));
    assert_eq!(probe[2], ProbeValue::Biome(BiomeId::OCEAN.get()));
    let floor = (floor - MIN_Y) as usize * 256;
    assert_eq!(ocean[floor], dry[floor]);
    assert!(!matches!(dry[floor], AIR | WATER_SOURCE));
    assert_eq!((dry[floor + 256], ocean[floor + 256]), (AIR, WATER_SOURCE));
}

#[test]
fn overworld_snow_lands_on_exposed_ground_and_crowns_with_probe_parity() {
    use domain::blocks::{BlockId, GRASS, SHORT_GRASS, SNOW_BLOCK, SNOW_LAYER_1, block_id};

    let p = worldgen_params(12345, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    for [cx, cz] in [[120, 96], [40, 40]] {
        let (blocks, biomes) = chunk_with_biomes(&p, [cx, cz]);
        let at = |i: usize, y: i32| blocks[(y - MIN_Y) as usize * 256 + i];
        let mut ground_snow = 0usize;
        let mut crown_snow = 0usize;
        for i in 0..256 {
            let y = (MIN_Y..MAX_Y).rev().find(|&y| at(i, y) != AIR).unwrap();
            let top = at(i, y);
            let below = at(i, y - 1);
            if top == SNOW_LAYER_1 {
                let is_leaves = block_id(below).is_some_and(BlockId::is_leaves);
                assert!(
                    matches!(below, GRASS | SNOW_BLOCK) || is_leaves,
                    "snow at ({cx},{cz}) col {i} y={y} over unexpected block {below}"
                );
                if is_leaves {
                    crown_snow += 1;
                } else {
                    ground_snow += 1;
                }
            }
            assert_ne!(
                top, SHORT_GRASS,
                "snowy plains should not spawn short grass"
            );
            let wx = cx * 16 + (i % 16) as i32;
            let wz = cz * 16 + (i / 16) as i32;
            let queries: [_; 32] = std::array::from_fn(|n| ProbeQuery::Base {
                position: [wx, y + n as i32 - 29, wz],
            });
            let mut values = [ProbeValue::default(); 32];
            NativeWorldProbe.probe(&p, &queries, &mut values).unwrap();
            for (n, value) in values.into_iter().enumerate() {
                assert_eq!(
                    value,
                    ProbeValue::Block(at(i, y + n as i32 - 29)),
                    "column {i} at index {n}"
                );
            }
            let (sec, cell) = domain::chunk_biome_cell(domain::BlockPos::new(wx, y, wz)).unwrap();
            let mut bval = [ProbeValue::default(); 1];
            NativeWorldProbe
                .probe(
                    &p,
                    &[ProbeQuery::Biome {
                        position: [wx, y, wz],
                    }],
                    &mut bval,
                )
                .unwrap();
            assert_eq!(
                bval[0],
                ProbeValue::Biome(biomes[sec * domain::BIOMES_PER_SECTION + cell])
            );
        }
        assert!(
            ground_snow > 100,
            "expected substantial snow cover in ({cx},{cz}), got ground={ground_snow} crown={crown_snow}"
        );
    }
}

#[test]
fn overworld_trees_cross_negative_chunk_edges_with_block_and_biome_probe_parity() {
    use domain::blocks::{BlockId, block_id};

    let p = worldgen_params(42, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    let mut found = None;
    'search: for cz in -12..0 {
        for cx in -12..-1 {
            let west = chunk(&p, [cx, cz]);
            let east = chunk(&p, [cx + 1, cz]);
            for lz in 0..16 {
                for y in 64..110 {
                    let row = (y - MIN_Y) as usize * 256 + lz * 16;
                    if block_id(west[row + 15]).is_some_and(BlockId::is_leaves)
                        && block_id(east[row]).is_some_and(BlockId::is_leaves)
                    {
                        found = Some((cx, cz));
                        break 'search;
                    }
                }
            }
        }
    }
    let (cx, cz) = found.expect("expected negative cross-chunk canopy");
    let (west, west_biomes) = chunk_with_biomes(&p, [cx, cz]);
    let (east, east_biomes) = chunk_with_biomes(&p, [cx + 1, cz]);
    assert_eq!(east, chunk(&p, [cx + 1, cz]));
    assert_eq!(west, chunk(&p, [cx, cz]));

    let edge_x = (cx + 1) * 16;
    let base_z = cz * 16;
    for lz in 0..16 {
        let wz = base_z + lz as i32;
        for y in 60..110 {
            let row = (y - MIN_Y) as usize * 256 + lz * 16;
            let pair = [west[row + 15], east[row]];
            let queries = [
                ProbeQuery::Base {
                    position: [edge_x - 1, y, wz],
                },
                ProbeQuery::Base {
                    position: [edge_x, y, wz],
                },
                ProbeQuery::Biome {
                    position: [edge_x - 1, y, wz],
                },
                ProbeQuery::Biome {
                    position: [edge_x, y, wz],
                },
            ];
            let mut values = [ProbeValue::default(); 4];
            NativeWorldProbe.probe(&p, &queries, &mut values).unwrap();
            assert_eq!(values[0], ProbeValue::Block(pair[0]));
            assert_eq!(values[1], ProbeValue::Block(pair[1]));
            let (ws, wc) =
                domain::chunk_biome_cell(domain::BlockPos::new(edge_x - 1, y, wz)).unwrap();
            let (es, ec) = domain::chunk_biome_cell(domain::BlockPos::new(edge_x, y, wz)).unwrap();
            assert_eq!(
                values[2],
                ProbeValue::Biome(west_biomes[ws * domain::BIOMES_PER_SECTION + wc])
            );
            assert_eq!(
                values[3],
                ProbeValue::Biome(east_biomes[es * domain::BIOMES_PER_SECTION + ec])
            );
        }
    }
}

#[test]
fn distant_snow_tints_existing_ground_and_leaves_the_sea_alone() {
    use domain::blocks::SNOW_BLOCK;
    use engine::native::{
        contracts::world::{LodFace, LodOp, LodQuad, LodRequest, LodScratch, LodStep},
        lod::NativeLod,
    };
    let params = worldgen_params(12345, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    let mut scratch = LodScratch::try_new().unwrap();
    let mut out = vec![LodQuad::default(); 3136];
    let mut tops = |tile: [i32; 2], origin: [i32; 2], step| {
        let request = LodRequest {
            params: &params,
            tile,
            step,
        };
        let n = NativeLod.build(&request, &mut scratch, &mut out).unwrap();
        out[..n]
            .iter()
            .filter(|q| {
                q.face() == LodFace::Top
                    && q.x() < origin[0] + 16
                    && q.z() < origin[1] + 16
                    && q.x() + i32::from(q.w()) > origin[0]
                    && q.z() + i32::from(q.d()) > origin[1]
            })
            .copied()
            .collect::<Vec<_>>()
    };
    for step in [LodStep::Two, LodStep::Four, LodStep::Eight] {
        let snow = tops([30, 24], [1920, 1536], step);
        assert!(snow.iter().any(|q| q.material() == SNOW_BLOCK));
        let water = tops([0, 0], [0, 0], step);
        assert!(!water.is_empty());
        assert!(
            water
                .iter()
                .all(|q| q.material() == WATER_SOURCE && q.y() == 62)
        );
    }
}

#[test]
fn snow_cannot_rest_on_water_and_does_not_change_the_depths() {
    use domain::blocks::SNOW_LAYER_1;

    let p = worldgen_params(12345, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    let ocean = chunk(&p, [0, 0]);
    assert!(!ocean.contains(&SNOW_LAYER_1));
    let sea = (62 - MIN_Y) as usize * 256;
    assert!(ocean[sea..sea + 256].iter().all(|&b| b == WATER_SOURCE));
    let depths = worldgen_params(12345, WorldPreset::Default, Dimension::DEPTHS, true).unwrap();
    assert!(!chunk(&depths, [120, 96]).contains(&SNOW_LAYER_1));
}

#[test]
fn depths_generates_enclosed_caverns_with_ores_and_uniform_depths_biome() {
    use domain::BiomeId;
    use domain::blocks::{COAL_ORE, IRON_ORE, STONE};

    let overworld = worldgen_params(42, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    let wet = worldgen_params(42, WorldPreset::Default, Dimension::DEPTHS, true).unwrap();
    let dry = worldgen_params(42, WorldPreset::Default, Dimension::DEPTHS, false).unwrap();
    let (sample, biomes) = chunk_with_biomes(&wet, [0, 0]);
    let (dry_sample, dry_biomes) = chunk_with_biomes(&dry, [0, 0]);
    assert_eq!(sample, dry_sample);
    assert_eq!(biomes, dry_biomes);
    assert!(biomes.iter().all(|&b| b == BiomeId::DEPTHS.get()));
    assert_ne!(sample, chunk(&overworld, [0, 0]));

    let mut coal = 0usize;
    let mut iron = 0usize;
    let mut air = 0usize;
    for (cx, cz) in [(0, 0), (1, 0), (0, 1), (-1, -1)] {
        let (blocks, chunk_biomes) = chunk_with_biomes(&wet, [cx, cz]);
        assert!(chunk_biomes.iter().all(|&b| b == BiomeId::DEPTHS.get()));
        for lz in 0..16 {
            for lx in 0..16 {
                assert_eq!(blocks[lz * 16 + lx], BEDROCK);
                for y in 127..MAX_Y {
                    assert_eq!(blocks[(y - MIN_Y) as usize * 256 + lz * 16 + lx], BEDROCK);
                }
            }
        }
        for &b in &blocks {
            assert!(
                matches!(b, AIR | STONE | BEDROCK | COAL_ORE | IRON_ORE),
                "unexpected depths block {b}"
            );
            coal += usize::from(b == COAL_ORE);
            iron += usize::from(b == IRON_ORE);
            air += usize::from(b == AIR);
        }
    }
    assert!(
        air > 0 && coal > 0 && iron > 0,
        "air={air} coal={coal} iron={iron}"
    );

    let mut out = [ProbeValue::default(); 4];
    let queries = [
        ProbeQuery::Height { x: 4, z: 7 },
        ProbeQuery::Base {
            position: [4, -64, 7],
        },
        ProbeQuery::Base {
            position: [4, 200, 7],
        },
        ProbeQuery::Biome {
            position: [4, 40, 7],
        },
    ];
    NativeWorldProbe.probe(&wet, &queries, &mut out).unwrap();
    assert_eq!(
        out,
        [
            ProbeValue::Height(MAX_Y - 1),
            ProbeValue::Block(BEDROCK),
            ProbeValue::Block(BEDROCK),
            ProbeValue::Biome(BiomeId::DEPTHS.get()),
        ]
    );
}

#[test]
fn overworld_generates_all_twelve_biomes_with_distinct_surface_and_vegetation() {
    use domain::blocks::{
        ACACIA_LEAVES, ACACIA_LOG, BIRCH_LEAVES, BIRCH_LOG, BlockId, CLAY, DIRT, GRASS, GRAVEL,
        JUNGLE_LEAVES, JUNGLE_LOG, LEAVES, OAK_LOG, SAND, SHORT_GRASS, SNOW_BLOCK, SNOW_LAYER_1,
        SPRUCE_LEAVES, SPRUCE_LOG, STONE, block_id,
    };
    use domain::{BIOME_ID_MAX, BIOMES_PER_SECTION, BiomeId, BlockPos, chunk_biome_cell};

    let p = worldgen_params(12345, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    let overworld_biomes = [
        BiomeId::PLAINS,
        BiomeId::FOREST,
        BiomeId::BIRCH_FOREST,
        BiomeId::TAIGA,
        BiomeId::DESERT,
        BiomeId::SNOWY_PLAINS,
        BiomeId::SWAMP,
        BiomeId::OCEAN,
        BiomeId::BEACH,
        BiomeId::MOUNTAINS,
        BiomeId::JUNGLE,
        BiomeId::SAVANNA,
    ];
    let mut representative: [Option<[i32; 2]>; BIOME_ID_MAX as usize] =
        [None; BIOME_ID_MAX as usize];
    let mut found_count = 0usize;

    for cz in (-128..=128).step_by(4) {
        for cx in (-128..=128).step_by(4) {
            let wx = cx * 16 + 8;
            let wz = cz * 16 + 8;
            let mut h_out = [ProbeValue::default(); 1];
            NativeWorldProbe
                .probe(&p, &[ProbeQuery::Height { x: wx, z: wz }], &mut h_out)
                .unwrap();
            let ProbeValue::Height(h) = h_out[0] else {
                panic!("missing height");
            };
            let mut b_out = [ProbeValue::default(); 1];
            NativeWorldProbe
                .probe(
                    &p,
                    &[ProbeQuery::Biome {
                        position: [wx, h, wz],
                    }],
                    &mut b_out,
                )
                .unwrap();
            let ProbeValue::Biome(raw) = b_out[0] else {
                panic!("missing biome");
            };
            let idx = usize::from(raw);
            let qualifies = raw != BiomeId::DEPTHS.get()
                && idx < usize::from(BIOME_ID_MAX)
                && representative[idx].is_none()
                && (raw != BiomeId::MOUNTAINS.get() || h >= 92);
            if qualifies {
                let corners = [
                    [cx * 16, h, cz * 16],
                    [cx * 16 + 15, h, cz * 16],
                    [cx * 16, h, cz * 16 + 15],
                    [cx * 16 + 15, h, cz * 16 + 15],
                ]
                .map(|position| ProbeQuery::Biome { position });
                let mut cb = [ProbeValue::default(); 4];
                NativeWorldProbe.probe(&p, &corners, &mut cb).unwrap();
                let matches = cb.iter().filter(|&&v| v == ProbeValue::Biome(raw)).count();
                if matches >= 3 {
                    representative[idx] = Some([cx, cz]);
                    found_count += 1;
                    if found_count == overworld_biomes.len() {
                        break;
                    }
                }
            }
        }
        if found_count == overworld_biomes.len() {
            break;
        }
    }

    for biome in overworld_biomes {
        assert!(
            representative[usize::from(biome.get())].is_some(),
            "missing representative chunk for Overworld biome {biome:?}"
        );
    }

    let inspect = |biome: BiomeId| {
        let [cx0, cz0] = representative[usize::from(biome.get())].unwrap();
        let mut grass_surf = 0usize;
        let mut sand_surf = 0usize;
        let mut stone_gravel_snow_surf = 0usize;
        let mut short_grass = 0usize;
        let mut logs = 0usize;
        let mut leaves = 0usize;
        let mut snow_layers = 0usize;
        let mut water_62 = 0usize;
        let mut clay_or_dirt_floor = 0usize;
        let mut cols = 0usize;
        let mut species_wood = (0usize, 0usize);
        let (expected_log, expected_leaves) = match biome {
            BiomeId::BIRCH_FOREST => (BIRCH_LOG, BIRCH_LEAVES),
            BiomeId::TAIGA => (SPRUCE_LOG, SPRUCE_LEAVES),
            BiomeId::JUNGLE => (JUNGLE_LOG, JUNGLE_LEAVES),
            BiomeId::SAVANNA => (ACACIA_LOG, ACACIA_LEAVES),
            _ => (OAK_LOG, LEAVES),
        };

        for dcz in 0..2 {
            for dcx in 0..2 {
                let cx = cx0 + dcx;
                let cz = cz0 + dcz;
                let (blocks, biomes) = chunk_with_biomes(&p, [cx, cz]);
                for lz in 0..16 {
                    for lx in 0..16 {
                        let wx = cx * 16 + lx;
                        let wz = cz * 16 + lz;
                        let mut h_out = [ProbeValue::default(); 1];
                        NativeWorldProbe
                            .probe(&p, &[ProbeQuery::Height { x: wx, z: wz }], &mut h_out)
                            .unwrap();
                        let ProbeValue::Height(h) = h_out[0] else {
                            panic!("missing height");
                        };
                        let (sec, cell) = chunk_biome_cell(BlockPos::new(wx, h, wz)).unwrap();
                        if biomes[sec * BIOMES_PER_SECTION + cell] != biome.get() {
                            continue;
                        }
                        cols += 1;
                        let col_idx = |y: i32| (y - MIN_Y) as usize * 256 + (lz * 16 + lx) as usize;
                        let surf = blocks[col_idx(h)];
                        grass_surf += usize::from(surf == GRASS);
                        sand_surf += usize::from(surf == SAND);
                        stone_gravel_snow_surf +=
                            usize::from(matches!(surf, STONE | GRAVEL | SNOW_BLOCK));
                        if h <= 62 && blocks[col_idx(62)] == WATER_SOURCE {
                            water_62 += 1;
                        }
                        if matches!(surf, CLAY | DIRT | GRAVEL)
                            || (h > MIN_Y + 2
                                && (blocks[col_idx(h - 2)] == CLAY
                                    || blocks[col_idx(h - 3)] == CLAY))
                        {
                            clay_or_dirt_floor += 1;
                        }
                        for y in (h + 1)..=(h + 14).min(MAX_Y - 1) {
                            let b = blocks[col_idx(y)];
                            short_grass += usize::from(b == SHORT_GRASS);
                            logs += usize::from(block_id(b).is_some_and(BlockId::is_log));
                            leaves += usize::from(block_id(b).is_some_and(BlockId::is_leaves));
                            species_wood.0 += usize::from(b == expected_log);
                            species_wood.1 += usize::from(b == expected_leaves);
                            snow_layers += usize::from(b == SNOW_LAYER_1);
                        }
                    }
                }
            }
        }
        (
            cols,
            grass_surf,
            sand_surf,
            stone_gravel_snow_surf,
            short_grass,
            logs,
            leaves,
            snow_layers,
            water_62,
            clay_or_dirt_floor,
            species_wood,
        )
    };

    let (d_cols, d_grass, d_sand, _, d_sg, d_logs, _, d_snow, _, _, _) = inspect(BiomeId::DESERT);
    assert!(d_cols > 0 && d_sand > 0 && d_grass == 0 && d_sg == 0 && d_logs == 0 && d_snow == 0);

    let (b_cols, _, b_sand, _, b_sg, b_logs, _, _, _, _, _) = inspect(BiomeId::BEACH);
    assert!(b_cols > 0 && b_sand > 0 && b_sg == 0 && b_logs == 0);
    let [bcx, bcz] = representative[usize::from(BiomeId::BEACH.get())].unwrap();
    let mut beach_clay = 0usize;
    let mut beach_sub_sand = 0usize;
    for dcz in -2..=3 {
        for dcx in -2..=3 {
            let (blocks, biomes) = chunk_with_biomes(&p, [bcx + dcx, bcz + dcz]);
            for lz in (0..16).step_by(2) {
                for lx in (0..16).step_by(2) {
                    let wx = (bcx + dcx) * 16 + lx;
                    let wz = (bcz + dcz) * 16 + lz;
                    let mut h_out = [ProbeValue::default(); 1];
                    NativeWorldProbe
                        .probe(&p, &[ProbeQuery::Height { x: wx, z: wz }], &mut h_out)
                        .unwrap();
                    let ProbeValue::Height(h) = h_out[0] else {
                        continue;
                    };
                    let (sec, cell) = chunk_biome_cell(BlockPos::new(wx, h, wz)).unwrap();
                    if biomes[sec * BIOMES_PER_SECTION + cell] != BiomeId::BEACH.get()
                        || h < MIN_Y + 4
                    {
                        continue;
                    }
                    let col_idx = |y: i32| (y - MIN_Y) as usize * 256 + (lz * 16 + lx) as usize;
                    beach_sub_sand += usize::from(blocks[col_idx(h - 1)] == SAND);
                    beach_clay += usize::from(
                        blocks[col_idx(h - 2)] == CLAY || blocks[col_idx(h - 3)] == CLAY,
                    );
                }
            }
        }
    }
    assert!(
        beach_sub_sand > 0 && beach_clay > 0,
        "expected beach subsurface sand ({beach_sub_sand}) and clay pockets ({beach_clay})"
    );

    let (o_cols, _, _, _, o_sg, o_logs, _, o_snow, o_water, _, _) = inspect(BiomeId::OCEAN);
    assert!(o_cols > 0 && o_water > 0 && o_sg == 0 && o_logs == 0 && o_snow == 0);

    let (sp_cols, _, _, _, sp_sg, _, _, sp_snow, _, _, _) = inspect(BiomeId::SNOWY_PLAINS);
    assert!(sp_cols > 0 && sp_snow > 0 && sp_sg == 0);

    let (m_cols, _, _, m_rock, _, _, _, _, _, _, _) = inspect(BiomeId::MOUNTAINS);
    assert!(m_cols > 0 && m_rock > 0);

    let (sw_cols, sw_grass, _, _, _, sw_logs, sw_leaves, _, sw_water, sw_clay, sw_wood) =
        inspect(BiomeId::SWAMP);
    assert!(
        sw_cols > 0
            && sw_grass > 0
            && sw_water > 0
            && sw_clay > 0
            && sw_logs > 0
            && sw_leaves > 0
            && sw_wood.0 > 0
            && sw_wood.1 > 0,
        "swamp missing expected features: cols={sw_cols} grass={sw_grass} water={sw_water} clay={sw_clay} logs={sw_logs} leaves={sw_leaves}"
    );

    let (f_cols, f_grass, _, _, f_sg, f_logs, f_leaves, _, _, _, f_wood) = inspect(BiomeId::FOREST);
    assert!(
        f_cols > 0 && f_grass > 0 && f_logs > 0 && f_leaves > 0 && f_wood.0 > 0 && f_wood.1 > 0
    );

    let (bf_cols, bf_grass, _, _, _, bf_logs, bf_leaves, _, _, _, bf_wood) =
        inspect(BiomeId::BIRCH_FOREST);
    assert!(
        bf_cols > 0
            && bf_grass > 0
            && bf_logs > 0
            && bf_leaves > 0
            && bf_wood.0 > 0
            && bf_wood.1 > 0
    );

    let (t_cols, _, _, _, _, t_logs, t_leaves, _, _, t_floor, t_wood) = inspect(BiomeId::TAIGA);
    assert!(
        t_cols > 0 && t_logs > 0 && t_leaves > 0 && t_floor > 0 && t_wood.0 > 0 && t_wood.1 > 0
    );

    let (j_cols, j_grass, _, _, _, j_logs, j_leaves, _, _, _, j_wood) = inspect(BiomeId::JUNGLE);
    assert!(
        j_cols > 0 && j_grass > 0 && j_logs > 0 && j_leaves > 0 && j_wood.0 > 0 && j_wood.1 > 0
    );

    let (s_cols, s_grass, _, _, _, s_logs, s_leaves, _, _, _, s_wood) = inspect(BiomeId::SAVANNA);
    assert!(
        s_cols > 0 && s_grass > 0 && s_logs > 0 && s_leaves > 0 && s_wood.0 > 0 && s_wood.1 > 0
    );

    let (p_cols, p_grass, _, _, p_sg, _, _, _, _, _, _) = inspect(BiomeId::PLAINS);
    assert!(p_cols > 0 && p_grass > 0 && p_sg > 0);
    assert!(
        p_sg * f_grass > f_sg * p_grass,
        "expected plains short-grass ratio ({p_sg}/{p_grass}) > forest ({f_sg}/{f_grass})"
    );
}

#[test]
fn overworld_worldgen_params_produces_multi_species_trees_and_flora_with_support_invariants() {
    use crate::{
        blocks_cactus_neighbor, is_empty_collision_block, supports_cactus_base,
        supports_ground_flora, supports_mushroom, supports_sugar_cane_base,
    };
    use domain::BiomeId;
    use domain::blocks::{
        ACACIA_LEAVES, ACACIA_LOG, ALLIUM, AZURE_BLUET, BIRCH_LEAVES, BIRCH_LOG, BLOCK_ID_MAX,
        BLUE_ORCHID, BROWN_MUSHROOM, BlockId, CACTUS, CORNFLOWER, DANDELION, FERN, JUNGLE_LEAVES,
        JUNGLE_LOG, LARGE_FERN_LOWER, LARGE_FERN_UPPER, LEAVES, LILY_OF_THE_VALLEY, MELON, OAK_LOG,
        OXEYE_DAISY, POPPY, PUMPKIN, RED_MUSHROOM, SHORT_GRASS, SNOW_LAYER_1, SPRUCE_LEAVES,
        SPRUCE_LOG, SUGAR_CANE, TALL_GRASS_LOWER, TALL_GRASS_UPPER, block_id,
    };

    let p = worldgen_params(42, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    let target_biomes = [
        BiomeId::PLAINS,
        BiomeId::FOREST,
        BiomeId::BIRCH_FOREST,
        BiomeId::TAIGA,
        BiomeId::DESERT,
        BiomeId::SNOWY_PLAINS,
        BiomeId::SWAMP,
        BiomeId::BEACH,
        BiomeId::MOUNTAINS,
        BiomeId::JUNGLE,
        BiomeId::SAVANNA,
    ];
    let mut chunks = Vec::new();
    for biome in target_biomes {
        let mut found = 0usize;
        'scan: for cz in (-120..=120).step_by(3) {
            for cx in (-120..=120).step_by(3) {
                let wx = cx * 16 + 8;
                let wz = cz * 16 + 8;
                let mut h_out = [ProbeValue::default(); 1];
                NativeWorldProbe
                    .probe(&p, &[ProbeQuery::Height { x: wx, z: wz }], &mut h_out)
                    .unwrap();
                let ProbeValue::Height(h) = h_out[0] else {
                    continue;
                };
                let mut b_out = [ProbeValue::default(); 1];
                NativeWorldProbe
                    .probe(
                        &p,
                        &[ProbeQuery::Biome {
                            position: [wx, h, wz],
                        }],
                        &mut b_out,
                    )
                    .unwrap();
                if b_out[0] == ProbeValue::Biome(biome.get()) {
                    chunks.push([cx, cz]);
                    found += 1;
                    if found == 8 {
                        break 'scan;
                    }
                }
            }
        }
        assert!(found > 0, "failed to locate chunks for {biome:?}");
    }

    let tracked = [
        ("oak_log", OAK_LOG),
        ("oak_leaves", LEAVES),
        ("birch_log", BIRCH_LOG),
        ("birch_leaves", BIRCH_LEAVES),
        ("spruce_log", SPRUCE_LOG),
        ("spruce_leaves", SPRUCE_LEAVES),
        ("jungle_log", JUNGLE_LOG),
        ("jungle_leaves", JUNGLE_LEAVES),
        ("acacia_log", ACACIA_LOG),
        ("acacia_leaves", ACACIA_LEAVES),
        ("dandelion", DANDELION),
        ("poppy", POPPY),
        ("blue_orchid", BLUE_ORCHID),
        ("allium", ALLIUM),
        ("azure_bluet", AZURE_BLUET),
        ("oxeye_daisy", OXEYE_DAISY),
        ("cornflower", CORNFLOWER),
        ("lily_of_the_valley", LILY_OF_THE_VALLEY),
        ("short_grass", SHORT_GRASS),
        ("fern", FERN),
        ("tall_grass_lower", TALL_GRASS_LOWER),
        ("tall_grass_upper", TALL_GRASS_UPPER),
        ("large_fern_lower", LARGE_FERN_LOWER),
        ("large_fern_upper", LARGE_FERN_UPPER),
        ("sugar_cane", SUGAR_CANE),
        ("cactus", CACTUS),
        ("brown_mushroom", BROWN_MUSHROOM),
        ("red_mushroom", RED_MUSHROOM),
        ("pumpkin", PUMPKIN),
        ("melon", MELON),
    ];
    let mut counts = [0usize; 30];
    let mut probed = 0usize;

    for at in chunks {
        let blocks = chunk(&p, at);
        assert!(blocks.iter().all(|&b| b < BLOCK_ID_MAX));
        let base_x = at[0] * 16;
        let base_z = at[1] * 16;
        for lz in 0..16 {
            for lx in 0..16 {
                let wx = base_x + lx;
                let wz = base_z + lz;
                let mut h_out = [ProbeValue::default(); 1];
                NativeWorldProbe
                    .probe(&p, &[ProbeQuery::Height { x: wx, z: wz }], &mut h_out)
                    .unwrap();
                let ProbeValue::Height(h) = h_out[0] else {
                    continue;
                };
                let idx = |y: i32| ((y - MIN_Y) as usize) * 256 + (lz * 16 + lx) as usize;
                let y_lo = (h + 1).max(MIN_Y + 1);
                let y_hi = (h + 16).min(MAX_Y - 1);
                for y in y_lo..=y_hi {
                    let b = blocks[idx(y)];
                    if b == AIR {
                        continue;
                    }
                    if let Some(pos) = tracked.iter().position(|&(_, id)| id == b) {
                        counts[pos] += 1;
                        if probed < 64 && counts[pos] == 1 {
                            let mut out = [ProbeValue::default(); 1];
                            NativeWorldProbe
                                .probe(
                                    &p,
                                    &[ProbeQuery::Base {
                                        position: [wx, y, wz],
                                    }],
                                    &mut out,
                                )
                                .unwrap();
                            assert_eq!(
                                out[0],
                                ProbeValue::Block(b),
                                "probe mismatch ({wx},{y},{wz})"
                            );
                            probed += 1;
                        }
                    }
                    let below = blocks[idx(y - 1)];
                    let Some(kind) = block_id(b) else {
                        panic!("unregistered generated block {b}");
                    };
                    if b == SNOW_LAYER_1 {
                        assert!(
                            !is_empty_collision_block(below) && below != CACTUS,
                            "snow over non-solid block {below} at ({wx},{y},{wz})"
                        );
                    } else if kind.is_flower()
                        || matches!(kind, BlockId::ShortGrass | BlockId::Fern)
                    {
                        assert!(
                            supports_ground_flora(below),
                            "flora {kind:?} on invalid support {below} at ({wx},{y},{wz})"
                        );
                    } else if b == TALL_GRASS_LOWER {
                        assert!(supports_ground_flora(below));
                        assert_eq!(blocks[idx(y + 1)], TALL_GRASS_UPPER);
                    } else if b == TALL_GRASS_UPPER {
                        assert_eq!(below, TALL_GRASS_LOWER);
                    } else if b == LARGE_FERN_LOWER {
                        assert!(supports_ground_flora(below));
                        assert_eq!(blocks[idx(y + 1)], LARGE_FERN_UPPER);
                    } else if b == LARGE_FERN_UPPER {
                        assert_eq!(below, LARGE_FERN_LOWER);
                    } else if b == SUGAR_CANE && below != SUGAR_CANE {
                        assert!(
                            supports_sugar_cane_base(below),
                            "sugar cane base on {below} at ({wx},{y},{wz})"
                        );
                    } else if b == CACTUS {
                        assert!(
                            supports_cactus_base(below),
                            "cactus on {below} at ({wx},{y},{wz})"
                        );
                        let adj = [
                            [wx - 1, y, wz],
                            [wx + 1, y, wz],
                            [wx, y, wz - 1],
                            [wx, y, wz + 1],
                        ]
                        .map(|position| ProbeQuery::Base { position });
                        let mut n_out = [ProbeValue::default(); 4];
                        NativeWorldProbe.probe(&p, &adj, &mut n_out).unwrap();
                        for value in n_out {
                            let ProbeValue::Block(nb) = value else {
                                panic!("expected neighbor block");
                            };
                            assert!(
                                !blocks_cactus_neighbor(nb),
                                "cactus neighbor {nb} blocks cactus at ({wx},{y},{wz})"
                            );
                        }
                    } else if kind.is_mushroom() {
                        assert!(
                            supports_mushroom(below),
                            "mushroom on invalid support {below} at ({wx},{y},{wz})"
                        );
                    }
                }
            }
        }
    }

    for ((name, _), count) in tracked.iter().zip(counts) {
        assert!(count > 0, "worldgen_params failed to produce {name}");
    }
    assert_eq!(probed, tracked.len());
}

#[test]
fn flat_preset_generates_classic_stack_plains_and_no_water() {
    use domain::BIOMES_PER_CHUNK;
    use domain::blocks::{DIRT, GRASS};

    let flat = worldgen_params(42, WorldPreset::Flat, Dimension::OVERWORLD, true).unwrap();
    let mut blocks = vec![0; ((MAX_Y - MIN_Y) * 256) as usize];
    let mut biomes = vec![u8::MAX; BIOMES_PER_CHUNK];

    for (cx, cz) in [(0, 0), (-3, 5)] {
        NativeWorldgen
            .generate_chunk_with_biomes(&flat, [cx, cz], &mut blocks, &mut biomes)
            .unwrap();
        assert!(biomes.iter().all(|&b| b == BiomeId::PLAINS.get()));
        for lz in 0..16 {
            for lx in 0..16 {
                let col = (lz * 16 + lx) as usize;
                let at = |y: i32| blocks[((y - MIN_Y) as usize) * 256 + col];
                assert_eq!(at(-64), BEDROCK);
                assert_eq!(at(-63), DIRT);
                assert_eq!(at(-62), DIRT);
                assert_eq!(at(-61), GRASS);
                for y in -60..MAX_Y {
                    assert_eq!(
                        at(y),
                        AIR,
                        "unexpected block at ({cx},{cz}) ({lx},{y},{lz})"
                    );
                }
            }
        }
        let wx = cx * 16 + 7;
        let wz = cz * 16 + 9;
        let mut out = [ProbeValue::default(); 5];
        NativeWorldProbe
            .probe(
                &flat,
                &[
                    ProbeQuery::Height { x: wx, z: wz },
                    ProbeQuery::Base {
                        position: [wx, -64, wz],
                    },
                    ProbeQuery::Base {
                        position: [wx, -62, wz],
                    },
                    ProbeQuery::Base {
                        position: [wx, -61, wz],
                    },
                    ProbeQuery::Base {
                        position: [wx, 62, wz],
                    },
                ],
                &mut out,
            )
            .unwrap();
        assert_eq!(
            out,
            [
                ProbeValue::Height(-61),
                ProbeValue::Block(BEDROCK),
                ProbeValue::Block(DIRT),
                ProbeValue::Block(GRASS),
                ProbeValue::Block(AIR),
            ]
        );
    }
}

#[test]
fn overworld_trees_emit_non_persistent_leaves_with_distances_one_to_six() {
    use domain::blocks::{BlockId, WoodSpecies, block_id, state_of};

    let p = worldgen_params(42, WorldPreset::Default, Dimension::OVERWORLD, true).unwrap();
    let target_biomes = [
        BiomeId::FOREST,
        BiomeId::BIRCH_FOREST,
        BiomeId::TAIGA,
        BiomeId::SWAMP,
        BiomeId::JUNGLE,
        BiomeId::SAVANNA,
    ];
    let mut chunks = Vec::new();
    for biome in target_biomes {
        let mut found = 0usize;
        'scan: for cz in (-90..=90).step_by(3) {
            for cx in (-90..=90).step_by(3) {
                let wx = cx * 16 + 8;
                let wz = cz * 16 + 8;
                let mut h_out = [ProbeValue::default(); 1];
                NativeWorldProbe
                    .probe(&p, &[ProbeQuery::Height { x: wx, z: wz }], &mut h_out)
                    .unwrap();
                let ProbeValue::Height(h) = h_out[0] else {
                    continue;
                };
                let mut b_out = [ProbeValue::default(); 1];
                NativeWorldProbe
                    .probe(
                        &p,
                        &[ProbeQuery::Biome {
                            position: [wx, h, wz],
                        }],
                        &mut b_out,
                    )
                    .unwrap();
                if b_out[0] == ProbeValue::Biome(biome.get()) {
                    chunks.push([cx, cz]);
                    found += 1;
                    if found == 2 {
                        break 'scan;
                    }
                }
            }
        }
        assert!(found > 0, "failed to locate chunk for {biome:?}");
    }

    let mut dist_one = [0usize; 5];
    let mut outer = [0usize; 5];
    let mut max_dist_seen = 0u8;
    let mut checked_dist_one_adj = 0usize;

    for at in chunks {
        let blocks = chunk(&p, at);
        let base_x = at[0] * 16;
        let base_z = at[1] * 16;
        for lz in 0..16 {
            for lx in 0..16 {
                let wx = base_x + lx;
                let wz = base_z + lz;
                let mut h_out = [ProbeValue::default(); 1];
                NativeWorldProbe
                    .probe(&p, &[ProbeQuery::Height { x: wx, z: wz }], &mut h_out)
                    .unwrap();
                let ProbeValue::Height(h) = h_out[0] else {
                    continue;
                };
                let y_lo = (h + 1).max(MIN_Y + 1);
                let y_hi = (h + 16).min(MAX_Y - 1);
                for y in y_lo..=y_hi {
                    let b = blocks[((y - MIN_Y) as usize) * 256 + (lz * 16 + lx) as usize];
                    let Some(state) = state_of(b) else {
                        continue;
                    };
                    let Some(species) = WoodSpecies::from_leaves_block(state.block()) else {
                        continue;
                    };
                    let distance = state.leaf_distance().expect("leaf state has distance");
                    assert_eq!(
                        state.persistent(),
                        Some(false),
                        "worldgen leaf at ({wx},{y},{wz}) must not be persistent"
                    );
                    assert!(
                        (1..=6).contains(&distance),
                        "worldgen leaf at ({wx},{y},{wz}) had invalid distance {distance}"
                    );
                    max_dist_seen = max_dist_seen.max(distance);

                    let slot = species as usize;
                    if distance == 1 {
                        dist_one[slot] += 1;
                        let neighbors = [
                            [wx - 1, y, wz],
                            [wx + 1, y, wz],
                            [wx, y - 1, wz],
                            [wx, y + 1, wz],
                            [wx, y, wz - 1],
                            [wx, y, wz + 1],
                        ]
                        .map(|position| ProbeQuery::Base { position });
                        let mut out = [ProbeValue::default(); 6];
                        NativeWorldProbe.probe(&p, &neighbors, &mut out).unwrap();
                        let adj_log = out.iter().any(|v| match *v {
                            ProbeValue::Block(nb) => block_id(nb).is_some_and(BlockId::is_log),
                            _ => false,
                        });
                        assert!(
                            adj_log,
                            "distance-1 leaf at ({wx},{y},{wz}) has no 6-adjacent log"
                        );
                        checked_dist_one_adj += 1;
                    } else {
                        outer[slot] += 1;
                    }
                }
            }
        }
    }

    for species in WoodSpecies::ALL {
        let slot = species as usize;
        assert!(
            dist_one[slot] > 0,
            "{species:?} missing distance-1 leaves in Overworld chunks"
        );
        assert!(
            outer[slot] > 0,
            "{species:?} missing outer (distance >= 2) leaves in Overworld chunks"
        );
    }
    assert!(checked_dist_one_adj > 0);
    assert!(
        max_dist_seen >= 4,
        "expected outer distances >= 4, got {max_dist_seen}"
    );
}
