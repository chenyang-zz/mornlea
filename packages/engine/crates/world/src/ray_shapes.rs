use crate::block_support::{SupportFace, door_lower_slab_face};
use domain::blocks::{WATER_LEVEL_7, WATER_SOURCE};
use engine::native::contracts::raycast::{RayBlockMode, RayBox, RayFluidMode, RayShape};

pub(crate) const PX: f64 = 1.0 / 16.0;

pub const fn is_water(block: u16) -> bool {
    matches!(block, WATER_SOURCE..=WATER_LEVEL_7)
}

pub const fn is_water_source(block: u16) -> bool {
    block == WATER_SOURCE
}

pub(crate) fn door_lower_box(block: u16) -> RayBox {
    let thin = 3.0 * PX;
    let wide = 1.0 - thin;
    let (min, max) = match door_lower_slab_face(block) {
        Some(SupportFace::South) => ([0.0, 0.0, wide], [1.0, 1.0, 1.0]),
        Some(SupportFace::West) => ([0.0, 0.0, 0.0], [thin, 1.0, 1.0]),
        Some(SupportFace::North) => ([0.0, 0.0, 0.0], [1.0, 1.0, thin]),
        _ => ([wide, 0.0, 0.0], [1.0, 1.0, 1.0]),
    };
    RayBox::new(min, max)
}

/// Returns the ray-clipping shape for a block ID and mode.
/// `below` is queried lazily only for `DOOR_UPPER`.
pub fn block_ray_shape(
    block: u16,
    mode: RayBlockMode,
    below: impl FnOnce() -> Option<u16>,
) -> RayShape {
    match block {
        0 | 27..=34 => RayShape::Empty,
        35..=36 => RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 15.0 * PX, 1.0])),
        76..=83 => RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 9.0 * PX, 1.0])),
        62..=69 => RayShape::Box(door_lower_box(block)),
        70 => match below() {
            Some(lower) if (62..=69).contains(&lower) => RayShape::Box(door_lower_box(lower)),
            _ if mode == RayBlockMode::Outline => RayShape::Box(RayBox::UNIT),
            _ => RayShape::Empty,
        },
        71..=75 => {
            if mode != RayBlockMode::Outline {
                return RayShape::Empty;
            }
            let (min, max) = match block {
                71 => ([6.0 * PX, 0.0, 6.0 * PX], [10.0 * PX, 10.0 * PX, 10.0 * PX]),
                72 => ([0.0, 3.0 * PX, 5.5 * PX], [5.0 * PX, 13.0 * PX, 10.5 * PX]),
                73 => ([11.0 * PX, 3.0 * PX, 5.5 * PX], [1.0, 13.0 * PX, 10.5 * PX]),
                74 => ([5.5 * PX, 3.0 * PX, 0.0], [10.5 * PX, 13.0 * PX, 5.0 * PX]),
                _ => ([5.5 * PX, 3.0 * PX, 11.0 * PX], [10.5 * PX, 13.0 * PX, 1.0]),
            };
            RayShape::Box(RayBox::new(min, max))
        }
        37..=44 => {
            if mode != RayBlockMode::Outline {
                return RayShape::Empty;
            }
            let h = f64::from((block - 37 + 1) * 2) * PX;
            RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, h, 1.0]))
        }
        46..=61 => {
            if mode != RayBlockMode::Outline {
                return RayShape::Empty;
            }
            let age = if block <= 53 { block - 46 } else { block - 54 };
            let h = f64::from(age + 2) * PX;
            RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, h, 1.0]))
        }
        84 => {
            if mode == RayBlockMode::Outline {
                RayShape::Box(RayBox::new(
                    [2.0 * PX, 0.0, 2.0 * PX],
                    [14.0 * PX, 13.0 * PX, 14.0 * PX],
                ))
            } else {
                RayShape::Empty
            }
        }
        85..=88 => {
            if mode == RayBlockMode::Outline {
                let h = f64::from(block - 85 + 2) * PX;
                RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, h, 1.0]))
            } else {
                RayShape::Empty
            }
        }
        89 => {
            if mode == RayBlockMode::Outline {
                RayShape::Box(RayBox::new(
                    [2.0 * PX, 0.0, 2.0 * PX],
                    [14.0 * PX, 12.0 * PX, 14.0 * PX],
                ))
            } else {
                RayShape::Empty
            }
        }
        20 => {
            if mode == RayBlockMode::Visual {
                RayShape::Empty
            } else {
                RayShape::Box(RayBox::UNIT)
            }
        }
        _ => RayShape::Box(RayBox::UNIT),
    }
}

