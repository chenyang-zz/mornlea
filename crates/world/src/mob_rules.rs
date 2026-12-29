//! Shared Horizon 5c0aadc mob optics, sky-darken, and spawn-placement rules.

use domain::blocks::{BlockId, block_id, state_of};

use crate::block_support::{SupportFace, SupportType, is_face_sturdy};
use crate::{is_empty_collision_block, is_lava, is_water};

/// Emitted block-light level for a registered block ID.
pub const fn block_emission(block: u16) -> u8 {
    let Some(state) = state_of(block) else {
        return 0;
    };
    match state.block() {
        BlockId::LightBlock | BlockId::LavaSource => 15,
        BlockId::Torch => 14,
        BlockId::Furnace => match state.lit() {
            Some(true) => 13,
            _ => 0,
        },
        _ => 0,
    }
}

/// Extra block-light attenuation beyond the per-step cost of `1`.
pub const fn block_light_attenuation(block: u16) -> u8 {
    match block_id(block) {
        Some(BlockId::Water) => 1,
        _ => 0,
    }
}

/// Reports whether `block` is an opaque solid cube that blocks light propagation.
pub const fn is_block_opaque(block: u16) -> bool {
    let Some(id) = block_id(block) else {
        return false;
    };
    if id.is_leaves()
        || id.is_sapling()
        || id.is_flower()
        || id.is_mushroom()
        || id.is_double_plant()
        || crate::arch_shapes::is_non_full_arch_block(block)
    {
        return false;
    }
    !matches!(
        id,
        BlockId::Air
            | BlockId::Glass
            | BlockId::Water
            | BlockId::LavaSource
            | BlockId::Wheat
            | BlockId::Potato
            | BlockId::Carrot
            | BlockId::ShortGrass
            | BlockId::Door
            | BlockId::Torch
            | BlockId::Bed
            | BlockId::SnowLayer
            | BlockId::Fern
            | BlockId::SugarCane
            | BlockId::Cactus
    )
}

/// Reports whether `block` interrupts an unobstructed level-15 vertical skylight column.
pub const fn blocks_direct_sky(block: u16) -> bool {
    is_block_opaque(block)
        || match block_id(block) {
            Some(id) => id.is_leaves() || matches!(id, BlockId::Water | BlockId::LavaSource),
            None => false,
        }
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
    matches!(
        block_id(block),
        Some(id)
            if !id.is_leaves()
                && !matches!(
                    id,
                    BlockId::Bedrock
                        | BlockId::Barrier
                        | BlockId::Glass
                        | BlockId::Water
                        | BlockId::LavaSource
                )
    ) && is_face_sturdy(block, SupportFace::Up, SupportType::Full)
}

