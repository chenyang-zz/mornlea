use super::*;
use crate::native::contracts::world::{OverworldBiomes, OverworldUnderground, OverworldVegetation};
use crate::worldgen::{CHUNK_VOLUME, Materials, SECTION_SIZE, dense_index};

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

#[test]
fn all_twelve_overworld_biomes_occur_naturally_and_contiguously() {
    for seed in [42i64, 12345i64] {
        let params = overworld_params(seed);
        let mut counts = [0usize; 12];
        let mut same_neighbor = [0usize; 12];
        let mut vertical_transitions = 0usize;

        const GRID: i32 = 64;
        const STEP_Q: i32 = 16;
        for gz in 0..GRID {
            for gx in 0..GRID {
                let qx = (gx - GRID / 2) * STEP_Q;
                let qz = (gz - GRID / 2) * STEP_Q;
                let surface_y = params.height_at(qx * 4, qz * 4);
                let qy = surface_y >> 2;
                let b = params.overworld_core_biome_at_quart(qx, qy, qz);
                let high = params.overworld_core_biome_at_quart(qx, 25, qz);
                if b != high && high == CoreBiome::Mountains {
                    vertical_transitions += 1;
                }
                counts[b as usize] += 1;
                let east = params.overworld_core_biome_at_quart(qx + 1, qy, qz);
                let south = params.overworld_core_biome_at_quart(qx, qy, qz + 1);
                if east == b || south == b {
                    same_neighbor[b as usize] += 1;
                }
            }
        }
        for biome in CoreBiome::ALL {
            let idx = biome as usize;
            assert!(
                counts[idx] >= 5,
                "seed {seed}: biome {biome:?} too rare ({})",
                counts[idx]
            );
            assert!(
                same_neighbor[idx] * 2 >= counts[idx],
                "seed {seed}: biome {biome:?} not contiguous ({}/{})",
                same_neighbor[idx],
                counts[idx]
            );
        }
        assert!(
            vertical_transitions > 0,
            "seed {seed}: expected vertical 3D transitions to Mountains"
        );
    }
}

#[test]
fn chunk_biomes_match_pointwise_biome_at_block_across_negative_and_3d_chunks() {
    let params = overworld_params(42);
    let mut blocks = vec![0u16; CHUNK_VOLUME];
    let mut biomes = vec![0u8; CHUNK_BIOME_VOLUME];

    for (cx, cz) in [(-1, -1), (0, 0), (-16, 16), (12, -9)] {
        params.generate_chunk_with_biomes(cx, cz, &mut blocks, &mut biomes);
        let base_x = cx.wrapping_shl(SECTION_SHIFT);
        let base_z = cz.wrapping_shl(SECTION_SHIFT);
        for y in WORLD_MIN_Y..WORLD_MAX_Y {
            let y_off = (y - WORLD_MIN_Y) as usize;
            let section = y_off >> 4;
            let local_qy = (y_off & 15) >> 2;
            for lz in 0..SECTION_SIZE {
                let wz = base_z.wrapping_add(lz);
                let local_qz = (lz >> 2) as usize;
                for lx in 0..SECTION_SIZE {
                    let wx = base_x.wrapping_add(lx);
                    let local_qx = (lx >> 2) as usize;
                    let idx = section * BIOMES_PER_SECTION
                        + quart_cell_index(local_qx, local_qy, local_qz);
                    assert_eq!(
                        biomes[idx],
                        params.biome_at_block_clamped(wx, y, wz),
                        "biome mismatch at ({wx},{y},{wz}) chunk=({cx},{cz})"
                    );
                }
            }
        }
        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                let wx = base_x.wrapping_add(lx);
                let wz = base_z.wrapping_add(lz);
                let h = params.height_at(wx, wz);
                for y in (h - 6).max(WORLD_MIN_Y)..=(h + 14).min(WORLD_MAX_Y - 1) {
                    assert_eq!(
                        blocks[dense_index(lx, y, lz)],
                        params.base_block_at(wx, y, wz),
                        "block mismatch at ({wx},{y},{wz})"
                    );
                }
            }
        }
    }
}

#[test]
fn tree_archetypes_have_distinct_geometries_within_crown_radius() {
    use crate::worldgen::trees::{GeneratedTree, OakTree, TreeWood, tree_block_at};
    use crate::worldgen::vegetation::OVERWORLD_CROWN_RADIUS;

    let params = overworld_params(42);
    let m = params.materials;
    let shapes = [
        (TreeArchetype::Oak, 6, 0u8, [0u8, 0u8]),
        (TreeArchetype::Birch, 7, 0, [0, 0]),
        (TreeArchetype::Conifer, 9, 0, [0, 0]),
        (TreeArchetype::SwampOak, 6, 0, [0, 0]),
        (TreeArchetype::Jungle, 10, 0, [0, 0]),
        (TreeArchetype::Acacia, 6, 1, [0, 1]),
    ];
    let mut footprints = Vec::new();
    for (archetype, height, branch_count, branch_dir) in shapes {
        let wood = TreeWood {
            log: m.oak_log,
            leaves: m.leaves,
        };
        let tree = GeneratedTree {
            archetype,
            wood,
            oak: OakTree {
                root_x: 0,
                root_y: 70,
                root_z: 0,
                height,
                fluffy: false,
                rare: false,
                branch_count,
                branch_dir,
            },
        };
        let mut cells = Vec::new();
        for y in 68..=70 + height + 3 {
            for dz in -5..=5 {
                for dx in -5..=5 {
                    let b = tree_block_at(&tree, m.air, dx, y, dz);
                    if b != m.air {
                        assert!(
                            dx.abs() <= OVERWORLD_CROWN_RADIUS
                                && dz.abs() <= OVERWORLD_CROWN_RADIUS,
                            "{archetype:?} exceeded OVERWORLD_CROWN_RADIUS at ({dx},{y},{dz})"
                        );
                        assert!(
                            (70..=70 + height + 1).contains(&y),
                            "{archetype:?} exceeded vertical bounds at y={y}"
                        );
                        cells.push((dx, y - 70, dz, b));
                    }
                }
            }
        }
        assert!(cells.iter().any(|&(_, _, _, b)| b == wood.log));
        assert!(cells.iter().any(|&(_, _, _, b)| b == wood.leaves));
        footprints.push(cells);
    }
    for i in 0..footprints.len() {
        for j in (i + 1)..footprints.len() {
            assert_ne!(
                footprints[i], footprints[j],
                "archetypes {i} and {j} must differ"
            );
        }
    }
}

#[test]
fn desert_columns_place_four_blocks_of_sandstone_below_sand_crust() {
    let params = overworld_params(42);
    let m = params.materials;
    let mut found_desert = false;
    'search: for gx in -32..=32 {
        for gz in -32..=32 {
            let x = gx * 64;
            let z = gz * 64;
            let mut column = params.column_at(x, z);
            if column.biome != CoreBiome::Desert {
                continue;
            }
            let h = column.height;
            for depth in 0..4 {
                assert_eq!(
                    column.block_at(h - depth),
                    m.sand,
                    "sand crust depth {depth}"
                );
            }
            for depth in 4..8 {
                assert_eq!(
                    column.block_at(h - depth),
                    TEST_UNDERGROUND.sandstone,
                    "sandstone subsurface depth {depth}"
                );
            }
            assert_ne!(
                column.block_at(h - 8),
                TEST_UNDERGROUND.sandstone,
                "rock resumes below sandstone layer"
            );
            found_desert = true;
            break 'search;
        }
    }
    assert!(
        found_desert,
        "expected at least one desert column in search grid"
    );
}
