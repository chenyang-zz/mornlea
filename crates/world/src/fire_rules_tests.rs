use super::*;
use domain::ALL_BIOMES;
use domain::blocks::{
    AIR, BED_FOOT_SOUTH, BLOCK_ID_MAX, BOOKSHELF, CAMPFIRE, CHEST, COAL_BLOCK, COMPOSTER,
    DOOR_LOWER_SOUTH_CLOSED, DyeColor, FIRE, NETHERRACK, OAK_FENCE, OAK_FENCE_GATE, OAK_PLANKS,
    OAK_SLAB, OAK_STAIRS, OAK_TRAPDOOR, OBSIDIAN, SHORT_GRASS, SOUL_SOIL, STONE, SlabType, TNT,
    WHITE_CARPET, WORKBENCH, WoodSpecies,
};

#[test]
fn flammability_table_covers_all_registered_blocks_and_waterlogged_exclusions() {
    for id in 0..=BLOCK_ID_MAX {
        let actual = flammability(id);
        let expected = match state_of(id) {
            None => Flammability::NONE,
            Some(state) if state.is_waterlogged() => Flammability::NONE,
            Some(state) => match state.block() {
                b if b.is_planks() => Flammability {
                    ignite_odds: 5,
                    burn_odds: 20,
                },
                BlockId::OakSlab
                | BlockId::OakStairs
                | BlockId::OakFence
                | BlockId::OakFenceGate
                | BlockId::Composter => Flammability {
                    ignite_odds: 5,
                    burn_odds: 20,
                },
                b if b.is_log() => Flammability {
                    ignite_odds: 5,
                    burn_odds: 5,
                },
                BlockId::CoalBlock => Flammability {
                    ignite_odds: 5,
                    burn_odds: 5,
                },
                b if b.is_leaves() || b.is_wool() => Flammability {
                    ignite_odds: 30,
                    burn_odds: 60,
                },
                BlockId::Bookshelf => Flammability {
                    ignite_odds: 30,
                    burn_odds: 20,
                },
                BlockId::WhiteCarpet => Flammability {
                    ignite_odds: 60,
                    burn_odds: 20,
                },
                b if b.is_flower() => Flammability {
                    ignite_odds: 60,
                    burn_odds: 100,
                },
                BlockId::ShortGrass | BlockId::Fern | BlockId::TallGrass | BlockId::LargeFern => {
                    Flammability {
                        ignite_odds: 60,
                        burn_odds: 100,
                    }
                }
                BlockId::Tnt => Flammability {
                    ignite_odds: 15,
                    burn_odds: 100,
                },
                _ => Flammability::NONE,
            },
        };
        assert_eq!(actual, expected, "flammability mismatch for block {id}");
        assert_eq!(
            actual.is_flammable(),
            expected.ignite_odds > 0,
            "block {id}"
        );
    }

    for species in WoodSpecies::ALL {
        assert_eq!(
            flammability(species.planks_block().default_state_id()),
            Flammability {
                ignite_odds: 5,
                burn_odds: 20,
            }
        );
        assert_eq!(
            flammability(species.log_block().default_state_id()),
            Flammability {
                ignite_odds: 5,
                burn_odds: 5,
            }
        );
        let dry_leaves = species.leaves_block().default_state();
        assert_eq!(
            flammability(dry_leaves.id()),
            Flammability {
                ignite_odds: 30,
                burn_odds: 60,
            }
        );
        let wet_leaves = dry_leaves.with_waterlogged(true).unwrap().id();
        assert_eq!(flammability(wet_leaves), Flammability::NONE);
    }

    for color in DyeColor::ALL {
        assert_eq!(
            flammability(color.wool_block().default_state_id()),
            Flammability {
                ignite_odds: 30,
                burn_odds: 60,
            }
        );
        assert_eq!(
            flammability(color.bed_block().default_state_id()),
            Flammability::NONE
        );
    }

    assert_eq!(
        flammability(OAK_SLAB),
        Flammability {
            ignite_odds: 5,
            burn_odds: 20,
        }
    );
    assert_eq!(
        flammability(OAK_STAIRS),
        Flammability {
            ignite_odds: 5,
            burn_odds: 20,
        }
    );
    assert_eq!(
        flammability(OAK_FENCE),
        Flammability {
            ignite_odds: 5,
            burn_odds: 20,
        }
    );
    assert_eq!(
        flammability(OAK_FENCE_GATE),
        Flammability {
            ignite_odds: 5,
            burn_odds: 20,
        }
    );
    assert_eq!(
        flammability(COMPOSTER),
        Flammability {
            ignite_odds: 5,
            burn_odds: 20,
        }
    );
    assert_eq!(
        flammability(COAL_BLOCK),
        Flammability {
            ignite_odds: 5,
            burn_odds: 5,
        }
    );
    assert_eq!(
        flammability(BOOKSHELF),
        Flammability {
            ignite_odds: 30,
            burn_odds: 20,
        }
    );
    assert_eq!(
        flammability(WHITE_CARPET),
        Flammability {
            ignite_odds: 60,
            burn_odds: 20,
        }
    );
    assert_eq!(
        flammability(SHORT_GRASS),
        Flammability {
            ignite_odds: 60,
            burn_odds: 100,
        }
    );
    assert_eq!(
        flammability(TNT),
        Flammability {
            ignite_odds: 15,
            burn_odds: 100,
        }
    );

    let wl_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wl_stairs = BlockId::OakStairs
        .default_state()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wl_fence = BlockId::OakFence
        .default_state()
        .with_waterlogged(true)
        .unwrap()
        .id();
    for non_flammable in [
        wl_slab,
        wl_stairs,
        wl_fence,
        NETHERRACK,
        SOUL_SOIL,
        STONE,
        OBSIDIAN,
        FIRE,
        SOUL_FIRE,
        CAMPFIRE,
        CHEST,
        WORKBENCH,
        DOOR_LOWER_SOUTH_CLOSED,
        OAK_TRAPDOOR,
        BED_FOOT_SOUTH,
        BLOCK_ID_MAX,
    ] {
        assert_eq!(
            flammability(non_flammable),
            Flammability::NONE,
            "non-flammable block {non_flammable}"
        );
    }
}

