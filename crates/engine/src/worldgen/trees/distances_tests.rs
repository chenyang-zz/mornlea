use std::collections::{HashMap, VecDeque};

use super::*;
use crate::native::contracts::KernelError;
use crate::native::contracts::world::{
    LeafDistancePalette, Materials as ContractMaterials, OverworldBiomes, OverworldUnderground,
    OverworldVegetation, WorldgenParams as ContractWorldgenParams,
};
use crate::worldgen::biomes::CoreBiome;
use crate::worldgen::trees::{OakTree, TreeWood};
use crate::worldgen::{
    CHUNK_VOLUME, SECTION_SHIFT, SECTION_SIZE, WORLD_MAX_Y, WORLD_MIN_Y, dense_index,
};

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

fn test_materials() -> ContractMaterials {
    ContractMaterials {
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

fn test_palette() -> LeafDistancePalette {
    LeafDistancePalette {
        oak: [12, 200, 201, 202, 203, 204, 205],
        birch: [114, 210, 211, 212, 213, 214, 215],
        spruce: [115, 220, 221, 222, 223, 224, 225],
        jungle: [116, 230, 231, 232, 233, 234, 235],
        acacia: [117, 240, 241, 242, 243, 244, 245],
    }
}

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

fn overworld_contract_params(seed: i64) -> ContractWorldgenParams {
    ContractWorldgenParams::try_new(seed, test_materials(), shuffled_perm(seed))
        .unwrap()
        .with_overworld(
            SNOW_LAYER,
            LAVA,
            TEST_UNDERGROUND,
            TEST_BIOMES,
            TEST_VEGETATION,
        )
        .unwrap()
}

fn reference_bfs_distances(tree: &GeneratedTree, air: u16) -> HashMap<(i32, i32, i32), u8> {
    let mut blocks = HashMap::new();
    let mut dists = HashMap::new();
    let mut queue = VecDeque::new();

    for dy in 0..=tree.oak.height + 1 {
        for dz in -RADIUS..=RADIUS {
            for dx in -RADIUS..=RADIUS {
                let b = tree_block_at(
                    tree,
                    air,
                    tree.oak.root_x + dx,
                    tree.oak.root_y + dy,
                    tree.oak.root_z + dz,
                );
                if b == air {
                    continue;
                }
                blocks.insert((dx, dy, dz), b);
                if b == tree.wood.log {
                    dists.insert((dx, dy, dz), 0u8);
                    queue.push_back((dx, dy, dz));
                }
            }
        }
    }

    while let Some((x, y, z)) = queue.pop_front() {
        let d = dists[&(x, y, z)];
        if d >= 6 {
            continue;
        }
        for (nx, ny, nz) in [
            (x - 1, y, z),
            (x + 1, y, z),
            (x, y - 1, z),
            (x, y + 1, z),
            (x, y, z - 1),
            (x, y, z + 1),
        ] {
            if blocks.get(&(nx, ny, nz)) == Some(&tree.wood.leaves)
                && !dists.contains_key(&(nx, ny, nz))
            {
                dists.insert((nx, ny, nz), d + 1);
                queue.push_back((nx, ny, nz));
            }
        }
    }

    let mut leaf_dists = HashMap::new();
    for (&pos, &b) in &blocks {
        if b == tree.wood.leaves {
            leaf_dists.insert(pos, *dists.get(&pos).unwrap_or(&7));
        }
    }
    leaf_dists
}

#[test]
fn all_tree_archetypes_compute_exact_manhattan_distances_in_one_to_six() {
    let wood = TreeWood {
        log: 11,
        leaves: 12,
    };
    let cases = [
        ("oak_std", TreeArchetype::Oak, 0, 6, false, false, 0, [0, 0]),
        (
            "oak_fluffy",
            TreeArchetype::Oak,
            0,
            7,
            true,
            false,
            0,
            [0, 0],
        ),
        (
            "oak_rare",
            TreeArchetype::Oak,
            0,
            12,
            false,
            true,
            2,
            [0, 3],
        ),
        ("birch", TreeArchetype::Birch, 0, 8, false, false, 0, [0, 0]),
        (
            "conifer",
            TreeArchetype::Conifer,
            0,
            10,
            false,
            false,
            0,
            [0, 0],
        ),
        (
            "swamp_oak_even",
            TreeArchetype::SwampOak,
            0,
            7,
            false,
            false,
            0,
            [0, 0],
        ),
        (
            "swamp_oak_odd",
            TreeArchetype::SwampOak,
            1,
            7,
            false,
            false,
            0,
            [0, 0],
        ),
        (
            "jungle_std",
            TreeArchetype::Jungle,
            0,
            8,
            false,
            false,
            0,
            [0, 0],
        ),
        (
            "jungle_tall",
            TreeArchetype::Jungle,
            0,
            11,
            true,
            false,
            0,
            [0, 0],
        ),
        (
            "acacia_single",
            TreeArchetype::Acacia,
            0,
            5,
            false,
            false,
            0,
            [1, 2],
        ),
        (
            "acacia_fork",
            TreeArchetype::Acacia,
            0,
            6,
            false,
            false,
            1,
            [0, 2],
        ),
    ];

    let mut swamp_max = 0u8;
    for (label, archetype, root_z, height, fluffy, rare, branch_count, branch_dir) in cases {
        let tree = GeneratedTree {
            archetype,
            wood,
            oak: OakTree {
                root_x: 0,
                root_y: 70,
                root_z,
                height,
                fluffy,
                rare,
                branch_count,
                branch_dir,
            },
        };
        let grid = LeafDistanceGrid::from_tree(&tree, 0);
        let expected = reference_bfs_distances(&tree, 0);
        assert!(!expected.is_empty(), "{label}: tree produced no leaves");

        let mut max_dist = 0u8;
        let mut saw_dist_one = false;
        for dy in 0..=height + 1 {
            for dz in -RADIUS..=RADIUS {
                for dx in -RADIUS..=RADIUS {
                    let b = tree_block_at(&tree, 0, dx, 70 + dy, root_z + dz);
                    let cell = grid.cell(dx, dy, dz);
                    if b == 0 {
                        assert_eq!(cell, CELL_AIR, "{label} air mismatch ({dx},{dy},{dz})");
                    } else if b == wood.log {
                        assert_eq!(cell, CELL_LOG, "{label} log mismatch ({dx},{dy},{dz})");
                    } else {
                        let ref_d = expected[&(dx, dy, dz)];
                        assert_eq!(
                            cell, ref_d,
                            "{label} leaf distance mismatch ({dx},{dy},{dz})"
                        );
                        assert!(
                            (1..=6).contains(&cell),
                            "{label} leaf at ({dx},{dy},{dz}) had self-decaying distance {cell}"
                        );
                        saw_dist_one |= cell == 1;
                        max_dist = max_dist.max(cell);
                    }
                }
            }
        }
        assert!(saw_dist_one, "{label} must have distance-1 leaves");
        assert!(
            max_dist >= 2,
            "{label} must have outer canopy leaves with distance >= 2, got max={max_dist}"
        );
        if archetype == TreeArchetype::SwampOak {
            swamp_max = swamp_max.max(max_dist);
        }
    }
    assert_eq!(
        swamp_max, 6,
        "swamp oak hanging leaves must reach distance 6"
    );
}

#[test]
fn with_leaf_distances_validates_preset_bases_duplicates_and_collisions() {
    let base = ContractWorldgenParams::try_new(42, test_materials(), shuffled_perm(42)).unwrap();
    let palette = test_palette();

    assert_eq!(
        base.clone().with_leaf_distances(palette),
        Err(KernelError::InvalidInput)
    );
    assert_eq!(
        base.clone().with_depths(0).with_leaf_distances(palette),
        Err(KernelError::InvalidInput)
    );
    assert_eq!(
        base.clone().with_flat(0).with_leaf_distances(palette),
        Err(KernelError::InvalidInput)
    );

    let overworld = overworld_contract_params(42);
    assert!(overworld.clone().with_leaf_distances(palette).is_ok());

    for bad_base in [
        LeafDistancePalette {
            oak: [999, 200, 201, 202, 203, 204, 205],
            ..palette
        },
        LeafDistancePalette {
            birch: [999, 210, 211, 212, 213, 214, 215],
            ..palette
        },
        LeafDistancePalette {
            spruce: [999, 220, 221, 222, 223, 224, 225],
            ..palette
        },
        LeafDistancePalette {
            jungle: [999, 230, 231, 232, 233, 234, 235],
            ..palette
        },
        LeafDistancePalette {
            acacia: [999, 240, 241, 242, 243, 244, 245],
            ..palette
        },
    ] {
        assert_eq!(
            overworld.clone().with_leaf_distances(bad_base),
            Err(KernelError::InvalidInput)
        );
    }

    let mut dup_within = palette;
    dup_within.birch[3] = dup_within.oak[2];
    assert_eq!(
        overworld.clone().with_leaf_distances(dup_within),
        Err(KernelError::InvalidInput)
    );

    for colliding_id in [
        test_materials().air,
        test_materials().leaves,
        SNOW_LAYER,
        LAVA,
        TEST_UNDERGROUND.deepslate,
        TEST_VEGETATION.birch_leaves,
        TEST_VEGETATION.melon,
    ] {
        let mut collided = palette;
        collided.acacia[5] = colliding_id;
        assert_eq!(
            overworld.clone().with_leaf_distances(collided),
            Err(KernelError::InvalidInput),
            "collision with {colliding_id} must be rejected"
        );
    }
}

#[test]
fn leaf_distances_chunk_matches_pointwise_base_block_across_chunk_boundaries() {
    let palette = test_palette();
    let params = overworld_contract_params(42)
        .with_leaf_distances(palette)
        .unwrap()
        .as_legacy();

    let target_biomes = [
        CoreBiome::Forest,
        CoreBiome::BirchForest,
        CoreBiome::Taiga,
        CoreBiome::Swamp,
        CoreBiome::Jungle,
        CoreBiome::Savanna,
    ];
    let mut chunks = Vec::new();
    for biome in target_biomes {
        'scan: for cz in (-90..=90).step_by(3) {
            for cx in (-90..=90).step_by(3) {
                let wx = (cx << SECTION_SHIFT) + 8;
                let wz = (cz << SECTION_SHIFT) + 8;
                let h = params.height_at(wx, wz);
                if params.overworld_core_biome_at_block_clamped(wx, h, wz) == biome {
                    chunks.push((cx, cz));
                    chunks.push((cx + 1, cz));
                    break 'scan;
                }
            }
        }
    }

    let species_tables = [
        ("oak", &palette.oak),
        ("birch", &palette.birch),
        ("spruce", &palette.spruce),
        ("jungle", &palette.jungle),
        ("acacia", &palette.acacia),
    ];
    let mut dist_one_counts = [0usize; 5];
    let mut outer_counts = [0usize; 5];
    let mut boundary_outer_leaves = 0usize;
    let mut dense = vec![0u16; CHUNK_VOLUME];

    for (cx, cz) in chunks {
        params.generate_chunk(cx, cz, &mut dense);
        let base_x = cx << SECTION_SHIFT;
        let base_z = cz << SECTION_SHIFT;
        for lz in 0..SECTION_SIZE {
            let wz = base_z + lz;
            for lx in 0..SECTION_SIZE {
                let wx = base_x + lx;
                let h = params.height_at(wx, wz);
                for y in (h - 2).max(WORLD_MIN_Y)..=(h + 15).min(WORLD_MAX_Y - 1) {
                    let block = dense[dense_index(lx, y, lz)];
                    assert_eq!(
                        block,
                        params.base_block_at(wx, y, wz),
                        "chunk vs base_block_at mismatch at ({wx},{y},{wz}) chunk=({cx},{cz})"
                    );
                    for (si, (name, ids)) in species_tables.iter().enumerate() {
                        assert_ne!(
                            block, ids[6],
                            "{name} generated self-decaying distance-7 leaf at ({wx},{y},{wz})"
                        );
                        if block == ids[0] {
                            dist_one_counts[si] += 1;
                        } else if ids[1..6].contains(&block) {
                            outer_counts[si] += 1;
                            if lx == 0
                                || lx == SECTION_SIZE - 1
                                || lz == 0
                                || lz == SECTION_SIZE - 1
                            {
                                boundary_outer_leaves += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    for (si, (name, _)) in species_tables.iter().enumerate() {
        assert!(dist_one_counts[si] > 0, "{name} missing distance-1 leaves");
        assert!(outer_counts[si] > 0, "{name} missing distance >= 2 leaves");
    }
    assert!(
        boundary_outer_leaves > 0,
        "expected outer canopy leaves spanning chunk boundaries"
    );
}
