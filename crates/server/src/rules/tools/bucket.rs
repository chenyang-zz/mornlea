use domain::blocks::{AIR, BlockState, WATER_FALLING, WATER_LEVEL_7, WATER_SOURCE, state_of};
use domain::items::{ITEM_EMPTY_BUCKET, ITEM_WATER_BUCKET};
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
    state.with_waterlogged(true).map(BlockState::id)
}

pub(super) fn collect_water(
    hit: RayHit,
    stack: ItemStack,
) -> Result<(Vec<BlockWrite>, ItemStack), ToolFailure> {
    let replacement = if hit.observed.block == WATER_SOURCE {
        AIR
    } else if let Some(state) = state_of(hit.observed.block).filter(|st| st.is_waterlogged()) {
        state
            .with_waterlogged(false)
            .ok_or_else(|| trusted("waterlogged drain"))?
            .id()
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
            item: ITEM_WATER_BUCKET,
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
    let (target_obs, replacement) = if let Some(waterlogged) =
        dry_waterlogged_id(hit.observed.block)
    {
        (hit.observed, waterlogged)
    } else {
        let target = adjacent(hit.observed.pos, hit.face)?;
        let observed = view
            .observation(dimension, target)
            .ok_or(ToolFailure::Refused(RejectReason::ChunkNotReady))?;
        if let Some(waterlogged) = dry_waterlogged_id(observed.block) {
            (observed, waterlogged)
        } else if observed.block == AIR || (WATER_FALLING..=WATER_LEVEL_7).contains(&observed.block)
        {
            (observed, WATER_SOURCE)
        } else {
            return Err(ToolFailure::Refused(RejectReason::Occupied));
        }
    };
    if stack.item != ITEM_WATER_BUCKET || stack.count != 1 {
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
