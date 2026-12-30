use engine::native::contracts::KernelError;
use engine::native::contracts::world::{Materials, WorldgenOp, WorldgenParams};
use engine::native::worldgen::NativeWorldgen;

fn dummy_materials() -> Materials {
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
        water: 13,
        short_grass: 14,
    }
}

fn dummy_params() -> WorldgenParams {
    let mut perm = [0u8; 512];
    for (i, entry) in perm.iter_mut().enumerate() {
        *entry = (i % 256) as u8;
    }
    WorldgenParams::try_new(1, dummy_materials(), perm).unwrap()
}

#[test]
fn exact_capacity_succeeds() {
    let params = dummy_params();
    let op = NativeWorldgen;
    let mut dst = [0u16; 98304];

    let res = op.generate_chunk(&params, [0, 0], &mut dst);
    assert_eq!(res, Ok(98304));
}

#[test]
fn short_capacity_fails_without_mutating() {
    let params = dummy_params();
    let op = NativeWorldgen;
    let mut dst = [0xABCDu16; 98303];

    let res = op.generate_chunk(&params, [0, 0], &mut dst);
    assert_eq!(
        res,
        Err(KernelError::OutputTooSmall {
            needed: 98304,
            available: 98303
        })
    );
    assert!(
        dst.iter().all(|&cell| cell == 0xABCD),
        "destination canary must stay unchanged"
    );
}

#[test]
fn extra_capacity_succeeds_retains_canary() {
    let params = dummy_params();
    let op = NativeWorldgen;
    let mut dst = [0u16; 98305];
    dst[98304] = 0xABCD;

    let res = op.generate_chunk(&params, [0, 0], &mut dst);
    assert_eq!(res, Ok(98304));
    assert_eq!(dst[98304], 0xABCD);
}

#[test]
fn reusing_the_output_matches_a_fresh_chunk() {
    let params = dummy_params();
    let op = NativeWorldgen;
    let mut dst = [0u16; 98304];

    let res1 = op.generate_chunk(&params, [0, 0], &mut dst);
    assert_eq!(res1, Ok(98304));
    let res2 = op.generate_chunk(&params, [1, 0], &mut dst);
    assert_eq!(res2, Ok(98304));
    let mut fresh = vec![u16::MAX; dst.len()];
    op.generate_chunk(&params, [1, 0], &mut fresh).unwrap();
    assert_eq!(dst.as_slice(), fresh);
}

#[test]
fn duplicate_material_rejected_unless_water_air() {
    let mut perm = [0u8; 512];
    for (i, entry) in perm.iter_mut().enumerate() {
        *entry = (i % 256) as u8;
    }

    let mut m = dummy_materials();

    m.water = 0;
    assert!(WorldgenParams::try_new(1, m, perm).is_ok());

    m.water = 13;
    m.dirt = 1;
    assert!(WorldgenParams::try_new(1, m, perm).is_err());

    m.dirt = 2;
    m.short_grass = 0;
    assert!(WorldgenParams::try_new(1, m, perm).is_err());
}

#[test]
fn success_overwrites_every_destination_cell() {
    let params = dummy_params();
    let op = NativeWorldgen;
    let mut dst = [0xABCDu16; 98304];

    let res = op.generate_chunk(&params, [0, 0], &mut dst);
    assert_eq!(res, Ok(98304));
    assert!(
        !dst.contains(&0xABCD),
        "unwritten canary cell left in destination"
    );
}