/// Reports whether `block` is a valid Overworld animal spawn surface.
pub const fn is_animal_spawn_surface(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Grass))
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
        Axis, BARRIER, BEDROCK, BLOCK_ID_MAX, BROWN_MUSHROOM, BlockState, CACTUS, ChestType,
        DANDELION, DOOR_LOWER_LAST, DOOR_UPPER, FARMLAND_DRY, FARMLAND_WET, FERN, GLASS,
        HorizontalFacing, LAVA_SOURCE, LEAVES, LIGHT_BLOCK, MELON, PUMPKIN, STONE, SUGAR_CANE,
        TALL_GRASS_LOWER, WATER_FALLING, WATER_SOURCE, WoodSpecies,
    };

    #[test]
    fn emission_and_attenuation_cover_all_registered_blocks() {
        for id in 0..=BLOCK_ID_MAX {
            let state = state_of(id);
            let expected_emission = match state.map(BlockState::block) {
                Some(BlockId::LightBlock | BlockId::LavaSource) => 15,
                Some(BlockId::Torch) => 14,
                Some(BlockId::Furnace) if state.and_then(BlockState::lit) == Some(true) => 13,
                _ => 0,
            };
            assert_eq!(block_emission(id), expected_emission, "emission {id}");

            let expected_atten = u8::from(block_id(id) == Some(BlockId::Water));
            assert_eq!(
                block_light_attenuation(id),
                expected_atten,
                "attenuation {id}"
            );
        }
        for facing in HorizontalFacing::ALL {
            assert_eq!(block_emission(BlockState::furnace(facing, true).id()), 13);
            assert_eq!(block_emission(BlockState::furnace(facing, false).id()), 0);
        }
    }

    #[test]
    fn opacity_and_direct_sky_blocking_cover_all_registered_blocks() {
        for id in 0..=BLOCK_ID_MAX {
            let kind = block_id(id);
            let transparent = kind.is_none_or(|block| {
                block.is_leaves()
                    || block.is_sapling()
                    || block.is_flower()
                    || block.is_mushroom()
                    || block.is_double_plant()
                    || crate::arch_shapes::is_non_full_arch_block(id)
                    || matches!(
                        block,
                        BlockId::Air
                            | BlockId::Glass
                            | BlockId::Water
                            | BlockId::LavaSource
                            | BlockId::Wheat
                            | BlockId::Potato
                            | BlockId::Carrot
                            | BlockId::ShortGrass
                            | BlockId::Door
                            | BlockId::Torch
                            | BlockId::Bed
                            | BlockId::SnowLayer
                            | BlockId::Fern
                            | BlockId::SugarCane
                            | BlockId::Cactus
                    )
            });
            assert_eq!(is_block_opaque(id), !transparent, "opaque {id}");
            let expected_sky_block = !transparent
                || kind.is_some_and(|block| {
                    block.is_leaves() || matches!(block, BlockId::Water | BlockId::LavaSource)
                });
            assert_eq!(blocks_direct_sky(id), expected_sky_block, "direct sky {id}");
        }
        for species in WoodSpecies::ALL {
            for distance in 1..=7u8 {
                for persistent in [false, true] {
                    let leaf = BlockState::wood_leaves(species, distance, persistent)
                        .expect("leaf")
                        .id();
                    assert!(!is_block_opaque(leaf));
                    assert!(blocks_direct_sky(leaf));
                }
            }
            for axis in Axis::ALL {
                assert!(is_block_opaque(BlockState::wood_log(species, axis).id()));
            }
            assert!(is_block_opaque(species.planks_block().default_state_id()));
            assert!(!is_block_opaque(species.sapling_block().default_state_id()));
            assert!(!blocks_direct_sky(
                species.sapling_block().default_state_id()
            ));
        }
        for facing in HorizontalFacing::ALL {
            for lit in [false, true] {
                assert!(is_block_opaque(BlockState::furnace(facing, lit).id()));
            }
            for chest_type in ChestType::ALL {
                assert!(is_block_opaque(BlockState::chest(facing, chest_type).id()));
            }
        }
        assert!(is_block_opaque(STONE));
        assert!(is_block_opaque(LIGHT_BLOCK));
        assert!(is_block_opaque(FARMLAND_DRY));
        assert!(is_block_opaque(FARMLAND_WET));
        assert!(is_block_opaque(PUMPKIN));
        assert!(is_block_opaque(MELON));
        assert!(!is_block_opaque(CACTUS));
        assert!(!blocks_direct_sky(CACTUS));
        assert!(!is_block_opaque(SUGAR_CANE));
        assert!(!is_block_opaque(DANDELION));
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
        for id in 0..=BLOCK_ID_MAX {
            let kind = block_id(id);
            let expected_monster = kind.is_some_and(|block| {
                block.is_log()
                    || block.is_planks()
                    || matches!(
                        block,
                        BlockId::Stone
                            | BlockId::Dirt
                            | BlockId::Grass
                            | BlockId::StoneBrick
                            | BlockId::CoalOre
                            | BlockId::IronOre
                            | BlockId::Furnace
                            | BlockId::IronBlock
                            | BlockId::Chest
                            | BlockId::LightBlock
                            | BlockId::Cobblestone
                            | BlockId::SmoothStone
                            | BlockId::Sand
                            | BlockId::Gravel
                            | BlockId::Brick
                            | BlockId::WhiteWool
                            | BlockId::RoofTile
                            | BlockId::Clay
                            | BlockId::SnowBlock
                            | BlockId::MossyCobblestone
                            | BlockId::Workbench
                            | BlockId::Deepslate
                            | BlockId::CobbledDeepslate
                            | BlockId::CopperOre
                            | BlockId::GoldOre
                            | BlockId::RedstoneOre
                            | BlockId::LapisOre
                            | BlockId::DiamondOre
                            | BlockId::DeepslateCoalOre
                            | BlockId::DeepslateIronOre
                            | BlockId::DeepslateCopperOre
                            | BlockId::DeepslateGoldOre
                            | BlockId::DeepslateRedstoneOre
                            | BlockId::DeepslateLapisOre
                            | BlockId::DeepslateDiamondOre
                            | BlockId::Pumpkin
                            | BlockId::Melon
                            | BlockId::OakSlab
                            | BlockId::CobblestoneSlab
                            | BlockId::OakStairs
                            | BlockId::CobblestoneStairs
                            | BlockId::OakTrapdoor
                    )
            }) && is_face_sturdy(id, SupportFace::Up, SupportType::Full);
            assert_eq!(
                is_monster_spawn_surface(id),
                expected_monster,
                "monster surface {id}"
            );
            assert_eq!(
                is_animal_spawn_surface(id),
                kind == Some(BlockId::Grass),
                "animal surface {id}"
            );
            let expected_clearance = kind.is_some_and(|block| {
                block.is_sapling()
                    || block.is_flower()
                    || block.is_mushroom()
                    || block.is_double_plant()
                    || matches!(
                        block,
                        BlockId::Air
                            | BlockId::Wheat
                            | BlockId::Potato
                            | BlockId::Carrot
                            | BlockId::Torch
                            | BlockId::ShortGrass
                            | BlockId::SnowLayer
                            | BlockId::Fern
                            | BlockId::SugarCane
                    )
            });
            assert_eq!(
                is_valid_mob_spawn_clearance(id),
                expected_clearance,
                "clearance {id}"
            );
        }
        for species in WoodSpecies::ALL {
            for axis in Axis::ALL {
                assert!(is_monster_spawn_surface(
                    BlockState::wood_log(species, axis).id()
                ));
            }
            assert!(is_monster_spawn_surface(
                species.planks_block().default_state_id()
            ));
            assert!(!is_monster_spawn_surface(
                species.leaves_block().default_state_id()
            ));
            assert!(!is_monster_spawn_surface(
                species.sapling_block().default_state_id()
            ));
            assert!(is_valid_mob_spawn_clearance(
                species.sapling_block().default_state_id()
            ));
        }
        assert!(is_monster_spawn_surface(PUMPKIN));
        assert!(is_monster_spawn_surface(MELON));
        assert!(!is_monster_spawn_surface(CACTUS));
        assert!(!is_valid_mob_spawn_clearance(CACTUS));
        assert!(is_valid_mob_spawn_clearance(DANDELION));
        assert!(is_valid_mob_spawn_clearance(FERN));
        assert!(is_valid_mob_spawn_clearance(TALL_GRASS_LOWER));
        assert!(is_valid_mob_spawn_clearance(SUGAR_CANE));
        assert!(is_valid_mob_spawn_clearance(BROWN_MUSHROOM));
        for facing in HorizontalFacing::ALL {
            for lit in [false, true] {
                assert!(is_monster_spawn_surface(
                    BlockState::furnace(facing, lit).id()
                ));
            }
            for chest_type in ChestType::ALL {
                assert!(is_monster_spawn_surface(
                    BlockState::chest(facing, chest_type).id()
                ));
            }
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
