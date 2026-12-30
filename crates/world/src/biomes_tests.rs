use super::*;
use domain::ALL_BIOMES;

#[test]
fn biome_profiles_cover_every_registered_biome_with_valid_invariants() {
    for (index, &biome) in ALL_BIOMES.iter().enumerate() {
        let profile = biome_profile(biome);
        assert_eq!(profile.id, biome);
        assert_eq!(usize::from(biome.get()), index);
        assert!(profile.base_temperature.is_finite());
        assert_eq!(
            biome_temperature_offset_c(biome),
            profile.temperature_offset_c
        );
        assert!(!profile.hostile_spawns.is_empty());
        for entry in profile.hostile_spawns {
            assert!(entry.weight > 0);
        }
        for entry in profile.passive_spawns {
            assert!(entry.weight > 0);
            assert!(entry.min_pack >= 1 && entry.min_pack <= entry.max_pack);
        }
    }
    assert_eq!(biome_profile(BiomeId::JUNGLE).base_temperature, 0.95);
    assert_eq!(biome_temperature_offset_c(BiomeId::JUNGLE), 8);
    assert_eq!(biome_profile(BiomeId::SAVANNA).base_temperature, 2.0);
    assert_eq!(biome_temperature_offset_c(BiomeId::SAVANNA), 12);
}

#[test]
fn precipitation_respects_dry_snowy_and_altitude_snow_lines() {
    for dry in [BiomeId::DESERT, BiomeId::DEPTHS, BiomeId::SAVANNA] {
        for y in [-64, 0, 64, 92, 96, 200] {
            assert_eq!(biome_precipitation_at(dry, y), BiomePrecipitation::None);
        }
    }
    for y in [-64, 0, 64, 96, 200] {
        assert_eq!(
            biome_precipitation_at(BiomeId::SNOWY_PLAINS, y),
            BiomePrecipitation::Snow
        );
    }
    for (biome, y, expected) in [
        (BiomeId::TAIGA, 91, BiomePrecipitation::Rain),
        (BiomeId::TAIGA, 92, BiomePrecipitation::Snow),
        (BiomeId::MOUNTAINS, 95, BiomePrecipitation::Rain),
        (BiomeId::MOUNTAINS, 96, BiomePrecipitation::Snow),
    ] {
        assert_eq!(biome_precipitation_at(biome, y), expected);
    }
    for rain in [
        BiomeId::PLAINS,
        BiomeId::FOREST,
        BiomeId::BIRCH_FOREST,
        BiomeId::SWAMP,
        BiomeId::OCEAN,
        BiomeId::BEACH,
        BiomeId::JUNGLE,
    ] {
        for y in [0, 64, 150] {
            assert_eq!(biome_precipitation_at(rain, y), BiomePrecipitation::Rain);
        }
    }
}

#[test]
fn spawn_selection_follows_exact_weights_and_pack_bounds() {
    let count_hostiles = |biome: BiomeId| -> (usize, usize, usize) {
        let (mut walkers, mut throwers, mut creepers) = (0, 0, 0);
        for roll in 0..100u64 {
            match select_hostile_spawn(biome, roll).unwrap() {
                HostileKind::Nightwalker => walkers += 1,
                HostileKind::BoneThrower => throwers += 1,
                HostileKind::Creeper => creepers += 1,
            }
        }
        (walkers, throwers, creepers)
    };
    for (biome, expected) in [
        (BiomeId::PLAINS, (40, 30, 30)),
        (BiomeId::FOREST, (40, 30, 30)),
        (BiomeId::BIRCH_FOREST, (35, 35, 30)),
        (BiomeId::TAIGA, (30, 40, 30)),
        (BiomeId::DESERT, (50, 25, 25)),
        (BiomeId::SNOWY_PLAINS, (25, 50, 25)),
        (BiomeId::SWAMP, (45, 25, 30)),
        (BiomeId::OCEAN, (35, 35, 30)),
        (BiomeId::BEACH, (40, 30, 30)),
        (BiomeId::MOUNTAINS, (30, 40, 30)),
        (BiomeId::DEPTHS, (50, 50, 0)),
        (BiomeId::JUNGLE, (40, 30, 30)),
        (BiomeId::SAVANNA, (45, 25, 30)),
    ] {
        assert_eq!(count_hostiles(biome), expected, "hostiles for {biome:?}");
    }

    for empty in [
        BiomeId::DESERT,
        BiomeId::OCEAN,
        BiomeId::BEACH,
        BiomeId::DEPTHS,
    ] {
        assert_eq!(select_passive_spawn(empty, 0), None);
        assert_eq!(select_passive_spawn(empty, 99), None);
    }
    for roll in 0..16u64 {
        assert_eq!(
            select_passive_spawn(BiomeId::SNOWY_PLAINS, roll),
            Some((PassiveKind::Cow, 1, 2))
        );
    }
    for (biome, period, cow_pack, chicken_pack, expected) in [
        (BiomeId::MOUNTAINS, 12u64, (2, 3), (1, 2), (8, 4)),
        (BiomeId::JUNGLE, 18, (2, 4), (2, 4), (8, 10)),
        (BiomeId::SAVANNA, 20, (2, 4), (2, 4), (10, 10)),
    ] {
        let (mut cows, mut chickens) = (0, 0);
        for roll in 0..period {
            match select_passive_spawn(biome, roll).unwrap() {
                (PassiveKind::Cow, min, max) if (min, max) == cow_pack => cows += 1,
                (PassiveKind::Chicken, min, max) if (min, max) == chicken_pack => {
                    chickens += 1;
                }
                other => panic!("unexpected passive for {biome:?}: {other:?}"),
            }
        }
        assert_eq!((cows, chickens), expected, "passives for {biome:?}");
    }
}