#[test]
fn seeded_params_matches_all_independent_go_headers() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../testdata/runtime-migration/server/worldgen-seeding.json"
    ))
    .unwrap();
    let rows = fixture["headers"].as_array().unwrap();
    assert_eq!(rows.len(), 24);
    for row in rows {
        let expected = row["header_hex"].as_str().unwrap();
        let bytes: Vec<u8> = (0..expected.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&expected[i..i + 2], 16).unwrap())
            .collect();
        assert_eq!(bytes.len(), 566);
        let ids: Vec<u16> = bytes[24..54]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let materials = Materials {
            air: ids[0],
            stone: ids[1],
            dirt: ids[2],
            grass: ids[3],
            bedrock: ids[4],
            snow: ids[5],
            sand: ids[6],
            clay: ids[7],
            gravel: ids[8],
            iron_ore: ids[9],
            coal_ore: ids[10],
            oak_log: ids[11],
            leaves: ids[12],
            water: ids[13],
            short_grass: ids[14],
        };
        let seed = i64::from_le_bytes(bytes[8..16].try_into().unwrap());
        let params = engine::native::worldgen::seeded_params(seed, materials).unwrap();
        let mut actual = b"MGW1".to_vec();
        actual.extend(3u32.to_le_bytes());
        actual.extend(params.seed().to_le_bytes());
        actual.extend((-64i32).to_le_bytes());
        actual.extend(320i32.to_le_bytes());
        for id in params.materials().as_slice() {
            actual.extend(id.to_le_bytes());
        }
        actual.extend(params.perm());
        assert_eq!(actual, bytes, "seed {seed}, row {row}");
        assert_eq!(&params.perm()[..256], &params.perm()[256..]);
        let mut counts = [0u16; 256];
        for byte in &params.perm()[..256] {
            counts[usize::from(*byte)] += 1;
        }
        assert_eq!(counts, [1; 256]);
    }
}

#[test]
fn seeded_params_preserves_material_rejection_and_water_alias() {
    let mut materials = dummy_materials();
    materials.water = materials.air;
    assert!(engine::native::worldgen::seeded_params(42, materials).is_ok());
    materials.dirt = materials.stone;
    assert_eq!(
        engine::native::worldgen::seeded_params(42, materials),
        Err(KernelError::InvalidInput)
    );
}

