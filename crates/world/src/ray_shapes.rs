use crate::block_support::{SupportFace, door_slab_face, resolve_door_block};
use domain::blocks::{BlockId, TorchMount, block_id, state_of};
use engine::native::contracts::raycast::{RayBlockMode, RayBox, RayFluidMode, RayShape};

pub(crate) const PX: f64 = 1.0 / 16.0;

pub const fn is_water(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Water))
}

pub const fn is_water_source(block: u16) -> bool {
    match state_of(block) {
        Some(state) => {
            matches!(state.block(), BlockId::Water) && matches!(state.water_level(), Some(0))
        }
        None => false,
    }
}

pub(crate) fn door_box(block: u16) -> RayBox {
    let thin = 3.0 * PX;
    let wide = 1.0 - thin;
    let (min, max) = match door_slab_face(block) {
        Some(SupportFace::South) => ([0.0, 0.0, wide], [1.0, 1.0, 1.0]),
        Some(SupportFace::West) => ([0.0, 0.0, 0.0], [thin, 1.0, 1.0]),
        Some(SupportFace::North) => ([0.0, 0.0, 0.0], [1.0, 1.0, thin]),
        _ => ([wide, 0.0, 0.0], [1.0, 1.0, 1.0]),
    };
    RayBox::new(min, max)
}

