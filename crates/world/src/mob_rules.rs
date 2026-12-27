//! Shared Horizon 5c0aadc mob optics, sky-darken, and spawn-placement rules.

use domain::blocks::{
    AIR, BARRIER, BED_FOOT_SOUTH, BED_HEAD_EAST, BEDROCK, BLOCK_ID_MAX, CARROT_FIRST,
    CARROT_MATURE, DOOR_LOWER_FIRST, DOOR_UPPER, GLASS, GRASS, LAVA_SOURCE, LEAVES, LIGHT_BLOCK,
    POTATO_FIRST, POTATO_MATURE, SAPLING, SHORT_GRASS, SNOW_LAYER_1, SNOW_LAYER_4, TORCH_STANDING,
    TORCH_WALL_NEG_Z, WATER_LEVEL_7, WATER_SOURCE, WHEAT_FIRST, WHEAT_MATURE,
};

use crate::block_support::{SupportFace, SupportType, is_face_sturdy};
use crate::{is_empty_collision_block, is_lava, is_water};

/// Emitted block-light level for a registered block ID.
pub const fn block_emission(block: u16) -> u8 {
    match block {
        LIGHT_BLOCK | LAVA_SOURCE => 15,
        TORCH_STANDING..=TORCH_WALL_NEG_Z => 14,
        _ => 0,
    }
}

/// Extra block-light attenuation beyond the per-step cost of `1`.
pub const fn block_light_attenuation(block: u16) -> u8 {
    match block {
        WATER_SOURCE..=WATER_LEVEL_7 => 1,
        _ => 0,
    }
}

/// Reports whether `block` is an opaque solid cube that blocks light propagation.
pub const fn is_block_opaque(block: u16) -> bool {
    block < BLOCK_ID_MAX
        && !matches!(
            block,
            AIR | GLASS
                | LEAVES
                | WATER_SOURCE..=WATER_LEVEL_7
                | LAVA_SOURCE
                | WHEAT_FIRST..=WHEAT_MATURE
                | POTATO_FIRST..=POTATO_MATURE
                | CARROT_FIRST..=CARROT_MATURE
                | SHORT_GRASS
                | SAPLING
                | DOOR_LOWER_FIRST..=DOOR_UPPER
                | TORCH_STANDING..=TORCH_WALL_NEG_Z
                | BED_FOOT_SOUTH..=BED_HEAD_EAST
                | SNOW_LAYER_1..=SNOW_LAYER_4
        )
}

/// Reports whether `block` interrupts an unobstructed level-15 vertical skylight column.
pub const fn blocks_direct_sky(block: u16) -> bool {
    is_block_opaque(block) || block == LEAVES || is_water(block) || is_lava(block)
}

/// Horizon Overworld (`ambient_light = 0.0`) brightness curve for a light level in `0..=15`.
pub fn lightmap_brightness(level: u8) -> f32 {
    let clamped = if level > 15 { 15 } else { level };
    let f = f32::from(clamped) / 15.0;
    f / (4.0 - 3.0 * f)
}

/// Reports whether `effective_phase` falls inside the Overworld daytime half-cycle (`< 12_000`).
pub const fn is_daylight(effective_phase: u16) -> bool {
    effective_phase < 12_000
}

/// Horizon Overworld sky-darken penalty (`mobs/world.rs:624`, `mobs/spawn_rules.rs:279`).
pub const fn sky_darken(effective_phase: u16, thundering: bool) -> i32 {
    if thundering {
        10
    } else if is_daylight(effective_phase) {
        0
    } else {
        11
    }
}

/// Reports whether `block` is a valid Overworld monster spawn surface.
pub fn is_monster_spawn_surface(block: u16) -> bool {
    block < BLOCK_ID_MAX
        && !matches!(block, BEDROCK | BARRIER | GLASS | LEAVES)
        && !is_water(block)
        && !is_lava(block)
        && is_face_sturdy(block, || None, SupportFace::Up, SupportType::Full)
}

/// Reports whether `block` is a valid Overworld animal spawn surface.
pub const fn is_animal_spawn_surface(block: u16) -> bool {
    block == GRASS
}

/// Reports whether a block cell provides empty, non-fluid clearance for mob spawning.
pub const fn is_valid_mob_spawn_clearance(block: u16) -> bool {
    is_empty_collision_block(block) && !is_water(block) && !is_lava(block)
}

/// Horizon `Monster.isDarkEnoughToSpawn` (`mobs/spawn_rules.rs:264-282`) with
/// Overworld defaults (`dimension_type.rs:163-164`: block-light limit `0`, uniform `0..=7`).
pub const fn is_dark_enough_for_monster(
    sky_light: u8,
    block_light: u8,
    sky_darken: i32,
    sky_roll: u8,
    light_roll: u8,
) -> bool {
    if sky_light > (sky_roll % 32) {
        return false;
    }
    if block_light != 0 {
        return false;
    }
    let adjusted = sky_light as i32 - sky_darken;
    let sky_after = if adjusted <= 0 {
        0
    } else if adjusted > u8::MAX as i32 {
        u8::MAX
    } else {
        adjusted as u8
    };
    let effective = if sky_after >= block_light {
        sky_after
    } else {
        block_light
    };
    effective <= (light_roll % 8)
}