/// Returns the fluid ray-clipping shape matching Horizon `FluidState::height_at`.
/// `above` is queried lazily only when `block` is selected by `mode`.
pub fn fluid_ray_shape(
    block: u16,
    mode: RayFluidMode,
    above: impl FnOnce() -> Option<u16>,
) -> RayShape {
    let picked = match mode {
        RayFluidMode::None => false,
        RayFluidMode::SourceOnly => is_water_source(block),
        RayFluidMode::Any | RayFluidMode::Water => is_water(block),
    };
    if !picked {
        return RayShape::Empty;
    }
    let level = block - 27;
    let height = if above().is_some_and(is_water) {
        1.0
    } else {
        f64::from((8 - level) as f32 / 9.0)
    };
    RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, height, 1.0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_ray_shapes_cover_all_registered_blocks_and_modes() {
        let below_called = std::cell::Cell::new(false);
        for id in 0..90u16 {
            let shape = block_ray_shape(id, RayBlockMode::Outline, || {
                below_called.set(true);
                Some(62)
            });
            let expected_empty = matches!(id, 0 | 27..=34);
            assert_eq!(shape.is_empty(), expected_empty, "outline id {id}");
            if id != 70 {
                assert!(!below_called.get(), "unexpected below query for id {id}");
            }
            below_called.set(false);
        }
        assert_eq!(
            block_ray_shape(90, RayBlockMode::Outline, || panic!("unused")),
            RayShape::Box(RayBox::UNIT)
        );
        assert!(block_ray_shape(20, RayBlockMode::Visual, || None).is_empty());
        assert!(!block_ray_shape(20, RayBlockMode::Collider, || None).is_empty());
        assert!(!block_ray_shape(20, RayBlockMode::Outline, || None).is_empty());
    }

    #[test]
    fn door_upper_follows_lower_slab_and_orphaned_upper_rules() {
        for lower in 62..=69u16 {
            let lower_shape = block_ray_shape(lower, RayBlockMode::Outline, || None);
            let upper_shape = block_ray_shape(70, RayBlockMode::Outline, || Some(lower));
            assert_eq!(upper_shape, lower_shape, "lower {lower}");
            let upper_col = block_ray_shape(70, RayBlockMode::Collider, || Some(lower));
            assert_eq!(upper_col, lower_shape, "collider lower {lower}");
        }
        assert_eq!(
            block_ray_shape(70, RayBlockMode::Outline, || None),
            RayShape::Box(RayBox::UNIT)
        );
        assert!(block_ray_shape(70, RayBlockMode::Collider, || None).is_empty());
        assert!(block_ray_shape(70, RayBlockMode::Visual, || None).is_empty());
    }

    #[test]
    fn sub_voxel_dimensions_match_contract() {
        assert_eq!(
            block_ray_shape(35, RayBlockMode::Outline, || None),
            RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 15.0 / 16.0, 1.0]))
        );
        assert_eq!(
            block_ray_shape(76, RayBlockMode::Outline, || None),
            RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 9.0 / 16.0, 1.0]))
        );
        assert_eq!(
            block_ray_shape(71, RayBlockMode::Outline, || None),
            RayShape::Box(RayBox::new(
                [6.0 / 16.0, 0.0, 6.0 / 16.0],
                [10.0 / 16.0, 10.0 / 16.0, 10.0 / 16.0]
            ))
        );
        for (id, expected_h) in [
            (37u16, 2.0 / 16.0),
            (44, 16.0 / 16.0),
            (46, 2.0 / 16.0),
            (53, 9.0 / 16.0),
            (54, 2.0 / 16.0),
            (61, 9.0 / 16.0),
            (85, 2.0 / 16.0),
            (88, 5.0 / 16.0),
        ] {
            let RayShape::Box(b) = block_ray_shape(id, RayBlockMode::Outline, || None) else {
                panic!("expected box for {id}");
            };
            assert!((b.max[1] - expected_h).abs() < 1e-12, "id {id}");
            assert!(block_ray_shape(id, RayBlockMode::Collider, || None).is_empty());
        }
        assert!(block_ray_shape(84, RayBlockMode::Collider, || None).is_empty());
        assert!(block_ray_shape(89, RayBlockMode::Collider, || None).is_empty());
    }

    #[test]
    fn fluid_shapes_respect_mode_level_and_above_water() {
        assert!(fluid_ray_shape(27, RayFluidMode::None, || panic!("unused")).is_empty());
        assert!(fluid_ray_shape(28, RayFluidMode::SourceOnly, || panic!("unused")).is_empty());
        assert_eq!(
            fluid_ray_shape(27, RayFluidMode::SourceOnly, || Some(0)),
            RayShape::Box(RayBox::new(
                [0.0, 0.0, 0.0],
                [1.0, f64::from(8.0_f32 / 9.0), 1.0]
            ))
        );
        assert_eq!(
            fluid_ray_shape(34, RayFluidMode::Any, || Some(0)),
            RayShape::Box(RayBox::new(
                [0.0, 0.0, 0.0],
                [1.0, f64::from(1.0_f32 / 9.0), 1.0]
            ))
        );
        assert_eq!(
            fluid_ray_shape(30, RayFluidMode::Water, || Some(27)),
            RayShape::Box(RayBox::UNIT)
        );
        assert!(fluid_ray_shape(2, RayFluidMode::Any, || panic!("unused")).is_empty());
    }
}