/// Returns the ray-clipping shape for a block ID and mode.
/// `below` is queried lazily only for legacy `DOOR_UPPER`.
pub fn block_ray_shape(
    block: u16,
    mode: RayBlockMode,
    below: impl FnOnce() -> Option<u16>,
) -> RayShape {
    let Some(state) = state_of(block) else {
        return RayShape::Box(RayBox::UNIT);
    };
    match state.block() {
        BlockId::Air | BlockId::Water => RayShape::Empty,
        BlockId::Farmland => RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 15.0 * PX, 1.0])),
        BlockId::Bed => RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 9.0 * PX, 1.0])),
        BlockId::Door => RayShape::Box(door_box(resolve_door_block(block, below))),
        BlockId::Torch => {
            if mode != RayBlockMode::Outline {
                return RayShape::Empty;
            }
            let (min, max) = match state.torch_mount() {
                Some(TorchMount::Standing) => {
                    ([6.0 * PX, 0.0, 6.0 * PX], [10.0 * PX, 10.0 * PX, 10.0 * PX])
                }
                Some(TorchMount::WallPosX) => {
                    ([0.0, 3.0 * PX, 5.5 * PX], [5.0 * PX, 13.0 * PX, 10.5 * PX])
                }
                Some(TorchMount::WallNegX) => {
                    ([11.0 * PX, 3.0 * PX, 5.5 * PX], [1.0, 13.0 * PX, 10.5 * PX])
                }
                Some(TorchMount::WallPosZ) => {
                    ([5.5 * PX, 3.0 * PX, 0.0], [10.5 * PX, 13.0 * PX, 5.0 * PX])
                }
                _ => ([5.5 * PX, 3.0 * PX, 11.0 * PX], [10.5 * PX, 13.0 * PX, 1.0]),
            };
            RayShape::Box(RayBox::new(min, max))
        }
        BlockId::Wheat => {
            if mode != RayBlockMode::Outline {
                return RayShape::Empty;
            }
            let age = state.age().unwrap_or(0);
            let h = f64::from(u16::from(age + 1) * 2) * PX;
            RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, h, 1.0]))
        }
        BlockId::Potato | BlockId::Carrot => {
            if mode != RayBlockMode::Outline {
                return RayShape::Empty;
            }
            let age = state.age().unwrap_or(0);
            let h = f64::from(age + 2) * PX;
            RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, h, 1.0]))
        }
        BlockId::ShortGrass => {
            if mode == RayBlockMode::Outline {
                RayShape::Box(RayBox::new(
                    [2.0 * PX, 0.0, 2.0 * PX],
                    [14.0 * PX, 13.0 * PX, 14.0 * PX],
                ))
            } else {
                RayShape::Empty
            }
        }
        BlockId::SnowLayer => {
            if mode == RayBlockMode::Outline {
                let layers = state.snow_layers().unwrap_or(1);
                let h = f64::from(layers + 1) * PX;
                RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, h, 1.0]))
            } else {
                RayShape::Empty
            }
        }
        BlockId::Sapling => {
            if mode == RayBlockMode::Outline {
                RayShape::Box(RayBox::new(
                    [2.0 * PX, 0.0, 2.0 * PX],
                    [14.0 * PX, 12.0 * PX, 14.0 * PX],
                ))
            } else {
                RayShape::Empty
            }
        }
        BlockId::Glass => {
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
    let Some(level) = state_of(block).and_then(|state| state.water_level()) else {
        return RayShape::Empty;
    };
    let picked = match mode {
        RayFluidMode::None => false,
        RayFluidMode::SourceOnly => level == 0,
        RayFluidMode::Any | RayFluidMode::Water => true,
    };
    if !picked {
        return RayShape::Empty;
    }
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
    use domain::blocks::{
        BLOCK_ID_MAX, BlockState, DOOR_UPPER, DoorHalf, DoorHinge, HorizontalFacing, STONE,
    };

    #[test]
    fn block_ray_shapes_cover_all_registered_blocks_and_modes() {
        let below_called = std::cell::Cell::new(false);
        for id in 0..BLOCK_ID_MAX {
            let shape = block_ray_shape(id, RayBlockMode::Outline, || {
                below_called.set(true);
                Some(62)
            });
            let expected_empty = matches!(block_id(id), Some(BlockId::Air | BlockId::Water));
            assert_eq!(shape.is_empty(), expected_empty, "outline id {id}");
            if id != DOOR_UPPER {
                assert!(!below_called.get(), "unexpected below query for id {id}");
            }
            below_called.set(false);
        }
        assert_eq!(
            block_ray_shape(BLOCK_ID_MAX, RayBlockMode::Outline, || panic!("unused")),
            RayShape::Box(RayBox::UNIT)
        );
        assert!(block_ray_shape(20, RayBlockMode::Visual, || None).is_empty());
        assert!(!block_ray_shape(20, RayBlockMode::Collider, || None).is_empty());
        assert!(!block_ray_shape(20, RayBlockMode::Outline, || None).is_empty());
    }

    #[test]
    fn door_ray_shapes_cover_all_32_states_and_upper_bridge() {
        let below_called = std::cell::Cell::new(false);
        for facing in HorizontalFacing::ALL {
            let left_open = BlockState::door(facing, DoorHalf::Lower, DoorHinge::Left, true).id();
            let right_open = BlockState::door(facing, DoorHalf::Lower, DoorHinge::Right, true).id();
            assert_ne!(door_box(left_open), door_box(right_open));
            for half in DoorHalf::ALL {
                for hinge in DoorHinge::ALL {
                    for open in [false, true] {
                        let id = BlockState::door(facing, half, hinge, open).id();
                        let expected = RayShape::Box(door_box(id));
                        for mode in [
                            RayBlockMode::Outline,
                            RayBlockMode::Collider,
                            RayBlockMode::Visual,
                        ] {
                            below_called.set(false);
                            let shape = block_ray_shape(id, mode, || {
                                below_called.set(true);
                                None
                            });
                            if id != DOOR_UPPER {
                                assert!(!below_called.get(), "unexpected below query for {id}");
                            }
                            assert_eq!(shape, expected, "door {id} mode {mode:?}");
                        }
                        if half == DoorHalf::Lower {
                            for mode in [RayBlockMode::Outline, RayBlockMode::Collider] {
                                assert_eq!(
                                    block_ray_shape(DOOR_UPPER, mode, || Some(id)),
                                    expected,
                                    "upper over lower {id} mode {mode:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
        let own_upper = RayShape::Box(door_box(DOOR_UPPER));
        for mode in [
            RayBlockMode::Outline,
            RayBlockMode::Collider,
            RayBlockMode::Visual,
        ] {
            assert_eq!(block_ray_shape(DOOR_UPPER, mode, || None), own_upper);
            assert_eq!(block_ray_shape(DOOR_UPPER, mode, || Some(STONE)), own_upper);
        }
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