/// Horizon `Animal.isBrightEnoughToSpawn` (`mobs/spawn_rules.rs:285-287`).
pub const fn is_bright_for_animal(sky_light: u8, block_light: u8) -> bool {
    let raw = if sky_light >= block_light {
        sky_light
    } else {
        block_light
    };
    raw > 8
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::blocks::{
        BRICK, CHEST, CLAY, COAL_ORE, COBBLED_DEEPSLATE, COBBLESTONE, COPPER_ORE, DEEPSLATE,
        DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE,
        DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, DIRT,
        DOOR_LOWER_LAST, FARMLAND_DRY, FARMLAND_WET, FURNACE, GOLD_ORE, GRAVEL, IRON_BLOCK,
        IRON_ORE, LAPIS_ORE, MOSSY_COBBLESTONE, OAK_LOG, OAK_PLANKS, REDSTONE_ORE, ROOF_TILE, SAND,
        SMOOTH_STONE, SNOW_BLOCK, STONE, STONE_BRICK, TORCH_WALL_NEG_X, TORCH_WALL_POS_X,
        TORCH_WALL_POS_Z, WATER_FALLING, WHITE_WOOL, WORKBENCH,
    };

    #[test]
    fn emission_and_attenuation_cover_all_registered_blocks() {
        for id in 0..=BLOCK_ID_MAX {
            let expected_emission = match id {
                LIGHT_BLOCK | LAVA_SOURCE => 15,
                TORCH_STANDING | TORCH_WALL_POS_X | TORCH_WALL_NEG_X | TORCH_WALL_POS_Z
                | TORCH_WALL_NEG_Z => 14,
                _ => 0,
            };
            assert_eq!(block_emission(id), expected_emission, "emission {id}");

            let expected_atten = u8::from((WATER_SOURCE..=WATER_LEVEL_7).contains(&id));
            assert_eq!(
                block_light_attenuation(id),
                expected_atten,
                "attenuation {id}"
            );
        }
    }

    #[test]
    fn opacity_and_direct_sky_blocking_cover_all_registered_blocks() {
        for id in 0..=BLOCK_ID_MAX {
            let transparent = id >= BLOCK_ID_MAX
                || matches!(
                    id,
                    AIR | GLASS
                        | LEAVES
                        | WATER_SOURCE..=WATER_LEVEL_7
                        | LAVA_SOURCE
                        | WHEAT_FIRST..=WHEAT_MATURE
                        | POTATO_FIRST..=POTATO_MATURE
                        | CARROT_FIRST..=CARROT_MATURE
                        | SHORT_GRASS
                        | SAPLING
                        | DOOR_LOWER_FIRST..=DOOR_UPPER
                        | TORCH_STANDING..=TORCH_WALL_NEG_Z
                        | BED_FOOT_SOUTH..=BED_HEAD_EAST
                        | SNOW_LAYER_1..=SNOW_LAYER_4
                );
            assert_eq!(is_block_opaque(id), !transparent, "opaque {id}");
            let expected_sky_block = !transparent || id == LEAVES || is_water(id) || is_lava(id);
            assert_eq!(blocks_direct_sky(id), expected_sky_block, "direct sky {id}");
        }
        assert!(is_block_opaque(STONE));
        assert!(is_block_opaque(LIGHT_BLOCK));
        assert!(is_block_opaque(FARMLAND_DRY));
        assert!(is_block_opaque(FARMLAND_WET));
        assert!(!is_block_opaque(GLASS));
        assert!(!blocks_direct_sky(GLASS));
        assert!(!is_block_opaque(LEAVES));
        assert!(blocks_direct_sky(LEAVES));
        assert!(!is_block_opaque(WATER_SOURCE));
        assert!(blocks_direct_sky(WATER_FALLING));
        assert!(!is_block_opaque(LAVA_SOURCE));
        assert!(blocks_direct_sky(LAVA_SOURCE));
        assert!(!is_block_opaque(BLOCK_ID_MAX));
    }

    #[test]
    fn lightmap_brightness_matches_horizon_curve_and_clamps_above_fifteen() {
        assert_eq!(lightmap_brightness(0), 0.0);
        assert_eq!(lightmap_brightness(15), 1.0);
        assert_eq!(lightmap_brightness(20), 1.0);
        assert!((lightmap_brightness(12) - 0.5).abs() < 1e-6);
        let mut prev = -1.0_f32;
        for level in 0..=15 {
            let value = lightmap_brightness(level);
            assert!(value > prev, "strictly increasing at {level}");
            prev = value;
        }
    }

    #[test]
    fn daylight_and_sky_darken_follow_horizon_thresholds() {
        assert!(is_daylight(0));
        assert!(is_daylight(11_999));
        assert!(!is_daylight(12_000));
        assert!(!is_daylight(23_999));

        assert_eq!(sky_darken(0, false), 0);
        assert_eq!(sky_darken(11_999, false), 0);
        assert_eq!(sky_darken(12_000, false), 11);
        assert_eq!(sky_darken(18_000, false), 11);
        assert_eq!(sky_darken(6_000, true), 10);
        assert_eq!(sky_darken(18_000, true), 10);
    }

    #[test]
    fn spawn_surfaces_and_clearance_cover_all_registered_blocks() {
        let valid_monster_surfaces = [
            STONE,
            DIRT,
            GRASS,
            STONE_BRICK,
            COAL_ORE,
            IRON_ORE,
            FURNACE,
            IRON_BLOCK,
            CHEST,
            LIGHT_BLOCK,
            COBBLESTONE,
            SMOOTH_STONE,
            SAND,
            GRAVEL,
            OAK_LOG,
            OAK_PLANKS,
            BRICK,
            WHITE_WOOL,
            ROOF_TILE,
            CLAY,
            SNOW_BLOCK,
            MOSSY_COBBLESTONE,
            WORKBENCH,
            DEEPSLATE,
            COBBLED_DEEPSLATE,
            COPPER_ORE,
            GOLD_ORE,
            REDSTONE_ORE,
            LAPIS_ORE,
            DIAMOND_ORE,
            DEEPSLATE_COAL_ORE,
            DEEPSLATE_IRON_ORE,
            DEEPSLATE_COPPER_ORE,
            DEEPSLATE_GOLD_ORE,
            DEEPSLATE_REDSTONE_ORE,
            DEEPSLATE_LAPIS_ORE,
            DEEPSLATE_DIAMOND_ORE,
        ];
        for id in 0..=BLOCK_ID_MAX {
            assert_eq!(
                is_monster_spawn_surface(id),
                valid_monster_surfaces.contains(&id),
                "monster surface {id}"
            );
            assert_eq!(
                is_animal_spawn_surface(id),
                id == GRASS,
                "animal surface {id}"
            );
            let expected_clearance = matches!(
                id,
                AIR | WHEAT_FIRST..=WHEAT_MATURE
                    | POTATO_FIRST..=POTATO_MATURE
                    | CARROT_FIRST..=CARROT_MATURE
                    | TORCH_STANDING..=TORCH_WALL_NEG_Z
                    | SHORT_GRASS
                    | SNOW_LAYER_1..=SNOW_LAYER_4
                    | SAPLING
            );
            assert_eq!(
                is_valid_mob_spawn_clearance(id),
                expected_clearance,
                "clearance {id}"
            );
        }
        assert!(!is_monster_spawn_surface(BEDROCK));
        assert!(!is_monster_spawn_surface(BARRIER));
        assert!(!is_monster_spawn_surface(GLASS));
        assert!(!is_monster_spawn_surface(LEAVES));
        assert!(!is_monster_spawn_surface(WATER_SOURCE));
        assert!(!is_monster_spawn_surface(LAVA_SOURCE));
        assert!(!is_monster_spawn_surface(FARMLAND_DRY));
        assert!(!is_monster_spawn_surface(DOOR_LOWER_LAST));
        assert!(!is_monster_spawn_surface(DOOR_UPPER));
        assert!(!is_valid_mob_spawn_clearance(WATER_SOURCE));
        assert!(!is_valid_mob_spawn_clearance(LAVA_SOURCE));
        assert!(!is_valid_mob_spawn_clearance(DOOR_UPPER));
    }

    #[test]
    fn monster_darkness_and_animal_brightness_boundaries() {
        assert!(!is_dark_enough_for_monster(0, 1, 11, 31, 7));
        assert!(is_dark_enough_for_monster(0, 0, 0, 0, 0));

        assert!(!is_dark_enough_for_monster(15, 0, 11, 14, 7));
        assert!(is_dark_enough_for_monster(15, 0, 11, 15, 4));
        assert!(!is_dark_enough_for_monster(15, 0, 11, 15, 3));
        assert!(is_dark_enough_for_monster(15, 0, 11, 32 + 15, 8 + 4));

        assert!(!is_dark_enough_for_monster(15, 0, 0, 31, 7));
        assert!(is_dark_enough_for_monster(15, 0, 10, 31, 5));
        assert!(!is_dark_enough_for_monster(15, 0, 10, 31, 4));
        assert!(is_dark_enough_for_monster(4, 0, 11, 4, 0));

        assert!(!is_bright_for_animal(8, 8));
        assert!(is_bright_for_animal(9, 0));
        assert!(is_bright_for_animal(0, 9));
        assert!(is_bright_for_animal(15, 0));
    }
}
