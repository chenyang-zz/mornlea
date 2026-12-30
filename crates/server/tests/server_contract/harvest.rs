use domain::blocks::WoodSpecies;
use domain::items::{ITEM_APPLE, ITEM_STICK};
use domain::{BlockPos, CompanionId, Dimension, FiniteVec3};
use server::{contracts::*, rules::harvest};
use storage::ItemStack;

#[test]
fn crop_known_answers_match_frozen_go_sampler() {
    for (seed, tick, dim, pos, wheat, seeds, potato, carrot) in [
        (
            8_675_309,
            1u64 << 40,
            0,
            BlockPos::new(300, -64, -300),
            1,
            3,
            1,
            4,
        ),
        (-1, 0, 255, BlockPos::new(-1, 320, 1), 2, 1, 3, 2),
        (24_680, 13_579, 3, BlockPos::new(4096, -4096, 0), 1, 1, 3, 1),
    ] {
        assert_eq!(harvest::wheat(seed, tick, dim, pos), (wheat, seeds));
        assert_eq!(harvest::potato(seed, tick, dim, pos), potato);
        assert_eq!(harvest::carrot(seed, tick, dim, pos), carrot);
        assert!(!harvest::poison_potato(seed, tick, dim, pos));
    }
    assert!(harvest::poison_potato(11, 22, 3, BlockPos::new(1, 64, -1)));
}

#[test]
fn short_grass_known_answers_omit_tick() {
    for (seed, dim, pos, want) in [
        (0, 0, BlockPos::new(0, 1, 5), false),
        (-42, 7, BlockPos::new(-100, 64, 32000), false),
        (8_675_309, 0, BlockPos::new(300, -64, -300), false),
        (5, 9, BlockPos::new(-2, -3, -4), false),
        (11, 3, BlockPos::new(1, 64, -1), true),
    ] {
        assert_eq!(harvest::short_grass(seed, dim, pos), want);
    }
}

#[test]
fn leaves_loot_table_matches_species_odds_and_position_stability() {
    assert_eq!(
        harvest::leaf_loot_spec(WoodSpecies::Oak),
        harvest::LeafLootSpec {
            sapling_odds: 20,
            stick_odds: 50,
            apple_odds: Some(200),
        }
    );
    for species in [WoodSpecies::Birch, WoodSpecies::Spruce, WoodSpecies::Acacia] {
        assert_eq!(
            harvest::leaf_loot_spec(species),
            harvest::LeafLootSpec {
                sapling_odds: 20,
                stick_odds: 50,
                apple_odds: None,
            }
        );
    }
    assert_eq!(
        harvest::leaf_loot_spec(WoodSpecies::Jungle),
        harvest::LeafLootSpec {
            sapling_odds: 40,
            stick_odds: 50,
            apple_odds: None,
        }
    );

    const SAMPLES: i32 = 20_000;
    let mut oak_saplings = 0usize;
    let mut jungle_saplings = 0usize;
    let mut stick_hits = 0usize;
    let mut stick_ones = 0usize;
    let mut stick_twos = 0usize;
    let mut oak_apples = 0usize;
    let mut two_stack = false;

    for i in 0..SAMPLES {
        let pos = BlockPos::new(i, 64 + (i & 15), -i * 2);
        let oak_sap = harvest::leaf_sapling(WoodSpecies::Oak, 42, 0, pos);
        assert_eq!(oak_sap, harvest::leaf_sapling(WoodSpecies::Oak, 42, 0, pos));
        oak_saplings += usize::from(oak_sap);
        jungle_saplings += usize::from(harvest::leaf_sapling(WoodSpecies::Jungle, 42, 0, pos));

        let sticks = harvest::leaf_sticks(42, 0, pos);
        assert!(sticks <= 2);
        if sticks > 0 {
            stick_hits += 1;
            if sticks == 1 {
                stick_ones += 1;
            } else {
                stick_twos += 1;
            }
        }

        let apple = harvest::leaf_apple(WoodSpecies::Oak, 42, 0, pos);
        oak_apples += usize::from(apple);
        for non_oak in [
            WoodSpecies::Birch,
            WoodSpecies::Spruce,
            WoodSpecies::Jungle,
            WoodSpecies::Acacia,
        ] {
            assert!(!harvest::leaf_apple(non_oak, 42, 0, pos));
        }

        let drops = harvest::leaf_drops(WoodSpecies::Oak, 42, 0, pos);
        assert_eq!(drops, harvest::leaf_drops(WoodSpecies::Oak, 42, 0, pos));
        let mut expected = Vec::new();
        if oak_sap {
            expected.push(ItemStack {
                item: WoodSpecies::Oak.sapling_item(),
                count: 1,
                durability: 0,
                components: None,
            });
        }
        if sticks > 0 {
            expected.push(ItemStack {
                item: ITEM_STICK,
                count: sticks,
                durability: 0,
                components: None,
            });
        }
        if apple {
            expected.push(ItemStack {
                item: ITEM_APPLE,
                count: 1,
                durability: 0,
                components: None,
            });
        }
        assert_eq!(drops, expected);
        two_stack |= drops.len() >= 2;
    }

    assert!((800..=1200).contains(&oak_saplings), "oak={oak_saplings}");
    assert!(
        (380..=620).contains(&jungle_saplings),
        "jungle={jungle_saplings}"
    );
    assert!((300..=500).contains(&stick_hits), "sticks={stick_hits}");
    assert!(stick_ones > 100 && stick_twos > 100);
    assert!((60..=150).contains(&oak_apples), "apples={oak_apples}");
    assert!(two_stack);
}

