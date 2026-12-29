use domain::blocks::{AIR, BlockId, FIRE, LAVA_SOURCE, WATER_SOURCE, state_of};
use domain::items::{ITEM_EMPTY_BUCKET, ITEM_LAVA_BUCKET, ITEM_WATER_BUCKET};
use domain::{Dimension, RejectReason};
use storage::ItemStack;

use super::ray::RayHit;
use super::{ToolFailure, adjacent, trusted};
use crate::core::contracts::BlockWrite;
use crate::core::state::AuthorityReadView;

fn dry_waterlogged_id(block: u16) -> Option<u16> {
    let state = state_of(block)?;
    if state.is_waterlogged() || !state.can_waterlog() {
        return None;
    }
    let next = state.with_waterlogged(true)?;
    let next = if next.block() == BlockId::Campfire {
        next.with_lit(false)?
    } else {
        next
    };
    Some(next.id())
}

fn is_bucket_replaceable(block: u16) -> bool {
    block == AIR || block == FIRE || (world::is_fluid(block) && !world::is_fluid_source(block))
}

pub(super) fn collect_water(
    hit: RayHit,
    stack: ItemStack,
) -> Result<(Vec<BlockWrite>, ItemStack), ToolFailure> {
    let (replacement, filled_item) = if hit.observed.block == WATER_SOURCE {
        (AIR, ITEM_WATER_BUCKET)
    } else if hit.observed.block == LAVA_SOURCE {
        (AIR, ITEM_LAVA_BUCKET)
    } else if let Some(state) = state_of(hit.observed.block).filter(|st| st.is_waterlogged()) {
        let dry = state
            .with_waterlogged(false)
            .ok_or_else(|| trusted("waterlogged drain"))?
            .id();
        (dry, ITEM_WATER_BUCKET)
    } else {
        return Err(ToolFailure::Refused(RejectReason::NotFluidSource));
    };
    if stack.item != ITEM_EMPTY_BUCKET || stack.count != 1 {
        return Err(ToolFailure::Refused(RejectReason::BucketMismatch));
    }
    let write =
        BlockWrite::try_new(hit.observed, replacement).map_err(|_| trusted("tool preparation"))?;
    Ok((
        vec![write],
        ItemStack {
            item: filled_item,
            count: 1,
            durability: 0,
        },
    ))
}

pub(super) fn place_water(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    hit: RayHit,
    stack: ItemStack,
) -> Result<(Vec<BlockWrite>, ItemStack), ToolFailure> {
    if hit.inside {
        return Err(ToolFailure::Refused(RejectReason::Occupied));
    }
    let is_lava_bucket = stack.item == ITEM_LAVA_BUCKET && stack.count == 1;
    let is_water_bucket = stack.item == ITEM_WATER_BUCKET && stack.count == 1;
    let (target_obs, replacement) =
        if !is_lava_bucket && let Some(waterlogged) = dry_waterlogged_id(hit.observed.block) {
            (hit.observed, waterlogged)
        } else {
            let target = adjacent(hit.observed.pos, hit.face)?;
            let observed = view
                .observation(dimension, target)
                .ok_or(ToolFailure::Refused(RejectReason::ChunkNotReady))?;
            if !is_lava_bucket && let Some(waterlogged) = dry_waterlogged_id(observed.block) {
                (observed, waterlogged)
            } else if is_bucket_replaceable(observed.block) {
                (
                    observed,
                    if is_lava_bucket {
                        LAVA_SOURCE
                    } else {
                        WATER_SOURCE
                    },
                )
            } else {
                return Err(ToolFailure::Refused(RejectReason::Occupied));
            }
        };
    if !is_water_bucket && !is_lava_bucket {
        return Err(ToolFailure::Refused(RejectReason::BucketMismatch));
    }
    let write =
        BlockWrite::try_new(target_obs, replacement).map_err(|_| trusted("tool preparation"))?;
    Ok((
        vec![write],
        ItemStack {
            item: ITEM_EMPTY_BUCKET,
            count: 1,
            durability: 0,
        },
    ))
}
