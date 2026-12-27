use crate::worldgen_params;
use domain::blocks::{AIR, BEDROCK, LAVA_SOURCE, WATER_SOURCE};
use domain::{Dimension, MAX_Y, MIN_Y};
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
    let wet = worldgen_params(42, Dimension::OVERWORLD, true).unwrap();
    let dry = worldgen_params(42, Dimension::OVERWORLD, false).unwrap();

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

    let wet = worldgen_params(42, Dimension::OVERWORLD, true).unwrap();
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
