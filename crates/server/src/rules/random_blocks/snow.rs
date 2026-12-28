use crate::core::contracts::EnvironmentState;
use crate::core::state::TickContext;
use crate::rules::environment::climate_at_base;
use domain::blocks::{AIR, SNOW_LAYER_1, SNOW_LAYER_4};
use domain::mining::is_snow_layer;
use domain::{BlockPos, Dimension, Weather};
use world::{SnowSupport, snow_support};

use super::{sky, write};

pub(super) fn biome_and_precip(
    ctx: &TickContext<'_>,
    dim: Dimension,
    pos: BlockPos,
    above: BlockPos,
) -> (Option<domain::BiomeId>, world::BiomePrecipitation) {
    let view = ctx.read();
    let biome = view.biome(dim, above).or_else(|| view.biome(dim, pos));
    let precip = biome.map_or(world::BiomePrecipitation::Rain, |b| {
        world::biome_precipitation_at(b, above.y().min(319))
    });
    (biome, precip)
}

pub(super) fn settle_snow(
    ctx: &mut TickContext<'_>,
    env: &EnvironmentState,
    clear_base: f64,
    dim: Dimension,
    pos: BlockPos,
    block: u16,
    above: BlockPos,
) -> bool {
    let height = dim.facts().height();
    let Some(support) = snow_support(block) else {
        return false;
    };
    if above.y() >= height.logical_cap_y() {
        return false;
    }
    let Some(layer) = ctx.read().observation(dim, above) else {
        return false;
    };
    let (biome, precip) = biome_and_precip(ctx, dim, pos, above);
    let can_accumulate = matches!(support, SnowSupport::Ground)
        && dim.facts().allows_precipitation()
        && matches!(env.weather, Weather::Rain | Weather::Thunder)
        && precip != world::BiomePrecipitation::None;
    let temp = climate_at_base(clear_base, env.weather, f64::from(above.y()), biome, dim);
    if is_snow_layer(layer.block) {
        if temp > 2.0 {
            let next = if layer.block == SNOW_LAYER_1 {
                AIR
            } else {
                layer.block - 1
            };
            return write(ctx, layer, next);
        }
        return temp <= 0.0
            && can_accumulate
            && layer.block < SNOW_LAYER_4
            && sky(ctx, dim, above)
            && write(ctx, layer, layer.block + 1);
    }
    layer.block == AIR
        && can_accumulate
        && temp <= 0.0
        && ctx.read().highest_non_air(dim, pos.x(), pos.z()) == Some(pos.y())
        && write(ctx, layer, SNOW_LAYER_1)
}
