//! Common domain-to-kernel inputs for world generation, support rules, fluids, and collision.
//!
//! Converts `domain` values into inputs shared by authority and prediction. Keep sessions,
//! persistence, and protocol framing out of this crate.

#![forbid(unsafe_code)]

use domain::blocks::{
    AIR, BEDROCK, BlockId, CLAY, COAL_ORE, COPPER_ORE, DEEPSLATE, DEEPSLATE_COAL_ORE,
    DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE, DEEPSLATE_IRON_ORE,
    DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, DIRT, GOLD_ORE, GRASS, GRAVEL,
    IRON_ORE, LAPIS_ORE, LAVA_SOURCE, LEAVES, OAK_LOG, REDSTONE_ORE, SAND, SHORT_GRASS, SNOW_BLOCK,
    SNOW_LAYER_1, STONE, WATER_SOURCE, block_id, state_of,
};
use domain::{BiomeId, Dimension};
use engine::native::contracts::{
    CollisionBox, KernelError, Materials, OverworldBiomes, OverworldUnderground, WorldgenParams,
};
use engine::native::worldgen::seeded_params;

pub mod biomes;
pub mod block_support;
pub mod fluid_rules;
pub mod mob_rules;
pub mod ray_shapes;

#[cfg(test)]
mod overworld_tests;
pub use biomes::{
    BiomePrecipitation, BiomeProfile, HostileSpawnWeight, PassiveSpawnWeight,
    biome_precipitation_at, biome_profile, biome_temperature_offset_c, select_hostile_spawn,
    select_passive_spawn,
};
pub use block_support::{
    SnowSupport, SupportFace, SupportType, TorchAttachment, door_slab_face,
    farmland_survives_under, grass_survives_under, is_core_random_tick_block, is_face_sturdy,
    is_snow_canopy_block, is_snow_ground_block, snow_support, supports_crop, supports_sapling,
    supports_short_grass, torch_attachment,
};
pub use fluid_rules::{
    WATER_FALLING_BLOCK, WATER_LEVEL_7_BLOCK, WATER_SOURCE_BLOCK, block_fluid_info,
    blocks_fluid_flow, fluid_camera_height_at, fluid_cell_info, fluid_height_at, fluid_own_height,
    is_fluid_solid_wall_face, is_fluid_washable_non_water, water_state_to_block,
};
pub use mob_rules::{
    block_emission, block_light_attenuation, blocks_direct_sky, is_animal_spawn_surface,
    is_block_opaque, is_bright_for_animal, is_dark_enough_for_monster, is_daylight,
    is_monster_spawn_surface, is_valid_mob_spawn_clearance, lightmap_brightness, sky_darken,
};
pub use ray_shapes::{block_ray_shape, fluid_ray_shape, is_lava, is_water, is_water_source};

pub const THICK_SNOW_SPEED_MULTIPLIER: f32 = 0.7;

pub const fn is_thick_snow(block: u16) -> bool {
    match state_of(block) {
        Some(state) => matches!(state.snow_layers(), Some(3 | 4)),
        None => false,
    }
}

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
        air: AIR,
        stone: STONE,
        dirt: DIRT,
        grass: GRASS,
        bedrock: BEDROCK,
        snow: SNOW_BLOCK,
        sand: SAND,
        clay: CLAY,
        gravel: GRAVEL,
        iron_ore: IRON_ORE,
        coal_ore: COAL_ORE,
        oak_log: OAK_LOG,
        leaves: LEAVES,
        water: if fluid_enabled { WATER_SOURCE } else { AIR },
        short_grass: SHORT_GRASS,
    };
    let params = seeded_params(seed, materials)?;
    match dimension {
        Dimension::OVERWORLD => {
            let lava = if fluid_enabled { LAVA_SOURCE } else { AIR };
            let underground = OverworldUnderground {
                deepslate: DEEPSLATE,
                copper_ore: COPPER_ORE,
                gold_ore: GOLD_ORE,
                redstone_ore: REDSTONE_ORE,
                lapis_ore: LAPIS_ORE,
                diamond_ore: DIAMOND_ORE,
                deepslate_coal_ore: DEEPSLATE_COAL_ORE,
                deepslate_iron_ore: DEEPSLATE_IRON_ORE,
                deepslate_copper_ore: DEEPSLATE_COPPER_ORE,
                deepslate_gold_ore: DEEPSLATE_GOLD_ORE,
                deepslate_redstone_ore: DEEPSLATE_REDSTONE_ORE,
                deepslate_lapis_ore: DEEPSLATE_LAPIS_ORE,
                deepslate_diamond_ore: DEEPSLATE_DIAMOND_ORE,
            };
            let biomes = OverworldBiomes {
                plains: BiomeId::PLAINS.get(),
                forest: BiomeId::FOREST.get(),
                birch_forest: BiomeId::BIRCH_FOREST.get(),
                taiga: BiomeId::TAIGA.get(),
                desert: BiomeId::DESERT.get(),
                snowy_plains: BiomeId::SNOWY_PLAINS.get(),
                swamp: BiomeId::SWAMP.get(),
                ocean: BiomeId::OCEAN.get(),
                beach: BiomeId::BEACH.get(),
                mountains: BiomeId::MOUNTAINS.get(),
            };
            params.with_overworld(SNOW_LAYER_1, lava, underground, biomes)
        }
        Dimension::DEPTHS => Ok(params.with_depths(BiomeId::DEPTHS.get())),
        _ => Ok(params),
    }
}

