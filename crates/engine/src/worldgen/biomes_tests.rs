use super::*;
use crate::native::contracts::world::{OverworldBiomes, OverworldUnderground};
use crate::worldgen::{CHUNK_VOLUME, Materials, SECTION_SIZE, dense_index};

const SNOW_LAYER: u16 = 85;
const LAVA: u16 = 90;
const TEST_UNDERGROUND: OverworldUnderground = OverworldUnderground {
    deepslate: 91,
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
        },
        materials,
        perm: shuffled_perm(seed),
    }
}

#[test]
fn all_ten_overworld_biomes_occur_naturally_and_contiguously() {
    for seed in [42i64, 12345i64] {
        let params = overworld_params(seed);
        let mut counts = [0usize; 10];
        let mut same_neighbor = [0usize; 10];
        let mut vertical_transitions = 0usize;

        // Sample a 64x64 grid at 64-block spacing (4096x4096 blocks) covering macro climate bands.
        const GRID: i32 = 64;
        const STEP_Q: i32 = 16; // 64 blocks = 16 quarts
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
                        params.biome_at_block(wx, y, wz),
                        "biome mismatch at ({wx},{y},{wz}) chunk=({cx},{cz})"
                    );
                }
            }
        }
        // Also verify block parity on surface band of every sampled chunk.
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
    use crate::worldgen::trees::{GeneratedTree, OakTree, tree_block_at};
    use crate::worldgen::vegetation::CROWN_RADIUS;

    let params = overworld_params(42);
    let m = params.materials;
    let shapes = [
        (TreeArchetype::Oak, 6),
        (TreeArchetype::Birch, 7),
        (TreeArchetype::Conifer, 9),
        (TreeArchetype::SwampOak, 6),
    ];
    let mut footprints = Vec::new();
    for (archetype, height) in shapes {
        let tree = GeneratedTree {
            archetype,
            oak: OakTree {
                root_x: 0,
                root_y: 70,
                root_z: 0,
                height,
                fluffy: false,
                rare: false,
                branch_count: 0,
                branch_dir: [0, 0],
            },
        };
        let mut cells = Vec::new();
        for y in 68..=70 + height + 3 {
            for dz in -5..=5 {
                for dx in -5..=5 {
                    let b = tree_block_at(&tree, &m, dx, y, dz);
                    if b != m.air {
                        assert!(
                            dx.abs() <= CROWN_RADIUS && dz.abs() <= CROWN_RADIUS,
                            "{archetype:?} exceeded CROWN_RADIUS at ({dx},{y},{dz})"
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
        assert!(cells.iter().any(|&(_, _, _, b)| b == m.oak_log));
        assert!(cells.iter().any(|&(_, _, _, b)| b == m.leaves));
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