#[test]
fn counts_remain_bounded_at_integer_extremes() {
    for seed in [i64::MIN, -1, 0, i64::MAX] {
        for tick in [0, 1, u64::MAX] {
            for pos in [
                BlockPos::new(i32::MIN, -64, i32::MAX),
                BlockPos::new(i32::MAX, 319, i32::MIN),
            ] {
                let (w, s) = harvest::wheat(seed, tick, u32::MAX, pos);
                assert!((1..=3).contains(&w) && (1..=3).contains(&s));
                assert!((1..=4).contains(&harvest::potato(seed, tick, u32::MAX, pos)));
                assert!((1..=4).contains(&harvest::carrot(seed, tick, u32::MAX, pos)));
                assert_eq!(harvest::wheat(seed, tick, u32::MAX, pos), (w, s));
                assert!(harvest::leaf_sticks(seed, u32::MAX, pos) <= 2);
                assert!(harvest::leaf_drops(WoodSpecies::Oak, seed, u32::MAX, pos).len() <= 3);
            }
        }
    }
}

fn wheat_batch(source: DropSource) -> DropBatch {
    let pos = BlockPos::new(300, -64, -300);
    let (w, s) = harvest::wheat(8_675_309, 1u64 << 40, 0, pos);
    DropBatch::try_new(
        source,
        Dimension::OVERWORLD,
        FiniteVec3::try_new([300.5, -63.5, -299.5]).unwrap(),
        vec![
            ItemStack {
                item: 35,
                count: w,
                durability: 0,
                components: None,
            },
            ItemStack {
                item: 34,
                count: s,
                durability: 0,
                components: None,
            },
        ],
        10,
    )
    .unwrap()
}

#[test]
fn both_consumer_examples_preserve_wheat_then_seed_order() {
    let target = BlockPos::new(300, -64, -300);
    let actor = ActorKey::Companion(
        CompanionId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap(),
    );
    for source in [
        DropSource::Mining {
            actor,
            target,
            tick: 1u64 << 40,
        },
        DropSource::System {
            rule: SystemRule::Fluid,
            target,
            tick: 1u64 << 40,
        },
    ] {
        let batch = wheat_batch(source);
        assert_eq!(
            batch.stacks,
            vec![
                ItemStack {
                    item: 35,
                    count: 1,
                    durability: 0,
                    components: None,
                },
                ItemStack {
                    item: 34,
                    count: 3,
                    durability: 0,
                    components: None,
                }
            ]
        );
    }
}
