//! Common domain-to-kernel inputs for world generation, support rules, fluids, and collision.
//!
//! Converts `domain` values into inputs shared by authority and prediction. Keep sessions,
//! persistence, and protocol framing out of this crate.

#![forbid(unsafe_code)]

use domain::blocks::{
    AIR, BED_FOOT_SOUTH, BED_HEAD_EAST, BEDROCK, CARROT_MATURE, CLAY, COAL_ORE, COPPER_ORE,
    DEEPSLATE, DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE,
    DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, DIRT,
    DOOR_LOWER_FIRST, DOOR_LOWER_LAST, DOOR_UPPER, FARMLAND_DRY, FARMLAND_WET, GOLD_ORE, GRASS,
    GRAVEL, IRON_ORE, LAPIS_ORE, LAVA_SOURCE, LEAVES, OAK_LOG, POTATO_FIRST, REDSTONE_ORE, SAND,
    SAPLING, SHORT_GRASS, SNOW_BLOCK, SNOW_LAYER_1, SNOW_LAYER_3, SNOW_LAYER_4, STONE,
    TORCH_STANDING, TORCH_WALL_NEG_Z, WATER_LEVEL_7, WATER_SOURCE, WHEAT_FIRST, WHEAT_MATURE,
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
    SnowSupport, SupportFace, SupportType, TorchAttachment, door_lower_slab_face,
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
    matches!(block, SNOW_LAYER_3 | SNOW_LAYER_4)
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
/// `DOOR_UPPER` depends on the lower block and therefore returns `false`.
pub const fn is_empty_collision_block(block: u16) -> bool {
    matches!(
        block,
        AIR | WATER_SOURCE..=WATER_LEVEL_7
            | LAVA_SOURCE
            | WHEAT_FIRST..=WHEAT_MATURE
            | POTATO_FIRST..=CARROT_MATURE
            | TORCH_STANDING..=TORCH_WALL_NEG_Z
            | SHORT_GRASS..=SAPLING
    )
}

/// Returns the authoritative collision box for a block ID.
/// `below` is queried lazily only for `DOOR_UPPER`; snow layers stay empty.
pub fn block_collision_box(
    block: u16,
    below: impl FnOnce() -> Option<u16>,
) -> Option<CollisionBox> {
    match block {
        AIR
        | WATER_SOURCE..=WATER_LEVEL_7
        | LAVA_SOURCE
        | WHEAT_FIRST..=WHEAT_MATURE
        | POTATO_FIRST..=CARROT_MATURE
        | TORCH_STANDING..=TORCH_WALL_NEG_Z
        | SHORT_GRASS..=SAPLING => None,
        FARMLAND_DRY | FARMLAND_WET => Some(CollisionBox::new(
            [0.0, 0.0, 0.0],
            [1.0, 15.0 * ray_shapes::PX, 1.0],
        )),
        BED_FOOT_SOUTH..=BED_HEAD_EAST => Some(CollisionBox::new(
            [0.0, 0.0, 0.0],
            [1.0, 9.0 * ray_shapes::PX, 1.0],
        )),
        DOOR_LOWER_FIRST..=DOOR_LOWER_LAST => {
            let b = ray_shapes::door_lower_box(block);
            Some(CollisionBox::new(b.min, b.max))
        }
        DOOR_UPPER => match below() {
            Some(lower) if (DOOR_LOWER_FIRST..=DOOR_LOWER_LAST).contains(&lower) => {
                let b = ray_shapes::door_lower_box(lower);
                Some(CollisionBox::new(b.min, b.max))
            }
            _ => None,
        },
        _ => Some(CollisionBox::UNIT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_collision_boxes_align_door_upper_and_preserve_empty_snow() {
        use domain::blocks::BLOCK_ID_MAX;

        let called = std::cell::Cell::new(false);
        for id in 0..BLOCK_ID_MAX {
            called.set(false);
            let box_opt = block_collision_box(id, || {
                called.set(true);
                Some(62)
            });
            if id != 70 {
                assert!(!called.get(), "unexpected below query for {id}");
            }
            assert_eq!(
                is_empty_collision_block(id),
                id != 70 && box_opt.is_none(),
                "id {id}"
            );
        }
        for lower in 62..=69u16 {
            let lower_box = block_collision_box(lower, || None).expect("lower door box");
            let upper_box = block_collision_box(70, || Some(lower)).expect("upper door box");
            assert_eq!(upper_box, lower_box, "lower {lower}");
            let ray = ray_shapes::block_ray_shape(
                70,
                engine::native::contracts::raycast::RayBlockMode::Collider,
                || Some(lower),
            );
            assert_eq!(
                ray,
                engine::native::contracts::raycast::RayShape::Box(
                    engine::native::contracts::raycast::RayBox::new(
                        upper_box.minimum,
                        upper_box.maximum
                    )
                )
            );
        }
        assert_eq!(block_collision_box(70, || None), None);
        assert_eq!(block_collision_box(70, || Some(2)), None);
        assert!(!is_empty_collision_block(70));
        for snow in 85..=88u16 {
            assert_eq!(block_collision_box(snow, || None), None);
            assert!(is_empty_collision_block(snow));
            assert_eq!(is_thick_snow(snow), snow >= 87);
        }
        assert!(!is_thick_snow(0));
        assert!(!is_thick_snow(89));
        assert_eq!(block_collision_box(LAVA_SOURCE, || None), None);
        assert!(is_empty_collision_block(LAVA_SOURCE));
        assert_eq!(
            block_collision_box(BLOCK_ID_MAX, || None),
            Some(CollisionBox::UNIT)
        );
    }
}
