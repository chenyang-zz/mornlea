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
    let params = seeded_params(seed, materials)?;
    if dimension == Dimension::OVERWORLD {
        params.with_overworld(85)
    } else {
        Ok(params)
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
        let blocks = chunk(&p, [120, 96]);
        let at = |i: usize, y: i32| blocks[(y - MIN_Y) as usize * 256 + i];
        assert_eq!((at(11, 68), at(11, 69), at(11, 70)), (4, 85, 0));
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
                    1920 + (i % 16) as i32,
                    y + n as i32 - 29,
                    1536 + (i / 16) as i32,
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
        assert_eq!(counts, [149, 61, 46]);
        assert_eq!(blocks.iter().filter(|&&b| b == 85).count(), 210);
    }

    #[test]
    fn the_same_elevation_can_have_snow_short_grass_or_bare_ground() {
        for (seed, x, z, cover) in [
            (12345, 1922, 1551, 85),
            (12345, 1923, 1551, 84),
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
}
