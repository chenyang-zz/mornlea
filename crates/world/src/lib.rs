//! Common domain-to-kernel inputs for world generation, support rules, fluids, and collision.
//!
//! Converts `domain` values into inputs shared by authority and prediction. Keep sessions,
//! persistence, and protocol framing out of this crate.

#![forbid(unsafe_code)]

use domain::blocks::{
    ACACIA_LEAVES, ACACIA_LOG, AIR, ALLIUM, AZURE_BLUET, BEDROCK, BIRCH_LEAVES, BIRCH_LOG,
    BLUE_ORCHID, BROWN_MUSHROOM, BlockId, BlockState, CACTUS, CLAY, COAL_ORE, COPPER_ORE,
    CORNFLOWER, DANDELION, DEEPSLATE, DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE,
    DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE, DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE,
    DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, DIRT, FERN, GOLD_ORE, GRASS, GRAVEL, IRON_ORE,
    JUNGLE_LEAVES, JUNGLE_LOG, LAPIS_ORE, LARGE_FERN_LOWER, LARGE_FERN_UPPER, LAVA_SOURCE, LEAVES,
    LILY_OF_THE_VALLEY, MELON, OAK_LOG, OXEYE_DAISY, POPPY, PUMPKIN, RED_MUSHROOM, REDSTONE_ORE,
    SAND, SANDSTONE, SHORT_GRASS, SNOW_BLOCK, SNOW_LAYER_1, SPRUCE_LEAVES, SPRUCE_LOG, STONE,
    SUGAR_CANE, TALL_GRASS_LOWER, TALL_GRASS_UPPER, WATER_SOURCE, WoodSpecies, block_id, state_of,
};
use domain::{BiomeId, Dimension, WorldPreset};
use engine::native::contracts::{
    CollisionBox, KernelError, LeafDistancePalette, Materials, OverworldBiomes,
    OverworldUnderground, OverworldVegetation, WorldgenParams,
};
use engine::native::worldgen::seeded_params;

pub mod arch_shapes;
pub mod biomes;
pub mod block_support;
pub mod explosion_rules;
pub mod fire_rules;
pub mod fluid_rules;
pub mod gravity_rules;
pub mod mob_rules;
pub mod ray_shapes;

#[cfg(test)]
mod overworld_tests;
pub use arch_shapes::{
    arch_collision_boxes, block_mesh_sub_boxes, compute_fence_connections,
    compute_fence_gate_in_wall, compute_pane_connections, compute_stair_shape, compute_wall_state,
    is_climbable_at, is_non_full_arch_block,
};
pub use biomes::{
    BiomePrecipitation, BiomeProfile, HostileSpawnWeight, PassiveSpawnWeight,
    biome_precipitation_at, biome_profile, biome_temperature_offset_c, select_hostile_spawn,
    select_passive_spawn,
};
pub use block_support::{
    SnowSupport, SupportFace, SupportType, TorchAttachment, blocks_cactus_neighbor, door_slab_face,
    farmland_survives_under, grass_survives_under, is_core_random_tick_block, is_face_sturdy,
    is_snow_canopy_block, is_snow_ground_block, ladder_attachment, lantern_attachment,
    snow_support, supports_cactus_base, supports_carpet, supports_crop, supports_ground_flora,
    supports_mushroom, supports_sapling, supports_short_grass, supports_standing_sign,
    supports_sugar_cane_base, supports_wall_sign, torch_attachment, wall_sign_attachment,
};
pub use explosion_rules::{
    BlockInteraction, EXPLOSION_RAY_COUNT, FLUID_BLAST_RESISTANCE, INDESTRUCTIBLE_BLAST_RESISTANCE,
    RAY_AIR_STEP_DECAY, RAY_STEP_LENGTH, block_blast_resistance, explosion_damage,
    explosion_impact, explosion_knockback, explosion_ray_steps, ray_step_attenuation,
};
pub use fire_rules::{
    Flammability, flammability, has_flammable_neighbor, is_increased_fire_burnout_biome,
    is_infiniburn_base, is_soul_fire_base, resolve_fire_block, resolve_fire_block_with_age,
    supports_fire, supports_soul_fire,
};
pub use fluid_rules::{
    LAVA_FALLING_BLOCK, LAVA_LEVEL_7_BLOCK, LAVA_SOURCE_BLOCK, WATER_FALLING_BLOCK,
    WATER_LEVEL_7_BLOCK, WATER_SOURCE_BLOCK, block_fluid_info, blocks_fluid_flow,
    blocks_lava_fire_spread, fluid_camera_height_at, fluid_delay_ticks, fluid_height_at,
    fluid_own_height, fluid_state_to_block, is_fluid_solid_wall_face, is_fluid_washable,
    is_lava_flammable, lava_reaction_block, water_cell_info,
};
pub use gravity_rules::{
    GravityKind, anvil_placement_facing, can_falling_replace, concrete_solid_block,
    falling_hurt_per_distance, gravity_fall_delay, gravity_kind, is_free_for_falling,
    is_gravity_block, is_water_solidifier, pointed_dripstone_can_survive,
    pointed_dripstone_thickness, wear_anvil_state,
};
pub use mob_rules::{
    block_emission, block_light_attenuation, blocks_direct_sky, is_animal_spawn_surface,
    is_block_opaque, is_bright_for_animal, is_dark_enough_for_monster, is_daylight,
    is_monster_spawn_surface, is_valid_mob_spawn_clearance, light_optical_table,
    light_properties_differ, lightmap_brightness, sky_darken,
};
pub use ray_shapes::{
    block_ray_shape, fluid_ray_shape, is_fluid, is_fluid_source, is_lava, is_lava_source, is_water,
    is_water_source,
};