#[test]
fn snow_layer_lava_underground_and_vegetation_must_be_distinct_from_generated_materials() {
    use engine::native::contracts::world::{
        CHUNK_BIOME_VOLUME, OverworldBiomes, OverworldUnderground, OverworldVegetation,
    };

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
    let params = dummy_params();
    let air = params.materials().air;
    for id in params.materials().as_slice() {
        assert_eq!(
            params
                .clone()
                .with_overworld(id, 90, underground, biomes, vegetation),
            Err(KernelError::InvalidInput)
        );
        if id != air {
            assert_eq!(
                params
                    .clone()
                    .with_overworld(85, id, underground, biomes, vegetation),
                Err(KernelError::InvalidInput)
            );
        }
    }
    assert_eq!(
        params
            .clone()
            .with_overworld(85, 85, underground, biomes, vegetation),
        Err(KernelError::InvalidInput)
    );
    let mut dup_underground = underground;
    dup_underground.copper_ore = dup_underground.deepslate;
    assert_eq!(
        params
            .clone()
            .with_overworld(85, 90, dup_underground, biomes, vegetation),
        Err(KernelError::InvalidInput)
    );
    let mut conflict_lava = underground;
    conflict_lava.diamond_ore = 90;
    assert_eq!(
        params
            .clone()
            .with_overworld(85, 90, conflict_lava, biomes, vegetation),
        Err(KernelError::InvalidInput)
    );
    let mut dup_veg = vegetation;
    dup_veg.poppy = dup_veg.dandelion;
    assert_eq!(
        params
            .clone()
            .with_overworld(85, 90, underground, biomes, dup_veg),
        Err(KernelError::InvalidInput)
    );
    let mut veg_conflict_base = vegetation;
    veg_conflict_base.birch_log = params.materials().oak_log;
    assert_eq!(
        params
            .clone()
            .with_overworld(85, 90, underground, biomes, veg_conflict_base),
        Err(KernelError::InvalidInput)
    );
    let mut veg_conflict_underground = vegetation;
    veg_conflict_underground.melon = underground.deepslate;
    assert_eq!(
        params
            .clone()
            .with_overworld(85, 90, underground, biomes, veg_conflict_underground),
        Err(KernelError::InvalidInput)
    );
    let mut veg_conflict_snow = vegetation;
    veg_conflict_snow.cactus = 85;
    assert_eq!(
        params
            .clone()
            .with_overworld(85, 90, underground, biomes, veg_conflict_snow),
        Err(KernelError::InvalidInput)
    );
    let mut veg_conflict_lava = vegetation;
    veg_conflict_lava.sugar_cane = 90;
    assert_eq!(
        params
            .clone()
            .with_overworld(85, 90, underground, biomes, veg_conflict_lava),
        Err(KernelError::InvalidInput)
    );
    let mut dup_biomes = biomes;
    dup_biomes.savanna = dup_biomes.jungle;
    assert_eq!(
        params
            .clone()
            .with_overworld(85, 90, underground, dup_biomes, vegetation),
        Err(KernelError::InvalidInput)
    );
    assert!(
        params
            .clone()
            .with_overworld(85, air, underground, biomes, vegetation)
            .is_ok()
    );
    let overworld = params
        .with_overworld(85, 90, underground, biomes, vegetation)
        .unwrap();

    let op = NativeWorldgen;
    let mut short_blocks = vec![0xABCDu16; 98303];
    let mut ok_biomes = vec![0xEEu8; CHUNK_BIOME_VOLUME];
    assert_eq!(
        op.generate_chunk_with_biomes(&overworld, [0, 0], &mut short_blocks, &mut ok_biomes),
        Err(KernelError::OutputTooSmall {
            needed: 98304,
            available: 98303,
        })
    );
    assert!(short_blocks.iter().all(|&b| b == 0xABCD));
    assert!(ok_biomes.iter().all(|&b| b == 0xEE));

    let mut ok_blocks = vec![0xABCDu16; 98304];
    let mut short_biomes = vec![0xEEu8; CHUNK_BIOME_VOLUME - 1];
    assert_eq!(
        op.generate_chunk_with_biomes(&overworld, [0, 0], &mut ok_blocks, &mut short_biomes),
        Err(KernelError::OutputTooSmall {
            needed: CHUNK_BIOME_VOLUME,
            available: CHUNK_BIOME_VOLUME - 1,
        })
    );
    assert!(ok_blocks.iter().all(|&b| b == 0xABCD));
    assert!(short_biomes.iter().all(|&b| b == 0xEE));

    let mut extra_blocks = vec![0xABCDu16; 98305];
    let mut extra_biomes = vec![0xEEu8; CHUNK_BIOME_VOLUME + 1];
    assert_eq!(
        op.generate_chunk_with_biomes(&overworld, [0, 0], &mut extra_blocks, &mut extra_biomes),
        Ok((98304, CHUNK_BIOME_VOLUME))
    );
    assert_eq!(extra_blocks[98304], 0xABCD);
    assert_eq!(extra_biomes[CHUNK_BIOME_VOLUME], 0xEE);
    assert!(extra_biomes[..CHUNK_BIOME_VOLUME].iter().all(|&b| b < 12));

    let depths = dummy_params().with_depths(10);
    let mut depths_blocks = vec![0u16; 98304];
    let mut depths_biomes = vec![0xFFu8; CHUNK_BIOME_VOLUME];
    assert_eq!(
        op.generate_chunk_with_biomes(&depths, [0, 0], &mut depths_blocks, &mut depths_biomes),
        Ok((98304, CHUNK_BIOME_VOLUME))
    );
    assert!(depths_biomes.iter().all(|&b| b == 10));

    let base = dummy_params();
    let mut base_biomes = vec![0xFFu8; CHUNK_BIOME_VOLUME];
    assert_eq!(
        op.generate_chunk_with_biomes(&base, [0, 0], &mut depths_blocks, &mut base_biomes),
        Ok((98304, CHUNK_BIOME_VOLUME))
    );
    assert!(base_biomes.iter().all(|&b| b == 0));
}
