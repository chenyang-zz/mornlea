//! Common domain-to-kernel inputs for authority and prediction.
#![forbid(unsafe_code)]

use domain::{Dimension, mining};
use engine::native::contracts::{
    Aabb, CollisionBox, CollisionCell, KernelError, Materials, WorldgenParams,
};
use engine::native::worldgen::seeded_params;

pub mod ray_shapes;
pub use ray_shapes::{block_ray_shape, fluid_ray_shape, is_water, is_water_source};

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
    let params = seeded_params(seed, materials)?;
    if dimension == Dimension::OVERWORLD {
        params.with_overworld(85)
    } else {
        Ok(params)
    }
}

/// Returns `true` only when `block` never collides under any neighbor state.
/// `DOOR_UPPER` (70) depends on the lower block and therefore returns `false`.
pub const fn is_empty_collision_block(block: u16) -> bool {
    matches!(
        block,
        0 | 27..=34 | 37..=44 | 46..=61 | 71..=75 | 84..=89
    )
}

/// Returns the authoritative collision box for a block ID.
/// `below` is queried lazily only for `DOOR_UPPER` (70); snow layers stay empty.
pub fn block_collision_box(
    block: u16,
    below: impl FnOnce() -> Option<u16>,
) -> Option<CollisionBox> {
    match block {
        0 | 27..=34 | 37..=44 | 46..=61 | 71..=75 | 84..=89 => None,
        35..=36 => Some(CollisionBox::new(
            [0.0, 0.0, 0.0],
            [1.0, 15.0 * ray_shapes::PX, 1.0],
        )),
        76..=83 => Some(CollisionBox::new(
            [0.0, 0.0, 0.0],
            [1.0, 9.0 * ray_shapes::PX, 1.0],
        )),
        62..=69 => {
            let b = ray_shapes::door_lower_box(block);
            Some(CollisionBox::new(b.min, b.max))
        }
        70 => match below() {
            Some(lower) if (62..=69).contains(&lower) => {
                let b = ray_shapes::door_lower_box(lower);
                Some(CollisionBox::new(b.min, b.max))
            }
            _ => None,
        },
        _ => Some(CollisionBox::UNIT),
    }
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
    fn block_collision_boxes_align_door_upper_and_preserve_empty_snow() {
        let called = std::cell::Cell::new(false);
        for id in 0..90u16 {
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
        }
        assert_eq!(block_collision_box(90, || None), Some(CollisionBox::UNIT));
    }
}
