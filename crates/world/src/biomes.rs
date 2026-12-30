//! Exhaustive biome climate, precipitation, and natural mob spawn tables.

use domain::{BIOME_ID_MAX, BiomeId, HostileKind, PassiveKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BiomePrecipitation {
    None,
    Rain,
    Snow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostileSpawnWeight {
    pub kind: HostileKind,
    pub weight: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PassiveSpawnWeight {
    pub kind: PassiveKind,
    pub weight: u16,
    pub min_pack: u8,
    pub max_pack: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiomeProfile {
    pub id: BiomeId,
    pub base_temperature: f32,
    pub temperature_offset_c: i8,
    pub precipitation: BiomePrecipitation,
    pub snow_line_y: Option<i32>,
    pub hostile_spawns: &'static [HostileSpawnWeight],
    pub passive_spawns: &'static [PassiveSpawnWeight],
}

const HOSTILE_55_45: [HostileSpawnWeight; 2] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 55,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 45,
    },
];

const HOSTILE_50_50: [HostileSpawnWeight; 2] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 50,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 50,
    },
];

const HOSTILE_45_55: [HostileSpawnWeight; 2] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 45,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 55,
    },
];

const HOSTILE_70_30: [HostileSpawnWeight; 2] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 70,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 30,
    },
];

const HOSTILE_30_70: [HostileSpawnWeight; 2] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 30,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 70,
    },
];

const HOSTILE_65_35: [HostileSpawnWeight; 2] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 65,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 35,
    },
];

const PASSIVE_PLAINS: [PassiveSpawnWeight; 2] = [
    PassiveSpawnWeight {
        kind: PassiveKind::Cow,
        weight: 10,
        min_pack: 2,
        max_pack: 4,
    },
    PassiveSpawnWeight {
        kind: PassiveKind::Chicken,
        weight: 10,
        min_pack: 2,
        max_pack: 4,
    },
];

const PASSIVE_WOODS: [PassiveSpawnWeight; 2] = [
    PassiveSpawnWeight {
        kind: PassiveKind::Cow,
        weight: 8,
        min_pack: 2,
        max_pack: 4,
    },
    PassiveSpawnWeight {
        kind: PassiveKind::Chicken,
        weight: 10,
        min_pack: 2,
        max_pack: 4,
    },
];

const PASSIVE_TAIGA: [PassiveSpawnWeight; 2] = [
    PassiveSpawnWeight {
        kind: PassiveKind::Cow,
        weight: 6,
        min_pack: 2,
        max_pack: 3,
    },
    PassiveSpawnWeight {
        kind: PassiveKind::Chicken,
        weight: 8,
        min_pack: 2,
        max_pack: 3,
    },
];

const PASSIVE_SNOWY_PLAINS: [PassiveSpawnWeight; 1] = [PassiveSpawnWeight {
    kind: PassiveKind::Cow,
    weight: 4,
    min_pack: 1,
    max_pack: 2,
}];

const PASSIVE_SWAMP: [PassiveSpawnWeight; 2] = [
    PassiveSpawnWeight {
        kind: PassiveKind::Cow,
        weight: 6,
        min_pack: 1,
        max_pack: 3,
    },
    PassiveSpawnWeight {
        kind: PassiveKind::Chicken,
        weight: 8,
        min_pack: 2,
        max_pack: 3,
    },
];

const PASSIVE_MOUNTAINS: [PassiveSpawnWeight; 2] = [
    PassiveSpawnWeight {
        kind: PassiveKind::Cow,
        weight: 8,
        min_pack: 2,
        max_pack: 3,
    },
    PassiveSpawnWeight {
        kind: PassiveKind::Chicken,
        weight: 4,
        min_pack: 1,
        max_pack: 2,
    },
];