pub const THICK_SNOW_SPEED_MULTIPLIER: f32 = 0.7;

pub const fn is_thick_snow(block: u16) -> bool {
    match state_of(block) {
        Some(state) => matches!(state.snow_layers(), Some(3 | 4)),
        None => false,
    }
}

pub fn worldgen_params(
    seed: i64,
    preset: WorldPreset,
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
        Dimension::OVERWORLD if preset == WorldPreset::Flat => {
            Ok(params.with_flat(BiomeId::PLAINS.get()))
        }
        Dimension::OVERWORLD => {
            let lava = if fluid_enabled { LAVA_SOURCE } else { AIR };
            let underground = OverworldUnderground {
                deepslate: DEEPSLATE,
                sandstone: SANDSTONE,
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
                jungle: BiomeId::JUNGLE.get(),
                savanna: BiomeId::SAVANNA.get(),
            };
            let vegetation = OverworldVegetation {
                birch_log: BIRCH_LOG,
                spruce_log: SPRUCE_LOG,
                jungle_log: JUNGLE_LOG,
                acacia_log: ACACIA_LOG,
                birch_leaves: BIRCH_LEAVES,
                spruce_leaves: SPRUCE_LEAVES,
                jungle_leaves: JUNGLE_LEAVES,
                acacia_leaves: ACACIA_LEAVES,
                dandelion: DANDELION,
                poppy: POPPY,
                blue_orchid: BLUE_ORCHID,
                allium: ALLIUM,
                azure_bluet: AZURE_BLUET,
                oxeye_daisy: OXEYE_DAISY,
                cornflower: CORNFLOWER,
                lily_of_the_valley: LILY_OF_THE_VALLEY,
                fern: FERN,
                tall_grass_lower: TALL_GRASS_LOWER,
                tall_grass_upper: TALL_GRASS_UPPER,
                large_fern_lower: LARGE_FERN_LOWER,
                large_fern_upper: LARGE_FERN_UPPER,
                sugar_cane: SUGAR_CANE,
                cactus: CACTUS,
                brown_mushroom: BROWN_MUSHROOM,
                red_mushroom: RED_MUSHROOM,
                pumpkin: PUMPKIN,
                melon: MELON,
            };
            let leaf_ids = |species: WoodSpecies| -> [u16; 7] {
                std::array::from_fn(|index| {
                    BlockState::wood_leaves(species, (index + 1) as u8, false)
                        .expect("valid leaf distance")
                        .id()
                })
            };
            let leaf_distances = LeafDistancePalette {
                oak: leaf_ids(WoodSpecies::Oak),
                birch: leaf_ids(WoodSpecies::Birch),
                spruce: leaf_ids(WoodSpecies::Spruce),
                jungle: leaf_ids(WoodSpecies::Jungle),
                acacia: leaf_ids(WoodSpecies::Acacia),
            };
            params
                .with_overworld(SNOW_LAYER_1, lava, underground, biomes, vegetation)?
                .with_leaf_distances(leaf_distances)
        }
        Dimension::DEPTHS => Ok(params.with_depths(BiomeId::DEPTHS.get())),
        _ => Ok(params),
    }
}

/// Returns `true` only when `block` never collides under any neighbor state.
pub const fn is_empty_collision_block(block: u16) -> bool {
    let Some(id) = block_id(block) else {
        return false;
    };
    matches!(
        id,
        BlockId::Air
            | BlockId::Water
            | BlockId::Lava
            | BlockId::Fire
            | BlockId::SoulFire
            | BlockId::Wheat
            | BlockId::Potato
            | BlockId::Carrot
            | BlockId::Torch
            | BlockId::RedstoneTorch
            | BlockId::SoulTorch
            | BlockId::ShortGrass
            | BlockId::SnowLayer
            | BlockId::Fern
            | BlockId::SugarCane
            | BlockId::OakSign
            | BlockId::OakWallSign
    ) || id.is_sapling()
        || id.is_flower()
        || id.is_mushroom()
        || id.is_double_plant()
}

