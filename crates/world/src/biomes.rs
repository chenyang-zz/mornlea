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

const HOSTILE_40_30_30: [HostileSpawnWeight; 3] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 40,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 30,
    },
    HostileSpawnWeight {
        kind: HostileKind::Creeper,
        weight: 30,
    },
];

const HOSTILE_35_35_30: [HostileSpawnWeight; 3] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 35,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 35,
    },
    HostileSpawnWeight {
        kind: HostileKind::Creeper,
        weight: 30,
    },
];

const HOSTILE_30_40_30: [HostileSpawnWeight; 3] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 30,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 40,
    },
    HostileSpawnWeight {
        kind: HostileKind::Creeper,
        weight: 30,
    },
];

const HOSTILE_50_25_25: [HostileSpawnWeight; 3] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 50,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 25,
    },
    HostileSpawnWeight {
        kind: HostileKind::Creeper,
        weight: 25,
    },
];

const HOSTILE_25_50_25: [HostileSpawnWeight; 3] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 25,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 50,
    },
    HostileSpawnWeight {
        kind: HostileKind::Creeper,
        weight: 25,
    },
];

const HOSTILE_45_25_30: [HostileSpawnWeight; 3] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 45,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 25,
    },
    HostileSpawnWeight {
        kind: HostileKind::Creeper,
        weight: 30,
    },
];

const HOSTILE_DEPTHS_50_50: [HostileSpawnWeight; 2] = [
    HostileSpawnWeight {
        kind: HostileKind::Nightwalker,
        weight: 50,
    },
    HostileSpawnWeight {
        kind: HostileKind::BoneThrower,
        weight: 50,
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
        hostile_spawns: &HOSTILE_40_30_30,
        passive_spawns: &PASSIVE_PLAINS,
    },
    BiomeProfile {
        id: BiomeId::FOREST,
        base_temperature: 0.7,
        temperature_offset_c: -1,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_40_30_30,
        passive_spawns: &PASSIVE_WOODS,
    },
    BiomeProfile {
        id: BiomeId::BIRCH_FOREST,
        base_temperature: 0.6,
        temperature_offset_c: -1,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_35_35_30,
        passive_spawns: &PASSIVE_WOODS,
    },
    BiomeProfile {
        id: BiomeId::TAIGA,
        base_temperature: 0.25,
        temperature_offset_c: -8,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: Some(92),
        hostile_spawns: &HOSTILE_30_40_30,
        passive_spawns: &PASSIVE_TAIGA,
    },
    BiomeProfile {
        id: BiomeId::DESERT,
        base_temperature: 2.0,
        temperature_offset_c: 16,
        precipitation: BiomePrecipitation::None,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_50_25_25,
        passive_spawns: &[],
    },
    BiomeProfile {
        id: BiomeId::SNOWY_PLAINS,
        base_temperature: 0.0,
        temperature_offset_c: -18,
        precipitation: BiomePrecipitation::Snow,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_25_50_25,
        passive_spawns: &PASSIVE_SNOWY_PLAINS,
    },
    BiomeProfile {
        id: BiomeId::SWAMP,
        base_temperature: 0.8,
        temperature_offset_c: 2,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_45_25_30,
        passive_spawns: &PASSIVE_SWAMP,
    },
    BiomeProfile {
        id: BiomeId::OCEAN,
        base_temperature: 0.5,
        temperature_offset_c: -2,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_35_35_30,
        passive_spawns: &[],
    },
    BiomeProfile {
        id: BiomeId::BEACH,
        base_temperature: 0.8,
        temperature_offset_c: 1,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_40_30_30,
        passive_spawns: &[],
    },
    BiomeProfile {
        id: BiomeId::MOUNTAINS,
        base_temperature: 0.2,
        temperature_offset_c: -10,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: Some(96),
        hostile_spawns: &HOSTILE_30_40_30,
        passive_spawns: &PASSIVE_MOUNTAINS,
    },
    BiomeProfile {
        id: BiomeId::DEPTHS,
        base_temperature: 2.0,
        temperature_offset_c: 8,
        precipitation: BiomePrecipitation::None,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_DEPTHS_50_50,
        passive_spawns: &[],
    },
    BiomeProfile {
        id: BiomeId::JUNGLE,
        base_temperature: 0.95,
        temperature_offset_c: 8,
        precipitation: BiomePrecipitation::Rain,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_40_30_30,
        passive_spawns: &PASSIVE_WOODS,
    },
    BiomeProfile {
        id: BiomeId::SAVANNA,
        base_temperature: 2.0,
        temperature_offset_c: 12,
        precipitation: BiomePrecipitation::None,
        snow_line_y: None,
        hostile_spawns: &HOSTILE_45_25_30,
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
#[path = "biomes_tests.rs"]
mod tests;
