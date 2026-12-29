use engine::native::contracts::KernelError;
use engine::native::contracts::world::{
    Materials, ProbeOp, ProbeQuery, ProbeValue, WorldgenParams,
};
use engine::native::world_probe::NativeWorldProbe;

fn release_abi_params(seed: i64, mutate_perm: bool) -> WorldgenParams {
    let materials = Materials {
        air: 1,
        stone: 2,
        dirt: 3,
        grass: 4,
        bedrock: 5,
        snow: 6,
        sand: 7,
        clay: 8,
        gravel: 9,
        iron_ore: 10,
        coal_ore: 11,
        oak_log: 12,
        leaves: 13,
        water: 14,
        short_grass: 15,
    };
    let mut perm = [0u8; 512];
    for (i, entry) in perm.iter_mut().enumerate() {
        *entry = (i % 256) as u8;
    }
    if mutate_perm {
        perm[1] = 0x20;
    }
    WorldgenParams::try_new(seed, materials, perm).unwrap()
}

fn canary() -> ProbeValue {
    ProbeValue::Block(0xA5A5)
}

#[test]
fn probe_mode_and_count() {
    let params = release_abi_params(0, false);
    let op = NativeWorldProbe;

    let mut dst = [ProbeValue::default(); 1];
    let res = op.probe(&params, &[ProbeQuery::Height { x: 3, z: 5 }], &mut dst);
    assert_eq!(res, Ok(1));
    assert!(matches!(dst[0], ProbeValue::Height(_)));

    let mut ctx = [ProbeValue::default(); 3];
    let res = op.probe(
        &params,
        &[
            ProbeQuery::Terrain {
                position: [3, -65, 5],
            },
            ProbeQuery::Height { x: 3, z: 5 },
            ProbeQuery::Terrain {
                position: [3, 320, 5],
            },
        ],
        &mut ctx,
    );
    assert_eq!(res, Ok(3));
    assert_eq!(ctx[1], dst[0]);

    let mut pair = [ProbeValue::default(); 2];
    let res = op.probe(
        &params,
        &[
            ProbeQuery::Terrain {
                position: [3, 0, 5],
            },
            ProbeQuery::Base {
                position: [3, 0, 5],
            },
        ],
        &mut pair,
    );
    assert_eq!(res, Ok(2));
    assert!(matches!(pair[0], ProbeValue::Block(_)));
    assert_eq!(pair[0], pair[1]);
}

#[test]
fn terrain_out_of_world_y_is_air() {
    let params = release_abi_params(0, false);
    let op = NativeWorldProbe;
    let air = params.materials().air;

    let mut dst = [ProbeValue::default(); 2];
    let res = op.probe(
        &params,
        &[
            ProbeQuery::Terrain {
                position: [3, -65, 5],
            },
            ProbeQuery::Terrain {
                position: [3, 320, 5],
            },
        ],
        &mut dst,
    );
    assert_eq!(res, Ok(2));
    assert_eq!(dst, [ProbeValue::Block(air), ProbeValue::Block(air)]);
}

#[test]
fn base_includes_seeded_decoration() {
    let params = release_abi_params(0, false);
    let op = NativeWorldProbe;

    let mut pair = [ProbeValue::default(); 2];
    let res = op.probe(
        &params,
        &[
            ProbeQuery::Terrain {
                position: [-64, 64, -64],
            },
            ProbeQuery::Base {
                position: [-64, 64, -64],
            },
        ],
        &mut pair,
    );
    assert_eq!(res, Ok(2));
    assert_eq!(pair[0], ProbeValue::Block(1));
    assert_eq!(pair[1], ProbeValue::Block(14));
    assert_ne!(pair[0], pair[1]);
}

#[test]
fn count_bounds() {
    let params = release_abi_params(0, false);
    let op = NativeWorldProbe;

    let mut one = [ProbeValue::default(); 1];
    let res = op.probe(&params, &[ProbeQuery::Height { x: 3, z: 5 }], &mut one);
    assert_eq!(res, Ok(1));

    let full: Vec<ProbeQuery> = (0..64).map(|i| ProbeQuery::Height { x: i, z: i }).collect();
    let mut staged = [canary(); 64];
    let res = op.probe(&params, &full, &mut staged);
    assert_eq!(res, Ok(64));
    assert!(
        !staged.contains(&canary()),
        "all 64 destination slots must be written"
    );

    let over: Vec<ProbeQuery> = (0..65).map(|i| ProbeQuery::Height { x: i, z: i }).collect();
    let mut untouched = [canary(); 65];
    let before = untouched;
    let res = op.probe(&params, &over, &mut untouched);
    assert_eq!(res, Err(KernelError::InvalidInput));
    assert_eq!(untouched, before);

    let mut untouched = [canary(); 4];
    let before = untouched;
    let res = op.probe(&params, &[], &mut untouched);
    assert_eq!(res, Err(KernelError::InvalidInput));
    assert_eq!(untouched, before);
}

#[test]
fn short_output_canary() {
    let params = release_abi_params(0, false);
    let op = NativeWorldProbe;

    let full: Vec<ProbeQuery> = (0..64).map(|i| ProbeQuery::Height { x: i, z: i }).collect();
    let mut dst = [canary(); 63];
    let before = dst;
    let res = op.probe(&params, &full, &mut dst);
    assert_eq!(
        res,
        Err(KernelError::OutputTooSmall {
            needed: 64,
            available: 63
        })
    );
    assert_eq!(dst, before);
}