/// Returns the authoritative collision boxes for any block ID, including multi-box
/// architectural components.
pub fn block_collision_boxes(
    block: u16,
) -> engine::native::contracts::collision::CellBoxes<'static> {
    if let Some(arch) = arch_shapes::arch_collision_boxes(block) {
        return arch;
    }
    match block_collision_box(block) {
        Some(bounds) => engine::native::contracts::collision::CellBoxes::One(bounds),
        None => engine::native::contracts::collision::CellBoxes::Empty,
    }
}

/// Returns the authoritative collision box for a single-box block ID, or the union
/// bounding box for multi-box architectural blocks. Snow layers and open fence gates
/// keep an empty collision box.
pub fn block_collision_box(block: u16) -> Option<CollisionBox> {
    if let Some(arch) = arch_shapes::arch_collision_boxes(block) {
        return match arch {
            engine::native::contracts::collision::CellBoxes::Empty
            | engine::native::contracts::collision::CellBoxes::Unloaded => None,
            engine::native::contracts::collision::CellBoxes::One(b) => Some(b),
            engine::native::contracts::collision::CellBoxes::Slice(boxes) => {
                let mut minimum = boxes[0].minimum.map(f64::from);
                let mut maximum = boxes[0].maximum.map(f64::from);
                for b in &boxes[1..] {
                    for axis in 0..3 {
                        minimum[axis] = minimum[axis].min(f64::from(b.minimum[axis]));
                        maximum[axis] = maximum[axis].max(f64::from(b.maximum[axis]));
                    }
                }
                Some(CollisionBox::new(minimum, maximum))
            }
        };
    }
    if is_empty_collision_block(block) {
        return None;
    }
    let Some(state) = state_of(block) else {
        return Some(CollisionBox::UNIT);
    };
    let id = state.block();
    if id.is_bed() {
        return Some(CollisionBox::new(
            [0.0, 0.0, 0.0],
            [1.0, 9.0 * ray_shapes::PX, 1.0],
        ));
    }
    match id {
        BlockId::Farmland => Some(CollisionBox::new(
            [0.0, 0.0, 0.0],
            [1.0, 15.0 * ray_shapes::PX, 1.0],
        )),
        BlockId::Cactus => Some(CollisionBox::new(
            [ray_shapes::PX, 0.0, ray_shapes::PX],
            [15.0 * ray_shapes::PX, 1.0, 15.0 * ray_shapes::PX],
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
            Axis, BLOCK_ID_MAX, BlockState, ChestType, DOOR_UPPER, DoorHalf, DoorHinge,
            HorizontalFacing, PlantHalf, SAPLING, WoodSpecies,
        };
        use engine::native::contracts::raycast::{RayBlockMode, RayBox, RayShape};

        for id in 0..=BLOCK_ID_MAX {
            let boxes = block_collision_boxes(id);
            let expected_ray = match boxes {
                engine::native::contracts::collision::CellBoxes::Empty
                | engine::native::contracts::collision::CellBoxes::Unloaded => RayShape::Empty,
                engine::native::contracts::collision::CellBoxes::One(col) => {
                    RayShape::Box(RayBox::new(col.minimum, col.maximum))
                }
                engine::native::contracts::collision::CellBoxes::Slice(slice) => {
                    let actual = ray_shapes::block_ray_shape(id, RayBlockMode::Collider);
                    let RayShape::Boxes(rboxes) = actual else {
                        panic!("expected RayShape::Boxes for multi-box id {id}, got {actual:?}");
                    };
                    assert_eq!(rboxes.len(), slice.len(), "box count mismatch for id {id}");
                    for (r, a) in rboxes.iter().zip(slice.iter()) {
                        assert_eq!(r.min, a.minimum.map(f64::from), "min mismatch for id {id}");
                        assert_eq!(r.max, a.maximum.map(f64::from), "max mismatch for id {id}");
                    }
                    continue;
                }
            };
            if !is_non_full_arch_block(id) {
                assert_eq!(
                    is_empty_collision_block(id),
                    matches!(
                        boxes,
                        engine::native::contracts::collision::CellBoxes::Empty
                    ),
                    "id {id}"
                );
            }
            assert_eq!(
                ray_shapes::block_ray_shape(id, RayBlockMode::Collider),
                expected_ray,
                "collider ray parity for id {id}"
            );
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
        let expected_cactus = CollisionBox::new(
            [1.0 / 16.0, 0.0, 1.0 / 16.0],
            [15.0 / 16.0, 1.0, 15.0 / 16.0],
        );
        for age in 0..=15u8 {
            let cactus = BlockState::cactus(age).expect("cactus").id();
            assert!(!is_empty_collision_block(cactus));
            assert_eq!(block_collision_box(cactus), Some(expected_cactus));
            let cane = BlockState::sugar_cane(age).expect("sugar cane").id();
            assert!(is_empty_collision_block(cane));
            assert_eq!(block_collision_box(cane), None);
        }
        for species in WoodSpecies::ALL {
            for axis in Axis::ALL {
                let log = BlockState::wood_log(species, axis).id();
                assert!(!is_empty_collision_block(log));
                assert_eq!(block_collision_box(log), Some(CollisionBox::UNIT));
            }
            let planks = species.planks_block().default_state_id();
            assert_eq!(block_collision_box(planks), Some(CollisionBox::UNIT));
            let leaves = BlockState::wood_leaves(species, 1, false)
                .expect("leaves")
                .id();
            assert_eq!(block_collision_box(leaves), Some(CollisionBox::UNIT));
            let sapling = species.sapling_block().default_state_id();
            assert!(is_empty_collision_block(sapling));
            assert_eq!(block_collision_box(sapling), None);
        }
        for empty_flora in [
            DANDELION,
            POPPY,
            BLUE_ORCHID,
            ALLIUM,
            AZURE_BLUET,
            OXEYE_DAISY,
            CORNFLOWER,
            LILY_OF_THE_VALLEY,
            FERN,
            BlockState::tall_grass(PlantHalf::Lower).id(),
            BlockState::tall_grass(PlantHalf::Upper).id(),
            BlockState::large_fern(PlantHalf::Lower).id(),
            BlockState::large_fern(PlantHalf::Upper).id(),
            BROWN_MUSHROOM,
            RED_MUSHROOM,
        ] {
            assert!(is_empty_collision_block(empty_flora));
            assert_eq!(block_collision_box(empty_flora), None);
        }
        for solid in [PUMPKIN, MELON] {
            assert!(!is_empty_collision_block(solid));
            assert_eq!(block_collision_box(solid), Some(CollisionBox::UNIT));
        }
        let single_chest = BlockState::chest(HorizontalFacing::North, ChestType::Single);
        let wl_chest = single_chest.with_waterlogged(true).unwrap();
        let expected_chest = CollisionBox::new(
            [1.0 / 16.0, 0.0, 1.0 / 16.0],
            [15.0 / 16.0, 14.0 / 16.0, 15.0 / 16.0],
        );
        assert_eq!(block_collision_box(single_chest.id()), Some(expected_chest));
        assert_eq!(block_collision_box(wl_chest.id()), Some(expected_chest));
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
        assert_eq!(block_collision_box(domain::blocks::LAVA_FALLING), None);
        assert!(is_empty_collision_block(domain::blocks::LAVA_FALLING));
        assert_eq!(block_collision_box(domain::blocks::FIRE), None);
        assert!(is_empty_collision_block(domain::blocks::FIRE));
        for age in 0..=15u8 {
            let aged_fire = BlockState::fire(age).expect("fire age").id();
            assert_eq!(block_collision_box(aged_fire), None);
            assert!(is_empty_collision_block(aged_fire));
        }
        assert_eq!(block_collision_box(domain::blocks::SOUL_FIRE), None);
        assert!(is_empty_collision_block(domain::blocks::SOUL_FIRE));
        for solid in [
            domain::blocks::OBSIDIAN,
            domain::blocks::BASALT,
            domain::blocks::SOUL_SOIL,
            domain::blocks::BLUE_ICE,
            domain::blocks::NETHERRACK,
            domain::blocks::TNT,
            domain::blocks::SEA_LANTERN,
            domain::blocks::JACK_O_LANTERN,
            domain::blocks::REDSTONE_LAMP,
            domain::blocks::SHROOMLIGHT,
            domain::blocks::MAGMA_BLOCK,
            domain::blocks::CRYING_OBSIDIAN,
        ] {
            assert!(!is_empty_collision_block(solid));
            assert_eq!(block_collision_box(solid), Some(CollisionBox::UNIT));
        }
        for torch in [domain::blocks::REDSTONE_TORCH, domain::blocks::SOUL_TORCH] {
            assert!(is_empty_collision_block(torch));
            assert_eq!(block_collision_box(torch), None);
        }
        assert_eq!(block_collision_box(BLOCK_ID_MAX), Some(CollisionBox::UNIT));
    }
}