#[test]
fn soul_fire_infiniburn_and_resolution_rules_match_horizon() {
    for id in 0..=BLOCK_ID_MAX {
        let is_soul = block_id(id) == Some(BlockId::SoulSoil);
        assert_eq!(is_soul_fire_base(id), is_soul, "soul base {id}");
        assert_eq!(supports_soul_fire(id), is_soul, "supports soul fire {id}");

        let is_netherrack = block_id(id) == Some(BlockId::Netherrack);
        assert_eq!(
            is_infiniburn_base(Dimension::OVERWORLD, id),
            is_netherrack,
            "overworld infiniburn {id}"
        );
        assert_eq!(
            is_infiniburn_base(Dimension::DEPTHS, id),
            is_netherrack,
            "depths infiniburn {id}"
        );
    }

    let wl_fence = BlockId::OakFence
        .default_state()
        .with_waterlogged(true)
        .unwrap()
        .id();

    assert!(!has_flammable_neighbor([AIR; 6]));
    assert!(!has_flammable_neighbor([STONE; 6]));
    assert!(!has_flammable_neighbor([
        CHEST, WORKBENCH, AIR, AIR, AIR, AIR
    ]));
    assert!(!has_flammable_neighbor([wl_fence, AIR, AIR, AIR, AIR, AIR]));
    assert!(has_flammable_neighbor([
        AIR, AIR, OAK_PLANKS, AIR, AIR, AIR
    ]));

    assert!(supports_fire(STONE, [AIR; 6]));
    assert!(supports_fire(NETHERRACK, [AIR; 6]));
    assert!(supports_fire(SOUL_SOIL, [AIR; 6]));
    assert!(supports_fire(AIR, [AIR, AIR, OAK_PLANKS, AIR, AIR, AIR]));
    assert!(!supports_fire(AIR, [AIR; 6]));
    assert!(!supports_fire(AIR, [STONE; 6]));
    assert!(!supports_fire(AIR, [wl_fence, AIR, AIR, AIR, AIR, AIR]));

    assert_eq!(resolve_fire_block(SOUL_SOIL, [AIR; 6]), Some(SOUL_FIRE));
    assert_eq!(
        resolve_fire_block_with_age(SOUL_SOIL, [AIR; 6], 15),
        Some(SOUL_FIRE)
    );
    assert_eq!(resolve_fire_block(STONE, [AIR; 6]), Some(FIRE));
    assert_eq!(
        resolve_fire_block_with_age(STONE, [AIR; 6], 7),
        BlockState::fire(7).map(BlockState::id)
    );
    assert_eq!(resolve_fire_block_with_age(STONE, [AIR; 6], 16), None);
    assert_eq!(
        resolve_fire_block_with_age(AIR, [AIR, AIR, OAK_PLANKS, AIR, AIR, AIR], 12),
        BlockState::fire(12).map(BlockState::id)
    );
    assert_eq!(resolve_fire_block(AIR, [AIR; 6]), None);
    assert_eq!(resolve_fire_block_with_age(AIR, [STONE; 6], 0), None);
}

#[test]
fn increased_burnout_biomes_are_swamp_and_jungle_only() {
    for biome in ALL_BIOMES {
        let expected = matches!(biome, BiomeId::SWAMP | BiomeId::JUNGLE);
        assert_eq!(
            is_increased_fire_burnout_biome(biome),
            expected,
            "burnout biome {biome:?}"
        );
    }
}
