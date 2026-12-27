//! Common domain-to-kernel inputs for world generation, support rules, fluids, and collision.
//!
//! Converts `domain` values into inputs shared by authority and prediction. Keep sessions,
//! persistence, and protocol framing out of this crate.

#![forbid(unsafe_code)]

use domain::Dimension;
use domain::blocks::{
    AIR, BED_FOOT_SOUTH, BED_HEAD_EAST, BEDROCK, CARROT_MATURE, CLAY, COAL_ORE, COPPER_ORE,
    DEEPSLATE, DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE,
    DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, DIRT,
    DOOR_LOWER_FIRST, DOOR_LOWER_LAST, DOOR_UPPER, FARMLAND_DRY, FARMLAND_WET, GOLD_ORE, GRASS,
    GRAVEL, IRON_ORE, LAPIS_ORE, LAVA_SOURCE, LEAVES, OAK_LOG, POTATO_FIRST, REDSTONE_ORE, SAND,
    SAPLING, SHORT_GRASS, SNOW_BLOCK, SNOW_LAYER_1, SNOW_LAYER_3, SNOW_LAYER_4, STONE,
    TORCH_STANDING, TORCH_WALL_NEG_Z, WATER_LEVEL_7, WATER_SOURCE, WHEAT_FIRST, WHEAT_MATURE,
};
use engine::native::contracts::{
    CollisionBox, KernelError, Materials, OverworldUnderground, WorldgenParams,
};
use engine::native::worldgen::seeded_params;

pub mod block_support;
pub mod fluid_rules;
pub mod mob_rules;
pub mod ray_shapes;

