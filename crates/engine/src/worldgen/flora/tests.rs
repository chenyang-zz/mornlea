use super::*;
use crate::native::contracts::world::{OverworldBiomes, OverworldUnderground, OverworldVegetation};
use crate::worldgen::{CHUNK_VOLUME, Materials, SECTION_SHIFT, TerrainPreset};

const SNOW_LAYER: u16 = 85;
const LAVA: u16 = 90;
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

fn overworld_params(seed: i64) -> WorldgenParams {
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
        water: 13,
        short_grass: 14,
    };
    WorldgenParams {
        seed,
        preset: TerrainPreset::Overworld {
            snow_layer: SNOW_LAYER,
            lava: LAVA,
            underground: TEST_UNDERGROUND,
            biomes: TEST_BIOMES,
            vegetation: TEST_VEGETATION,
            leaf_distances: None,
        },
        materials,
        perm: shuffled_perm(seed),
    }
}

fn find_chunks_for_biome(
    params: &WorldgenParams,
    target: CoreBiome,
    limit: usize,
) -> Vec<(i32, i32)> {
    let mut found = Vec::new();
    for cz in (-120..=120).step_by(3) {
        for cx in (-120..=120).step_by(3) {
            let wx = (cx << SECTION_SHIFT) + 8;
            let wz = (cz << SECTION_SHIFT) + 8;
            let h = params.height_at(wx, wz);
            if params.overworld_core_biome_at_block_clamped(wx, h, wz) == target {
                found.push((cx, cz));
                if found.len() == limit {
                    return found;
                }
            }
        }
    }
    found
}

#[test]
fn all_five_tree_species_and_every_overworld_flora_generate_with_ecological_invariants() {
    let params = overworld_params(42);
    let m = params.materials;
    let v = TEST_VEGETATION;
    let mut dense = vec![0u16; CHUNK_VOLUME];

    let mut chunks = Vec::new();
    for biome in [
        CoreBiome::Plains,
        CoreBiome::Forest,
        CoreBiome::BirchForest,
        CoreBiome::Taiga,
        CoreBiome::Desert,
        CoreBiome::Swamp,
        CoreBiome::Beach,
        CoreBiome::Mountains,
        CoreBiome::Jungle,
        CoreBiome::Savanna,
        CoreBiome::SnowyPlains,
    ] {
        let mut biome_chunks = find_chunks_for_biome(&params, biome, 8);
        assert!(
            !biome_chunks.is_empty(),
            "failed to locate any chunks for {biome:?}"
        );
        chunks.append(&mut biome_chunks);
    }

    let tracked = [
        ("oak_log", m.oak_log),
        ("oak_leaves", m.leaves),
        ("birch_log", v.birch_log),
        ("birch_leaves", v.birch_leaves),
        ("spruce_log", v.spruce_log),
        ("spruce_leaves", v.spruce_leaves),
        ("jungle_log", v.jungle_log),
        ("jungle_leaves", v.jungle_leaves),
        ("acacia_log", v.acacia_log),
        ("acacia_leaves", v.acacia_leaves),
        ("dandelion", v.dandelion),
        ("poppy", v.poppy),
        ("blue_orchid", v.blue_orchid),
        ("allium", v.allium),
        ("azure_bluet", v.azure_bluet),
        ("oxeye_daisy", v.oxeye_daisy),
        ("cornflower", v.cornflower),
        ("lily_of_the_valley", v.lily_of_the_valley),
        ("short_grass", m.short_grass),
        ("fern", v.fern),
        ("tall_grass_lower", v.tall_grass_lower),
        ("tall_grass_upper", v.tall_grass_upper),
        ("large_fern_lower", v.large_fern_lower),
        ("large_fern_upper", v.large_fern_upper),
        ("sugar_cane", v.sugar_cane),
        ("cactus", v.cactus),
        ("brown_mushroom", v.brown_mushroom),
        ("red_mushroom", v.red_mushroom),
        ("pumpkin", v.pumpkin),
        ("melon", v.melon),
    ];
    let mut counts = vec![0usize; tracked.len()];
    let mut forest_oak = 0usize;
    let mut forest_birch = 0usize;

    for &(cx, cz) in &chunks {
        params.generate_chunk(cx, cz, &mut dense);
        let base_x = cx << SECTION_SHIFT;
        let base_z = cz << SECTION_SHIFT;
        for lz in 0..SECTION_SIZE {
            let wz = base_z + lz;
            for lx in 0..SECTION_SIZE {
                let wx = base_x + lx;
                let h = params.height_at(wx, wz);
                let col_biome = params.overworld_core_biome_at_block_clamped(wx, h, wz);
                let y_lo = (h - 2).max(WORLD_MIN_Y + 1);
                let y_hi = (h + 16).min(WORLD_MAX_Y - 1);
                for y in y_lo..=y_hi {
                    let b = dense[dense_index(lx, y, lz)];
                    if let Some(pos) = tracked.iter().position(|&(_, id)| id == b) {
                        counts[pos] += 1;
                    }
                    if col_biome == CoreBiome::Forest && y == h + 1 {
                        if b == m.oak_log {
                            forest_oak += 1;
                        } else if b == v.birch_log {
                            forest_birch += 1;
                        }
                    }
                    let below = dense[dense_index(lx, y - 1, lz)];
                    if b == SNOW_LAYER {
                        assert!(
                            below != m.short_grass && !v.is_snow_blocked_flora(below),
                            "snow spawned on non-solid flora/cactus {below} at ({wx},{y},{wz})"
                        );
                    }
                    if b == v.tall_grass_lower {
                        assert_eq!(
                            below, m.grass,
                            "tall grass lower not on grass at ({wx},{y},{wz})"
                        );
                        assert_eq!(
                            dense[dense_index(lx, y + 1, lz)],
                            v.tall_grass_upper,
                            "unpaired tall grass lower at ({wx},{y},{wz})"
                        );
                    } else if b == v.tall_grass_upper {
                        assert_eq!(
                            below, v.tall_grass_lower,
                            "unpaired tall grass upper at ({wx},{y},{wz})"
                        );
                    } else if b == v.large_fern_lower {
                        assert_eq!(
                            below, m.grass,
                            "large fern lower not on grass at ({wx},{y},{wz})"
                        );
                        assert_eq!(
                            dense[dense_index(lx, y + 1, lz)],
                            v.large_fern_upper,
                            "unpaired large fern lower at ({wx},{y},{wz})"
                        );
                    } else if b == v.large_fern_upper {
                        assert_eq!(
                            below, v.large_fern_lower,
                            "unpaired large fern upper at ({wx},{y},{wz})"
                        );
                    } else if b == v.sugar_cane && below != v.sugar_cane {
                        assert!(
                            below == m.grass || below == m.dirt || below == m.sand,
                            "sugar cane base on invalid support {below} at ({wx},{y},{wz})"
                        );
                        let adj_water = CARDINAL_OFFSETS.iter().any(|&(dx, dz)| {
                            params.base_block_at(wx + dx, y - 1, wz + dz) == m.water
                        });
                        assert!(
                            adj_water,
                            "sugar cane at ({wx},{y},{wz}) lacks adjacent water at support level"
                        );
                    } else if b == v.cactus {
                        if below != v.cactus {
                            assert_eq!(below, m.sand, "cactus base not on sand at ({wx},{y},{wz})");
                        }
                        for (dx, dz) in CARDINAL_OFFSETS {
                            let neighbor = params.base_block_at(wx + dx, y, wz + dz);
                            assert_eq!(
                                neighbor,
                                m.air,
                                "cactus at ({wx},{y},{wz}) has non-air horizontal neighbor {neighbor} at ({},{y},{})",
                                wx + dx,
                                wz + dz
                            );
                        }
                    }
                }
            }
        }
    }

    for ((name, _), count) in tracked.iter().zip(&counts) {
        assert!(
            *count > 0,
            "expected natural Overworld generation of {name}, got 0"
        );
    }
    assert!(
        forest_oak > 0 && forest_birch > 0,
        "Forest biome must mix Oak ({forest_oak}) and Birch ({forest_birch}) trees"
    );
}

