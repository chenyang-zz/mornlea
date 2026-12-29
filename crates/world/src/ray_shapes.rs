use crate::block_support::{SupportFace, door_slab_face};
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

pub const fn is_lava(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::LavaSource))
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

fn outline_only(mode: RayBlockMode, min: [f64; 3], max: [f64; 3]) -> RayShape {
    if mode == RayBlockMode::Outline {
        RayShape::Box(RayBox::new(min, max))
    } else {
        RayShape::Empty
    }
}

/// Returns the ray-clipping shape for a block ID and mode.
pub fn block_ray_shape(block: u16, mode: RayBlockMode) -> RayShape {
    let Some(state) = state_of(block) else {
        return RayShape::Box(RayBox::UNIT);
    };
    let id = state.block();
    if crate::arch_shapes::is_non_full_arch_block(block) {
        if mode == RayBlockMode::Visual && id == BlockId::GlassPane {
            return RayShape::Empty;
        }
        return match mode {
            RayBlockMode::Collider => crate::arch_shapes::arch_collider_ray_shape(block),
            RayBlockMode::Outline | RayBlockMode::Visual => {
                crate::arch_shapes::arch_outline_shape(block)
            }
        }
        .unwrap_or(RayShape::Empty);
    }
    if id.is_sapling() {
        return outline_only(
            mode,
            [2.0 * PX, 0.0, 2.0 * PX],
            [14.0 * PX, 12.0 * PX, 14.0 * PX],
        );
    }
    if id.is_flower() {
        return outline_only(
            mode,
            [5.0 * PX, 0.0, 5.0 * PX],
            [11.0 * PX, 10.0 * PX, 11.0 * PX],
        );
    }
    if id.is_mushroom() {
        return outline_only(
            mode,
            [5.0 * PX, 0.0, 5.0 * PX],
            [11.0 * PX, 6.0 * PX, 11.0 * PX],
        );
    }
    if id.is_double_plant() || matches!(id, BlockId::SugarCane) {
        return outline_only(mode, [2.0 * PX, 0.0, 2.0 * PX], [14.0 * PX, 1.0, 14.0 * PX]);
    }
    match id {
        BlockId::Air | BlockId::Water | BlockId::LavaSource => RayShape::Empty,
        BlockId::Farmland => RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 15.0 * PX, 1.0])),
        BlockId::Bed => RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 9.0 * PX, 1.0])),
        BlockId::Cactus => RayShape::Box(RayBox::new(
            [1.0 * PX, 0.0, 1.0 * PX],
            [15.0 * PX, 1.0, 15.0 * PX],
        )),
        BlockId::Door => RayShape::Box(door_box(block)),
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
        BlockId::ShortGrass | BlockId::Fern => outline_only(
            mode,
            [2.0 * PX, 0.0, 2.0 * PX],
            [14.0 * PX, 13.0 * PX, 14.0 * PX],
        ),
        BlockId::SnowLayer => {
            if mode == RayBlockMode::Outline {
                let layers = state.snow_layers().unwrap_or(1);
                let h = f64::from(layers + 1) * PX;
                RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, h, 1.0]))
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
        ALLIUM, AZURE_BLUET, BLOCK_ID_MAX, BLUE_ORCHID, BROWN_MUSHROOM, BlockState, CORNFLOWER,
        DANDELION, DoorHalf, DoorHinge, FERN, HorizontalFacing, LARGE_FERN_LOWER, LARGE_FERN_UPPER,
        LAVA_SOURCE, LILY_OF_THE_VALLEY, MELON, OXEYE_DAISY, POPPY, PUMPKIN, RED_MUSHROOM,
        SHORT_GRASS, TALL_GRASS_LOWER, TALL_GRASS_UPPER, WATER_SOURCE, WoodSpecies,
    };

    #[test]
    fn block_ray_shapes_cover_all_registered_blocks_and_modes() {
        for id in 0..BLOCK_ID_MAX {
            let shape = block_ray_shape(id, RayBlockMode::Outline);
            let expected_empty = matches!(
                block_id(id),
                Some(BlockId::Air | BlockId::Water | BlockId::LavaSource)
            );
            assert_eq!(shape.is_empty(), expected_empty, "outline id {id}");
        }
        assert!(is_lava(LAVA_SOURCE));
        assert!(!is_lava(WATER_SOURCE));
        assert!(!is_lava(BLOCK_ID_MAX));
        assert_eq!(
            block_ray_shape(BLOCK_ID_MAX, RayBlockMode::Outline),
            RayShape::Box(RayBox::UNIT)
        );
        assert!(block_ray_shape(20, RayBlockMode::Visual).is_empty());
        assert!(!block_ray_shape(20, RayBlockMode::Collider).is_empty());
        assert!(!block_ray_shape(20, RayBlockMode::Outline).is_empty());
    }

    #[test]
    fn door_ray_shapes_cover_all_32_states() {
        for facing in HorizontalFacing::ALL {
            let left_open = BlockState::door(facing, DoorHalf::Lower, DoorHinge::Left, true).id();
            let right_open = BlockState::door(facing, DoorHalf::Lower, DoorHinge::Right, true).id();
            assert_ne!(door_box(left_open), door_box(right_open));
            for hinge in DoorHinge::ALL {
                for open in [false, true] {
                    let lower = BlockState::door(facing, DoorHalf::Lower, hinge, open).id();
                    let upper = BlockState::door(facing, DoorHalf::Upper, hinge, open).id();
                    let expected = RayShape::Box(door_box(lower));
                    for mode in [
                        RayBlockMode::Outline,
                        RayBlockMode::Collider,
                        RayBlockMode::Visual,
                    ] {
                        assert_eq!(
                            block_ray_shape(lower, mode),
                            expected,
                            "lower door {lower} mode {mode:?}"
                        );
                        assert_eq!(
                            block_ray_shape(upper, mode),
                            expected,
                            "upper door {upper} mode {mode:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn sub_voxel_dimensions_match_contract() {
        assert_eq!(
            block_ray_shape(35, RayBlockMode::Outline),
            RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 15.0 / 16.0, 1.0]))
        );
        assert_eq!(
            block_ray_shape(76, RayBlockMode::Outline),
            RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 9.0 / 16.0, 1.0]))
        );
        assert_eq!(
            block_ray_shape(71, RayBlockMode::Outline),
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
            let RayShape::Box(b) = block_ray_shape(id, RayBlockMode::Outline) else {
                panic!("expected box for {id}");
            };
            assert!((b.max[1] - expected_h).abs() < 1e-12, "id {id}");
            assert!(block_ray_shape(id, RayBlockMode::Collider).is_empty());
        }
        assert!(block_ray_shape(84, RayBlockMode::Collider).is_empty());
        assert!(block_ray_shape(89, RayBlockMode::Collider).is_empty());

        let assert_outline_only = |id: u16, min: [f64; 3], max: [f64; 3]| {
            assert_eq!(
                block_ray_shape(id, RayBlockMode::Outline),
                RayShape::Box(RayBox::new(min, max)),
                "outline box for {id}"
            );
            assert!(
                block_ray_shape(id, RayBlockMode::Collider).is_empty(),
                "collider {id}"
            );
            assert!(
                block_ray_shape(id, RayBlockMode::Visual).is_empty(),
                "visual {id}"
            );
        };
        for species in WoodSpecies::ALL {
            assert_outline_only(
                species.sapling_block().default_state_id(),
                [2.0 * PX, 0.0, 2.0 * PX],
                [14.0 * PX, 12.0 * PX, 14.0 * PX],
            );
            for mode in [
                RayBlockMode::Outline,
                RayBlockMode::Collider,
                RayBlockMode::Visual,
            ] {
                assert_eq!(
                    block_ray_shape(species.log_block().default_state_id(), mode),
                    RayShape::Box(RayBox::UNIT)
                );
                assert_eq!(
                    block_ray_shape(species.planks_block().default_state_id(), mode),
                    RayShape::Box(RayBox::UNIT)
                );
                assert_eq!(
                    block_ray_shape(species.leaves_block().default_state_id(), mode),
                    RayShape::Box(RayBox::UNIT)
                );
            }
        }
        for flower in [
            DANDELION,
            POPPY,
            BLUE_ORCHID,
            ALLIUM,
            AZURE_BLUET,
            OXEYE_DAISY,
            CORNFLOWER,
            LILY_OF_THE_VALLEY,
        ] {
            assert_outline_only(
                flower,
                [5.0 * PX, 0.0, 5.0 * PX],
                [11.0 * PX, 10.0 * PX, 11.0 * PX],
            );
        }
        for grass_like in [SHORT_GRASS, FERN] {
            assert_outline_only(
                grass_like,
                [2.0 * PX, 0.0, 2.0 * PX],
                [14.0 * PX, 13.0 * PX, 14.0 * PX],
            );
        }
        for tall in [
            TALL_GRASS_LOWER,
            TALL_GRASS_UPPER,
            LARGE_FERN_LOWER,
            LARGE_FERN_UPPER,
        ] {
            assert_outline_only(tall, [2.0 * PX, 0.0, 2.0 * PX], [14.0 * PX, 1.0, 14.0 * PX]);
        }
        for age in 0..=15u8 {
            assert_outline_only(
                BlockState::sugar_cane(age).expect("sugar cane").id(),
                [2.0 * PX, 0.0, 2.0 * PX],
                [14.0 * PX, 1.0, 14.0 * PX],
            );
            let cactus = BlockState::cactus(age).expect("cactus").id();
            let cactus_box = RayShape::Box(RayBox::new(
                [1.0 * PX, 0.0, 1.0 * PX],
                [15.0 * PX, 1.0, 15.0 * PX],
            ));
            for mode in [
                RayBlockMode::Outline,
                RayBlockMode::Collider,
                RayBlockMode::Visual,
            ] {
                assert_eq!(
                    block_ray_shape(cactus, mode),
                    cactus_box,
                    "cactus age {age} {mode:?}"
                );
            }
        }
        for mushroom in [BROWN_MUSHROOM, RED_MUSHROOM] {
            assert_outline_only(
                mushroom,
                [5.0 * PX, 0.0, 5.0 * PX],
                [11.0 * PX, 6.0 * PX, 11.0 * PX],
            );
        }
        for full in [PUMPKIN, MELON] {
            for mode in [
                RayBlockMode::Outline,
                RayBlockMode::Collider,
                RayBlockMode::Visual,
            ] {
                assert_eq!(block_ray_shape(full, mode), RayShape::Box(RayBox::UNIT));
            }
        }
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
