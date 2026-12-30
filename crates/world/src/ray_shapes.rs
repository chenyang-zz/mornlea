use crate::block_support::{SupportFace, door_slab_face};
use domain::blocks::{BlockId, TorchMount, block_id, state_of};
use engine::native::contracts::raycast::{RayBlockMode, RayBox, RayFluidMode, RayShape};

pub(crate) const PX: f64 = 1.0 / 16.0;

pub const fn is_water(block: u16) -> bool {
    match state_of(block) {
        Some(state) => matches!(state.block(), BlockId::Water) || state.is_waterlogged(),
        None => false,
    }
}

pub const fn is_water_source(block: u16) -> bool {
    match state_of(block) {
        Some(state) => {
            state.is_waterlogged()
                || (matches!(state.block(), BlockId::Water)
                    && matches!(state.water_level(), Some(0)))
        }
        None => false,
    }
}

pub const fn is_lava(block: u16) -> bool {
    matches!(block_id(block), Some(BlockId::Lava))
}

pub const fn is_lava_source(block: u16) -> bool {
    match state_of(block) {
        Some(state) => {
            matches!(state.block(), BlockId::Lava) && matches!(state.lava_level(), Some(0))
        }
        None => false,
    }
}

pub const fn is_fluid_source(block: u16) -> bool {
    is_water_source(block) || is_lava_source(block)
}

pub const fn is_fluid(block: u16) -> bool {
    is_water(block) || is_lava(block)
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
    if id.is_bed() {
        return RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 9.0 * PX, 1.0]));
    }
    match id {
        BlockId::Air | BlockId::Water | BlockId::Lava => RayShape::Empty,
        BlockId::Fire | BlockId::SoulFire => outline_only(mode, [0.0, 0.0, 0.0], [1.0, PX, 1.0]),
        BlockId::Farmland => RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, 15.0 * PX, 1.0])),
        BlockId::Cactus => RayShape::Box(RayBox::new(
            [1.0 * PX, 0.0, 1.0 * PX],
            [15.0 * PX, 1.0, 15.0 * PX],
        )),
        BlockId::Door => RayShape::Box(door_box(block)),
        BlockId::Torch | BlockId::RedstoneTorch | BlockId::SoulTorch => {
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
    let Some(state) = state_of(block) else {
        return RayShape::Empty;
    };
    let (level, is_water_kind, same_above): (u8, bool, fn(u16) -> bool) = if state.is_waterlogged()
    {
        (0u8, true, is_water)
    } else {
        match state.block() {
            BlockId::Water => match state.water_level() {
                Some(level) => (level, true, is_water),
                None => return RayShape::Empty,
            },
            BlockId::Lava => match state.lava_level() {
                Some(level) => (level, false, is_lava),
                None => return RayShape::Empty,
            },
            _ => return RayShape::Empty,
        }
    };
    let picked = match mode {
        RayFluidMode::None => false,
        RayFluidMode::SourceOnly => level == 0,
        RayFluidMode::Any => true,
        RayFluidMode::Water => is_water_kind,
    };
    if !picked {
        return RayShape::Empty;
    }
    let height = if above().is_some_and(same_above) {
        1.0
    } else {
        f64::from((8 - level) as f32 / 9.0)
    };
    RayShape::Box(RayBox::new([0.0, 0.0, 0.0], [1.0, height, 1.0]))
}

#[cfg(test)]
#[path = "ray_shapes_tests.rs"]
mod tests;