#[test]
fn extra_capacity_preserves_suffix() {
    let params = release_abi_params(0, false);
    let op = NativeWorldProbe;

    let queries = [
        ProbeQuery::Height { x: 3, z: 5 },
        ProbeQuery::Base {
            position: [-64, 64, -64],
        },
    ];
    let mut dst = [canary(); 4];
    let res = op.probe(&params, &queries, &mut dst);
    assert_eq!(res, Ok(2));
    assert!(matches!(dst[0], ProbeValue::Height(_)));
    assert!(matches!(dst[1], ProbeValue::Block(_)));
    assert_eq!(dst[2], canary());
    assert_eq!(dst[3], canary());
}

#[test]
fn query_order_preserved() {
    let params = release_abi_params(0, false);
    let op = NativeWorldProbe;

    let queries = [
        ProbeQuery::Height { x: 3, z: 5 },
        ProbeQuery::Terrain {
            position: [3, 0, 5],
        },
        ProbeQuery::Base {
            position: [-64, 64, -64],
        },
        ProbeQuery::Height { x: -7, z: -13 },
        ProbeQuery::Terrain {
            position: [-7, -64, -13],
        },
        ProbeQuery::Base {
            position: [-7, 319, -13],
        },
    ];
    let mut batch = [ProbeValue::default(); 6];
    let res = op.probe(&params, &queries, &mut batch);
    assert_eq!(res, Ok(6));

    for (index, query) in queries.iter().enumerate() {
        let mut single = [ProbeValue::default(); 1];
        let res = op.probe(&params, &[*query], &mut single);
        assert_eq!(res, Ok(1));
        assert_eq!(batch[index], single[0], "query {index} out of order");
    }
}

#[test]
fn scratch_free_reuse() {
    let op = NativeWorldProbe;

    for (seed, mutate_perm) in [(0, false), (1, false), (0, true), (1, true)] {
        let params = release_abi_params(seed, mutate_perm);
        for count in [1usize, 3, 64] {
            let queries: Vec<ProbeQuery> = (0..count as i32)
                .map(|i| ProbeQuery::Base {
                    position: [i - 4, 64 + i, i * 3],
                })
                .collect();
            let mut dst = vec![ProbeValue::default(); count];
            let res = op.probe(&params, &queries, &mut dst);
            assert_eq!(res, Ok(count));
        }
    }
}

#[test]
fn biome_probe_matches_preset_and_clamps_out_of_bounds_y() {
    use engine::native::contracts::world::{
        CHUNK_BIOME_VOLUME, OverworldBiomes, OverworldUnderground, OverworldVegetation, WorldgenOp,
    };
    use engine::native::worldgen::NativeWorldgen;

    let op = NativeWorldProbe;
    let base = release_abi_params(42, false);
    let mut dst = [canary(); 2];
    assert_eq!(
        op.probe(
            &base,
            &[
                ProbeQuery::Biome {
                    position: [0, 64, 0]
                },
                ProbeQuery::Biome {
                    position: [-7, 400, 19]
                },
            ],
            &mut dst
        ),
        Ok(2)
    );
    assert_eq!(dst, [ProbeValue::Biome(0), ProbeValue::Biome(0)]);

    let depths = base.clone().with_depths(10);
    assert_eq!(
        op.probe(
            &depths,
            &[
                ProbeQuery::Biome {
                    position: [0, -100, 0]
                },
                ProbeQuery::Biome {
                    position: [15, 500, -15]
                },
            ],
            &mut dst
        ),
        Ok(2)
    );
    assert_eq!(dst, [ProbeValue::Biome(10), ProbeValue::Biome(10)]);

    let underground = OverworldUnderground {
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
    let biomes = OverworldBiomes {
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
    let vegetation = OverworldVegetation {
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
    let overworld = base
        .with_overworld(85, 90, underground, biomes, vegetation)
        .unwrap();
    let mut blocks = vec![0u16; 98304];
    let mut chunk_biomes = vec![0u8; CHUNK_BIOME_VOLUME];
    NativeWorldgen
        .generate_chunk_with_biomes(&overworld, [-1, 2], &mut blocks, &mut chunk_biomes)
        .unwrap();

    let mut out = [canary(); 4];
    let queries = [
        ProbeQuery::Biome {
            position: [-16, -64, 32],
        },
        ProbeQuery::Biome {
            position: [-16, -100, 32],
        },
        ProbeQuery::Biome {
            position: [-1, 319, 47],
        },
        ProbeQuery::Biome {
            position: [-1, 400, 47],
        },
    ];
    assert_eq!(op.probe(&overworld, &queries, &mut out), Ok(4));
    assert_eq!(out[0], ProbeValue::Biome(chunk_biomes[0]));
    assert_eq!(out[1], out[0]);
    assert_eq!(
        out[2],
        ProbeValue::Biome(chunk_biomes[CHUNK_BIOME_VOLUME - 1])
    );
    assert_eq!(out[3], out[2]);
}