#[test]
fn generate_chunk_matches_base_block_at_across_diverse_overworld_biomes() {
    let params = overworld_params(42);
    let mut dense = vec![0u16; CHUNK_VOLUME];
    let mut sample_chunks = Vec::new();
    for biome in [
        CoreBiome::Plains,
        CoreBiome::Forest,
        CoreBiome::BirchForest,
        CoreBiome::Taiga,
        CoreBiome::Desert,
        CoreBiome::Swamp,
        CoreBiome::Beach,
        CoreBiome::Mountains,
        CoreBiome::Jungle,
        CoreBiome::Savanna,
        CoreBiome::SnowyPlains,
    ] {
        sample_chunks.extend(find_chunks_for_biome(&params, biome, 1));
    }

    for (cx, cz) in sample_chunks {
        params.generate_chunk(cx, cz, &mut dense);
        let base_x = cx << SECTION_SHIFT;
        let base_z = cz << SECTION_SHIFT;
        for lz in 0..SECTION_SIZE {
            let wz = base_z + lz;
            for lx in 0..SECTION_SIZE {
                let wx = base_x + lx;
                let h = params.height_at(wx, wz);
                for y in (h - 3).max(WORLD_MIN_Y)..=(h + 15).min(WORLD_MAX_Y - 1) {
                    assert_eq!(
                        dense[dense_index(lx, y, lz)],
                        params.base_block_at(wx, y, wz),
                        "chunk vs base_block_at mismatch at ({wx},{y},{wz}) chunk=({cx},{cz})"
                    );
                }
            }
        }
    }
}

#[test]
fn snow_at_surface_rejects_non_solid_flora_and_cactus() {
    let params = overworld_params(42);
    let v = TEST_VEGETATION;
    let m = params.materials;
    let snowy_chunk = find_chunks_for_biome(&params, CoreBiome::SnowyPlains, 1)[0];
    let wx = (snowy_chunk.0 << SECTION_SHIFT) + 8;
    let wz = (snowy_chunk.1 << SECTION_SHIFT) + 8;
    let top = params.height_at(wx, wz).max(70);

    assert!(params.snow_at_surface(wx, top, wz, m.grass));
    for blocked in [
        m.short_grass,
        v.dandelion,
        v.poppy,
        v.blue_orchid,
        v.allium,
        v.azure_bluet,
        v.oxeye_daisy,
        v.cornflower,
        v.lily_of_the_valley,
        v.fern,
        v.tall_grass_lower,
        v.tall_grass_upper,
        v.large_fern_lower,
        v.large_fern_upper,
        v.sugar_cane,
        v.cactus,
        v.brown_mushroom,
        v.red_mushroom,
    ] {
        assert!(
            !params.snow_at_surface(wx, top, wz, blocked),
            "snow_at_surface must reject flora/cactus material {blocked}"
        );
    }
}