/// Returns `true` only when `block` never collides under any neighbor state.
pub const fn is_empty_collision_block(block: u16) -> bool {
    matches!(
        block_id(block),
        Some(
            BlockId::Air
                | BlockId::Water
                | BlockId::LavaSource
                | BlockId::Wheat
                | BlockId::Potato
                | BlockId::Carrot
                | BlockId::Torch
                | BlockId::ShortGrass
                | BlockId::SnowLayer
                | BlockId::Sapling
        )
    )
}

/// Returns the authoritative collision box for a block ID.
/// Snow layers keep an empty collision box.
pub fn block_collision_box(block: u16) -> Option<CollisionBox> {
    let Some(state) = state_of(block) else {
        return Some(CollisionBox::UNIT);
    };
    match state.block() {
        BlockId::Air
        | BlockId::Water
        | BlockId::LavaSource
        | BlockId::Wheat
        | BlockId::Potato
        | BlockId::Carrot
        | BlockId::Torch
        | BlockId::ShortGrass
        | BlockId::SnowLayer
        | BlockId::Sapling => None,
        BlockId::Farmland => Some(CollisionBox::new(
            [0.0, 0.0, 0.0],
            [1.0, 15.0 * ray_shapes::PX, 1.0],
        )),
        BlockId::Bed => Some(CollisionBox::new(
            [0.0, 0.0, 0.0],
            [1.0, 9.0 * ray_shapes::PX, 1.0],
        )),
        BlockId::Door => {
            let b = ray_shapes::door_box(block);
            Some(CollisionBox::new(b.min, b.max))
        }
        _ => Some(CollisionBox::UNIT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_collision_boxes_align_door_states_and_preserve_empty_snow() {
        use domain::blocks::{
            BLOCK_ID_MAX, BlockState, DOOR_UPPER, DoorHalf, DoorHinge, HorizontalFacing, SAPLING,
        };
        use engine::native::contracts::raycast::{RayBlockMode, RayBox, RayShape};

        for id in 0..=BLOCK_ID_MAX {
            let box_opt = block_collision_box(id);
            assert_eq!(is_empty_collision_block(id), box_opt.is_none(), "id {id}");
        }
        for facing in HorizontalFacing::ALL {
            let left = BlockState::door(facing, DoorHalf::Lower, DoorHinge::Left, true).id();
            let right = BlockState::door(facing, DoorHalf::Lower, DoorHinge::Right, true).id();
            assert_ne!(block_collision_box(left), block_collision_box(right));
            for hinge in DoorHinge::ALL {
                for open in [false, true] {
                    let lower = BlockState::door(facing, DoorHalf::Lower, hinge, open).id();
                    let upper = BlockState::door(facing, DoorHalf::Upper, hinge, open).id();
                    let lower_col = block_collision_box(lower).expect("lower door box");
                    assert_eq!(block_collision_box(upper), Some(lower_col));
                    for id in [lower, upper] {
                        let ray = ray_shapes::block_ray_shape(id, RayBlockMode::Collider);
                        assert_eq!(
                            ray,
                            RayShape::Box(RayBox::new(lower_col.minimum, lower_col.maximum)),
                            "door {id}"
                        );
                    }
                }
            }
        }
        assert!(!is_empty_collision_block(DOOR_UPPER));
        for snow in 85..=88u16 {
            assert_eq!(block_collision_box(snow), None);
            assert!(is_empty_collision_block(snow));
            assert_eq!(is_thick_snow(snow), snow >= 87);
        }
        assert!(!is_thick_snow(0));
        assert!(!is_thick_snow(SAPLING));
        assert_eq!(block_collision_box(LAVA_SOURCE), None);
        assert!(is_empty_collision_block(LAVA_SOURCE));
        assert_eq!(block_collision_box(BLOCK_ID_MAX), Some(CollisionBox::UNIT));
    }
}
