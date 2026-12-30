//! Shared fire flammability, support, infiniburn, and biome burnout rules.

use domain::blocks::{BlockId, BlockState, SOUL_FIRE, block_id, state_of};
use domain::{BiomeId, Dimension};

use crate::block_support::{SupportFace, SupportType, is_face_sturdy};

/// Flammability parameters (`ignite_odds`, `burn_odds`) matching Horizon's fire table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Flammability {
    pub ignite_odds: u16,
    pub burn_odds: u16,
}

impl Flammability {
    pub const NONE: Self = Self {
        ignite_odds: 0,
        burn_odds: 0,
    };

    pub const fn is_flammable(self) -> bool {
        self.ignite_odds > 0
    }
}

/// Returns fire flammability parameters for `block`. Waterlogged states never catch fire.
pub const fn flammability(block: u16) -> Flammability {
    let Some(state) = state_of(block) else {
        return Flammability::NONE;
    };
    if state.is_waterlogged() {
        return Flammability::NONE;
    }
    let id = state.block();
    if id.is_planks() {
        return Flammability {
            ignite_odds: 5,
            burn_odds: 20,
        };
    }
    if id.is_log() {
        return Flammability {
            ignite_odds: 5,
            burn_odds: 5,
        };
    }
    if id.is_leaves() || id.is_wool() {
        return Flammability {
            ignite_odds: 30,
            burn_odds: 60,
        };
    }
    if id.is_flower() {
        return Flammability {
            ignite_odds: 60,
            burn_odds: 100,
        };
    }
    match id {
        BlockId::OakSlab
        | BlockId::OakStairs
        | BlockId::OakFence
        | BlockId::OakFenceGate
        | BlockId::Composter => Flammability {
            ignite_odds: 5,
            burn_odds: 20,
        },
        BlockId::CoalBlock => Flammability {
            ignite_odds: 5,
            burn_odds: 5,
        },
        BlockId::Bookshelf => Flammability {
            ignite_odds: 30,
            burn_odds: 20,
        },
        BlockId::WhiteCarpet => Flammability {
            ignite_odds: 60,
            burn_odds: 20,
        },
        BlockId::ShortGrass | BlockId::Fern | BlockId::TallGrass | BlockId::LargeFern => {
            Flammability {
                ignite_odds: 60,
                burn_odds: 100,
            }
        }
        _ => Flammability::NONE,
    }
}

pub const fn is_soul_fire_base(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::SoulSoil))
}

pub const fn is_infiniburn_base(dimension: Dimension, block: u16) -> bool {
    match block_id(block) {
        Some(id) => dimension.facts().is_infiniburn(id),
        None => false,
    }
}

/// Reports whether any of the six orthogonal neighbors can catch fire.
pub const fn is_valid_fire_location(neighbors: [u16; 6]) -> bool {
    let mut i = 0usize;
    while i < neighbors.len() {
        if flammability(neighbors[i]).is_flammable() {
            return true;
        }
        i += 1;
    }
    false
}

/// Reports whether regular fire can survive over `below` with orthogonal `neighbors`.
pub const fn supports_fire(below: u16, neighbors: [u16; 6]) -> bool {
    is_face_sturdy(below, SupportFace::Up, SupportType::Full) || is_valid_fire_location(neighbors)
}

/// Reports whether soul fire can survive over `below`.
pub const fn supports_soul_fire(below: u16) -> bool {
    is_soul_fire_base(below)
}

/// Resolves the fire block ID for a placement or tick at `age`, preferring soul fire over soul soil.
pub const fn resolve_fire_block_with_age(below: u16, neighbors: [u16; 6], age: u8) -> Option<u16> {
    if is_soul_fire_base(below) {
        Some(SOUL_FIRE)
    } else if supports_fire(below, neighbors) {
        match BlockState::fire(age) {
            Some(state) => Some(state.id()),
            None => None,
        }
    } else {
        None
    }
}

/// Resolves the age-0 fire block ID for placement over `below` with orthogonal `neighbors`.
pub const fn resolve_fire_block(below: u16, neighbors: [u16; 6]) -> Option<u16> {
    resolve_fire_block_with_age(below, neighbors, 0)
}

/// Reports whether `biome` accelerates fire burnout (`Swamp` and `Jungle`).
pub const fn is_increased_fire_burnout_biome(biome: BiomeId) -> bool {
    matches!(biome, BiomeId::SWAMP | BiomeId::JUNGLE)
}

#[cfg(test)]
#[path = "fire_rules_tests.rs"]
mod tests;
