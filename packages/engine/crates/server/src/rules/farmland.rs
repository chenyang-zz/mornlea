use domain::{BlockPos, Dimension, Weather};

use crate::core::{
    contracts::{BlockObservation, BlockWrite, EnvironmentState, SystemRule},
    state::{AuthorityReadView, TickContext},
};

const DIRT: u16 = domain::blocks::DIRT;
pub(crate) const FARMLAND_DRY: u16 = domain::blocks::FARMLAND_DRY;
pub(crate) const FARMLAND_WET: u16 = domain::blocks::FARMLAND_WET;
const WET_RADIUS: i32 = 4;
const WET_LAYERS_ABOVE: i32 = 1;

pub(crate) fn is_farmland(block: u16) -> bool {
    (FARMLAND_DRY..=FARMLAND_WET).contains(&block)
}

pub(crate) fn is_crop(block: u16) -> bool {
    (domain::blocks::WHEAT_FIRST..=domain::blocks::WHEAT_MATURE).contains(&block)
        || (domain::blocks::POTATO_FIRST..=domain::blocks::POTATO_MATURE).contains(&block)
        || (domain::blocks::CARROT_FIRST..=domain::blocks::CARROT_MATURE).contains(&block)
}

pub(crate) fn is_near_water(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> bool {
    for dx in -WET_RADIUS..=WET_RADIUS {
        let Some(x) = pos.x().checked_add(dx) else {
            continue;
        };
        for dy in 0..=WET_LAYERS_ABOVE {
            let Some(y) = pos.y().checked_add(dy) else {
                continue;
            };
            for dz in -WET_RADIUS..=WET_RADIUS {
                let Some(z) = pos.z().checked_add(dz) else {
                    continue;
                };
                if view
                    .block(dimension, BlockPos::new(x, y, z))
                    .is_some_and(world::is_water)
                {
                    return true;
                }
            }
        }
    }
    false
}

pub(crate) fn is_raining_at(env: &EnvironmentState, sky_exposed: bool, temp_c: f32) -> bool {
    matches!(env.weather, Weather::Rain | Weather::Thunder) && sky_exposed && temp_c > 0.0
}

pub(crate) fn settle_farmland_random_tick(
    ctx: &mut TickContext<'_>,
    env: &EnvironmentState,
    dim: Dimension,
    old: BlockObservation,
    above: BlockPos,
    sky_exposed: bool,
    temp_c: f32,
) -> bool {
    let near_water = {
        let view = ctx.read();
        is_near_water(&view, dim, old.pos)
    };
    let next = if near_water || is_raining_at(env, sky_exposed, temp_c) {
        if old.block == FARMLAND_DRY {
            FARMLAND_WET
        } else {
            return false;
        }
    } else if old.block == FARMLAND_WET {
        FARMLAND_DRY
    } else if old.block == FARMLAND_DRY {
        if above.y() >= 320 || ctx.read().block(dim, above).is_some_and(|b| !is_crop(b)) {
            DIRT
        } else {
            return false;
        }
    } else {
        return false;
    };
    let Ok(write) = BlockWrite::try_new(old, next) else {
        return false;
    };
    ctx.transaction()
        .try_system(SystemRule::RandomBlock, vec![write])
        .is_ok()
}