#[cfg(test)]
mod overworld_tests;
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
            params.with_overworld(SNOW_LAYER_1, lava, underground)
        }
        Dimension::DEPTHS => Ok(params.with_depths()),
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
    use domain::{MAX_Y, MIN_Y};
    use engine::native::{
        contracts::world::{ProbeOp, ProbeQuery, ProbeValue, WorldgenOp},
        world_probe::NativeWorldProbe,
        worldgen::NativeWorldgen,
    };

    fn chunk(p: &WorldgenParams, at: [i32; 2]) -> Vec<u16> {
        let mut blocks = vec![0; ((MAX_Y - MIN_Y) * 256) as usize];
        NativeWorldgen.generate_chunk(p, at, &mut blocks).unwrap();
        blocks
    }

    #[test]
    fn overworld_separates_ocean_floor_from_water_and_high_ground() {
        let p = worldgen_params(12345, Dimension::OVERWORLD, true).unwrap();
        let ocean = chunk(&p, [0, 0]);
        let dry = chunk(
            &worldgen_params(12345, Dimension::OVERWORLD, false).unwrap(),
            [0, 0],
        );
        let mountains = chunk(&p, [-16, 16]);
        let sea = (62 - MIN_Y) as usize * 256;
        for i in 0..256 {
            assert_eq!((ocean[sea + i], ocean[sea + 256 + i]), (27, 0));
            assert_eq!(dry[sea + i], 0);
            assert_ne!(mountains[(80 - MIN_Y) as usize * 256 + i], 0);
        }
        let mut probe = [ProbeValue::default(); 2];
        NativeWorldProbe
            .probe(
                &p,
                &[
                    ProbeQuery::Height { x: 0, z: 0 },
                    ProbeQuery::Base {
                        position: [0, 62, 0],
                    },
                ],
                &mut probe,
            )
            .unwrap();
        let ProbeValue::Height(floor) = probe[0] else {
            panic!("missing height")
        };
        assert!(floor < 62);
        assert_eq!(probe[1], ProbeValue::Block(27));
        let floor = (floor - MIN_Y) as usize * 256;
        assert_eq!(ocean[floor], dry[floor]);
        assert!(!matches!(dry[floor], 0 | 27));
        assert_eq!((dry[floor + 256], ocean[floor + 256]), (0, 27));
    }

    #[test]
    fn overworld_snow_lands_on_exposed_ground_and_crowns_after_vegetation() {
        let p = worldgen_params(12345, Dimension::OVERWORLD, true).unwrap();
        for ([cx, cz], expected) in [([120, 96], [252, 0, 4]), ([40, 40], [114, 141, 1])] {
            let blocks = chunk(&p, [cx, cz]);
            let at = |i: usize, y: i32| blocks[(y - MIN_Y) as usize * 256 + i];
            let mut counts = [0usize; 3];
            for i in 0..256 {
                let y = (MIN_Y..MAX_Y).rev().find(|&y| at(i, y) != 0).unwrap();
                match (at(i, y), at(i, y - 1)) {
                    (85, 4) => counts[0] += 1,
                    (85, 19) => counts[1] += 1,
                    (84, 4) => counts[2] += 1,
                    pair => panic!("column {i} at {y} has {pair:?}"),
                }
                let queries: [_; 32] = std::array::from_fn(|n| ProbeQuery::Base {
                    position: [
                        cx * 16 + (i % 16) as i32,
                        y + n as i32 - 29,
                        cz * 16 + (i / 16) as i32,
                    ],
                });
                let mut values = [ProbeValue::default(); 32];
                NativeWorldProbe.probe(&p, &queries, &mut values).unwrap();
                for (n, value) in values.into_iter().enumerate() {
                    assert_eq!(
                        value,
                        ProbeValue::Block(at(i, y + n as i32 - 29)),
                        "column {i} at index {n}"
                    );
                }
            }
            assert_eq!(counts, expected, "{cx} {cz}");
            assert_eq!(
                blocks.iter().filter(|&&b| b == 85).count(),
                counts[0] + counts[1]
            );
        }
    }

    #[test]
    fn overworld_forest_crosses_negative_chunk_edges_in_either_order() {
        let p = worldgen_params(12345, Dimension::OVERWORLD, true).unwrap();
        let west = chunk(&p, [-17, 16]);
        let east = chunk(&p, [-16, 16]);
        let other = worldgen_params(42, Dimension::OVERWORLD, true).unwrap();
        assert_ne!(west, chunk(&other, [-17, 16]));
        assert_eq!(east, chunk(&p, [-16, 16]));
        assert_eq!(west, chunk(&p, [-17, 16]));

        let mut leaf_tops = 0;
        let mut rock = 0;
        for i in 0..256 {
            let top = east[i..]
                .iter()
                .step_by(256)
                .rev()
                .find(|&&b| b != 0)
                .unwrap();
            leaf_tops += usize::from(*top == 19);
            rock += usize::from(*top == 2);
        }
        assert!((80..=160).contains(&leaf_tops));
        assert!(rock > 0);

        let mut crosses = false;
        for z in 0..16 {
            for y in 85..125 {
                let i = (y - MIN_Y) as usize * 256 + z * 16;
                let pair = [west[i + 15], east[i]];
                crosses |= pair == [19, 19];
                let queries = [-257, -256].map(|x| ProbeQuery::Base {
                    position: [x, y, 256 + z as i32],
                });
                let mut values = [ProbeValue::default(); 2];
                NativeWorldProbe.probe(&p, &queries, &mut values).unwrap();
                assert_eq!(values, pair.map(ProbeValue::Block));
            }
        }
        assert!(crosses);
    }

    #[test]
    fn overworld_dry_temperate_forests_and_plains_have_different_cover() {
        let p = worldgen_params(-617, Dimension::OVERWORLD, true).unwrap();
        let forest = chunk(&p, [77, 15]);
        let plain = chunk(&p, [-48, 25]);
        let grass = |blocks: &[u16]| blocks.iter().filter(|&&b| b == 84).count();
        assert!(forest.contains(&17) && forest.contains(&19));
        assert!(!plain.contains(&17) && !plain.contains(&19));
        assert!(grass(&forest) > 0);
        assert!(grass(&plain) > grass(&forest));
    }

    #[test]
    fn the_same_elevation_can_have_snow_short_grass_or_bare_ground() {
        for (seed, x, z, cover) in [
            (12345, 1922, 1551, 85),
            (12345, 1924, 1551, 84),
            (42, -347, -322, 0),
        ] {
            let p = worldgen_params(seed, Dimension::OVERWORLD, true).unwrap();
            let blocks = chunk(&p, [x >> 4, z >> 4]);
            let surface = (69 - MIN_Y) as usize * 256 + ((z & 15) * 16 + (x & 15)) as usize;
            assert_eq!(blocks[surface], 4);
            assert_eq!(blocks[surface + 256], cover);
        }
    }

    #[test]
    fn distant_snow_tints_existing_ground_and_leaves_the_sea_alone() {
        use engine::native::{
            contracts::world::{LodFace, LodOp, LodQuad, LodRequest, LodScratch, LodStep},
            lod::NativeLod,
        };
        let params = worldgen_params(12345, Dimension::OVERWORLD, true).unwrap();
        let mut scratch = LodScratch::try_new().unwrap();
        let mut out = vec![LodQuad::default(); 3136];
        let mut tops = |tile: [i32; 2], origin: [i32; 2], step| {
            let request = LodRequest {
                params: &params,
                tile,
                step,
            };
            let n = NativeLod.build(&request, &mut scratch, &mut out).unwrap();
            out[..n]
                .iter()
                .filter(|q| {
                    q.face() == LodFace::Top
                        && q.x() < origin[0] + 16
                        && q.z() < origin[1] + 16
                        && q.x() + i32::from(q.w()) > origin[0]
                        && q.z() + i32::from(q.d()) > origin[1]
                })
                .copied()
                .collect::<Vec<_>>()
        };
        for step in [LodStep::Two, LodStep::Four, LodStep::Eight] {
            let snow = tops([30, 24], [1920, 1536], step);
            assert!(snow.iter().any(|q| q.material() == 25));
            let water = tops([0, 0], [0, 0], step);
            assert!(!water.is_empty());
            assert!(water.iter().all(|q| q.material() == 27 && q.y() == 62));
        }
    }

    #[test]
    fn snow_cannot_rest_on_water_and_does_not_change_the_depths() {
        let p = worldgen_params(12345, Dimension::OVERWORLD, true).unwrap();
        let ocean = chunk(&p, [0, 0]);
        assert!(!ocean.contains(&85));
        let sea = (62 - MIN_Y) as usize * 256;
        assert!(ocean[sea..sea + 256].iter().all(|&b| b == 27));
        let depths = worldgen_params(12345, Dimension::DEPTHS, true).unwrap();
        assert!(!chunk(&depths, [120, 96]).contains(&85));
    }

    #[test]
    fn depths_generates_enclosed_caverns_with_ores_and_ignores_fluid_flag() {
        let overworld = worldgen_params(42, Dimension::OVERWORLD, true).unwrap();
        let wet = worldgen_params(42, Dimension::DEPTHS, true).unwrap();
        let dry = worldgen_params(42, Dimension::DEPTHS, false).unwrap();
        let sample = chunk(&wet, [0, 0]);
        assert_eq!(sample, chunk(&dry, [0, 0]));
        assert_ne!(sample, chunk(&overworld, [0, 0]));

        let mut coal = 0usize;
        let mut iron = 0usize;
        let mut air = 0usize;
        for (cx, cz) in [(0, 0), (1, 0), (0, 1), (-1, -1)] {
            let blocks = chunk(&wet, [cx, cz]);
            for lz in 0..16 {
                for lx in 0..16 {
                    assert_eq!(blocks[lz * 16 + lx], BEDROCK);
                    for y in 127..MAX_Y {
                        assert_eq!(blocks[(y - MIN_Y) as usize * 256 + lz * 16 + lx], BEDROCK);
                    }
                }
            }
            for &b in &blocks {
                assert!(
                    matches!(b, AIR | STONE | BEDROCK | COAL_ORE | IRON_ORE),
                    "unexpected depths block {b}"
                );
                coal += usize::from(b == COAL_ORE);
                iron += usize::from(b == IRON_ORE);
                air += usize::from(b == AIR);
            }
        }
        assert!(
            air > 0 && coal > 0 && iron > 0,
            "air={air} coal={coal} iron={iron}"
        );

        let mut out = [ProbeValue::default(); 3];
        let queries = [
            ProbeQuery::Height { x: 4, z: 7 },
            ProbeQuery::Base {
                position: [4, -64, 7],
            },
            ProbeQuery::Base {
                position: [4, 200, 7],
            },
        ];
        NativeWorldProbe.probe(&wet, &queries, &mut out).unwrap();
        assert_eq!(
            out,
            [
                ProbeValue::Height(MAX_Y - 1),
                ProbeValue::Block(BEDROCK),
                ProbeValue::Block(BEDROCK),
            ]
        );
    }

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
