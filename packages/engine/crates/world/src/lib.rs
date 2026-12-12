//! Common domain-to-kernel inputs for authority and prediction.
#![forbid(unsafe_code)]

use domain::{Dimension, mining};
use engine::native::contracts::{Aabb, CollisionCell, KernelError, Materials, WorldgenParams};
use engine::native::worldgen::seeded_params;

pub fn worldgen_params(
    seed: i64,
    dimension: Dimension,
    fluid_enabled: bool,
) -> Result<WorldgenParams, KernelError> {
    let seed = if dimension == Dimension::DEPTHS {
        (seed as u64 ^ 0x9e3779b97f4a7c15) as i64
    } else {
        seed
    };
    let materials = Materials {
        air: 0,
        stone: 2,
        dirt: 3,
        grass: 4,
        bedrock: 5,
        snow: 25,
        sand: 15,
        clay: 24,
        gravel: 16,
        iron_ore: 8,
        coal_ore: 7,
        oak_log: 17,
        leaves: 19,
        water: if fluid_enabled { 27 } else { 0 },
        short_grass: 84,
    };
    seeded_params(seed, materials)
}

/// A loaded block. Unregistered terrain stays solid on authority.
pub fn collision_cell(block: u16) -> Result<CollisionCell, KernelError> {
    let mut boxes = [Aabb {
        minimum: [0.0; 3],
        maximum: [0.0; 3],
    }; 8];
    if matches!(block, 0 | 27..=34 | 71..=75 | mining::DOOR_UPPER)
        || mining::is_crop(block)
        || mining::is_wild_grass(block)
        || mining::is_sapling(block)
        || mining::is_snow_layer(block)
    {
        return CollisionCell::try_new(true, boxes, 0);
    }
    boxes[0] = if mining::is_door(block) {
        let index = block - mining::DOOR_LOWER_FIRST;
        let thin = 3.0 / 16.0;
        let wide = 1.0 - thin;
        let [minimum, maximum] = match (index / 2, index % 2 == 1) {
            (0, false) | (1, true) => [[0.0, 0.0, wide], [1.0, 1.0, 1.0]],
            (1, false) | (2, true) => [[0.0, 0.0, 0.0], [thin, 1.0, 1.0]],
            (2, false) | (3, true) => [[0.0, 0.0, 0.0], [1.0, 1.0, thin]],
            _ => [[wide, 0.0, 0.0], [1.0, 1.0, 1.0]],
        };
        Aabb { minimum, maximum }
    } else {
        let height = if mining::is_bed(block) {
            9.0 / 16.0
        } else if mining::is_farmland(block) {
            15.0 / 16.0
        } else {
            1.0
        };
        Aabb {
            minimum: [0.0; 3],
            maximum: [1.0, height, 1.0],
        }
    };
    CollisionCell::try_new(true, boxes, 1)
}