const BIOME_PROFILES: [BiomeProfile; BIOME_ID_MAX as usize] = [
    BiomeProfile {
        id: BiomeId::PLAINS,
        base_temperature: 0.8,
        temperature_offset_c: 0,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_55_45,
        passive_spawns: &PASSIVE_PLAINS,
    },
    BiomeProfile {
        id: BiomeId::FOREST,
        base_temperature: 0.7,
        temperature_offset_c: -1,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_55_45,
        passive_spawns: &PASSIVE_WOODS,
    },
    BiomeProfile {
        id: BiomeId::BIRCH_FOREST,
        base_temperature: 0.6,
        temperature_offset_c: -1,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_50_50,
        passive_spawns: &PASSIVE_WOODS,
    },
    BiomeProfile {
        id: BiomeId::TAIGA,
        base_temperature: 0.25,
        temperature_offset_c: -8,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: Some(92),
        hostile_spawns: &HOSTILE_45_55,
        passive_spawns: &PASSIVE_TAIGA,
    },
    BiomeProfile {
        id: BiomeId::DESERT,
        base_temperature: 2.0,
        temperature_offset_c: 16,
        precipitation: BiomePrecipitation::None,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_70_30,
        passive_spawns: &[],
    },
    BiomeProfile {
        id: BiomeId::SNOWY_PLAINS,
        base_temperature: 0.0,
        temperature_offset_c: -18,
        precipitation: BiomePrecipitation::Snow,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_30_70,
        passive_spawns: &PASSIVE_SNOWY_PLAINS,
    },
    BiomeProfile {
        id: BiomeId::SWAMP,
        base_temperature: 0.8,
        temperature_offset_c: 2,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_65_35,
        passive_spawns: &PASSIVE_SWAMP,
    },
    BiomeProfile {
        id: BiomeId::OCEAN,
        base_temperature: 0.5,
        temperature_offset_c: -2,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_50_50,
        passive_spawns: &[],
    },
    BiomeProfile {
        id: BiomeId::BEACH,
        base_temperature: 0.8,
        temperature_offset_c: 1,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_55_45,
        passive_spawns: &[],
    },
    BiomeProfile {
        id: BiomeId::MOUNTAINS,
        base_temperature: 0.2,
        temperature_offset_c: -10,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: Some(96),
        hostile_spawns: &HOSTILE_45_55,
        passive_spawns: &PASSIVE_MOUNTAINS,
    },
    BiomeProfile {
        id: BiomeId::DEPTHS,
        base_temperature: 2.0,
        temperature_offset_c: 8,
        precipitation: BiomePrecipitation::None,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_50_50,
        passive_spawns: &[],
    },
    BiomeProfile {
        id: BiomeId::JUNGLE,
        base_temperature: 0.95,
        temperature_offset_c: 8,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_55_45,
        passive_spawns: &PASSIVE_WOODS,
    },
    BiomeProfile {
        id: BiomeId::SAVANNA,
        base_temperature: 2.0,
        temperature_offset_c: 12,
        precipitation: BiomePrecipitation::None,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_65_35,
        passive_spawns: &PASSIVE_PLAINS,
    },
];

pub fn biome_profile(biome: BiomeId) -> &'static BiomeProfile {
    &BIOME_PROFILES[usize::from(biome.get())]
}

pub fn biome_temperature_offset_c(biome: BiomeId) -> i8 {
    biome_profile(biome).temperature_offset_c
}

pub fn biome_precipitation_at(biome: BiomeId, y: i32) -> BiomePrecipitation {
    let profile = biome_profile(biome);
    match profile.precipitation {
        BiomePrecipitation::None => BiomePrecipitation::None,
        BiomePrecipitation::Snow => BiomePrecipitation::Snow,
        BiomePrecipitation::Rain => match profile.snow_line_y {
            Some(snow_line) if y >= snow_line => BiomePrecipitation::Snow,
            _ => BiomePrecipitation::Rain,
        },
    }
}

pub fn select_hostile_spawn(biome: BiomeId, roll: u64) -> Option<HostileKind> {
    let entries = biome_profile(biome).hostile_spawns;
    let total: u64 = entries.iter().map(|entry| u64::from(entry.weight)).sum();
    if total == 0 {
        return None;
    }
    let mut cursor = roll % total;
    for entry in entries {
        let weight = u64::from(entry.weight);
        if cursor < weight {
            return Some(entry.kind);
        }
        cursor -= weight;
    }
    None
}

pub fn select_passive_spawn(biome: BiomeId, roll: u64) -> Option<(PassiveKind, u8, u8)> {
    let entries = biome_profile(biome).passive_spawns;
    let total: u64 = entries.iter().map(|entry| u64::from(entry.weight)).sum();
    if total == 0 {
        return None;
    }
    let mut cursor = roll % total;
    for entry in entries {
        let weight = u64::from(entry.weight);
        if cursor < weight {
            return Some((entry.kind, entry.min_pack, entry.max_pack));
        }
        cursor -= weight;
    }
    None
}

#[cfg(test)]
mod tests {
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
        let count_hostiles = |biome: BiomeId| -> (usize, usize) {
            let (mut walkers, mut throwers) = (0, 0);
            for roll in 0..100u64 {
                match select_hostile_spawn(biome, roll).unwrap() {
                    HostileKind::Nightwalker => walkers += 1,
                    HostileKind::BoneThrower => throwers += 1,
                }
            }
            (walkers, throwers)
        };
        for (biome, expected) in [
            (BiomeId::PLAINS, (55, 45)),
            (BiomeId::FOREST, (55, 45)),
            (BiomeId::BIRCH_FOREST, (50, 50)),
            (BiomeId::TAIGA, (45, 55)),
            (BiomeId::DESERT, (70, 30)),
            (BiomeId::SNOWY_PLAINS, (30, 70)),
            (BiomeId::SWAMP, (65, 35)),
            (BiomeId::OCEAN, (50, 50)),
            (BiomeId::BEACH, (55, 45)),
            (BiomeId::MOUNTAINS, (45, 55)),
            (BiomeId::DEPTHS, (50, 50)),
            (BiomeId::JUNGLE, (55, 45)),
            (BiomeId::SAVANNA, (65, 35)),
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
}
