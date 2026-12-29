use domain::blocks::{
    AIR, ANVIL, BlockId, BlockState, CHIPPED_ANVIL, DAMAGED_ANVIL, DRAGON_EGG, HorizontalFacing,
    POINTED_DRIPSTONE, RED_SAND, VerticalDirection, WATER_SOURCE, WHITE_CONCRETE,
    WHITE_CONCRETE_POWDER, block_id,
};
use domain::items::{
    ITEM_ANVIL, ITEM_CHIPPED_ANVIL, ITEM_DAMAGED_ANVIL, ITEM_DRAGON_EGG, ITEM_POINTED_DRIPSTONE,
    ITEM_RED_SAND, ITEM_WHITE_CONCRETE, ITEM_WHITE_CONCRETE_POWDER,
};
use domain::{BlockPos, Dimension, LookAngles, RejectReason};
use engine::native::contracts::raycast::RayFace;

use super::placement::PlacementResolveFailure;
use super::{BlockDrop, BlockObservation, block_drop};
use crate::core::state::AuthorityReadView;

pub(super) fn gravity_item_placement(item: u16) -> Option<u16> {
    match item {
        ITEM_RED_SAND => Some(RED_SAND),
        ITEM_WHITE_CONCRETE_POWDER => Some(WHITE_CONCRETE_POWDER),
        ITEM_WHITE_CONCRETE => Some(WHITE_CONCRETE),
        ITEM_ANVIL => Some(ANVIL),
        ITEM_CHIPPED_ANVIL => Some(CHIPPED_ANVIL),
        ITEM_DAMAGED_ANVIL => Some(DAMAGED_ANVIL),
        ITEM_DRAGON_EGG => Some(DRAGON_EGG),
        ITEM_POINTED_DRIPSTONE => Some(POINTED_DRIPSTONE),
        _ => None,
    }
}

pub(super) fn gravity_block_drop(id: BlockId) -> Option<BlockDrop> {
    match id {
        BlockId::RedSand => Some(BlockDrop::Standard(ITEM_RED_SAND)),
        BlockId::WhiteConcretePowder => Some(BlockDrop::Standard(ITEM_WHITE_CONCRETE_POWDER)),
        BlockId::WhiteConcrete => Some(BlockDrop::Standard(ITEM_WHITE_CONCRETE)),
        BlockId::Anvil => Some(BlockDrop::Standard(ITEM_ANVIL)),
        BlockId::ChippedAnvil => Some(BlockDrop::Standard(ITEM_CHIPPED_ANVIL)),
        BlockId::DamagedAnvil => Some(BlockDrop::Standard(ITEM_DAMAGED_ANVIL)),
        BlockId::DragonEgg => Some(BlockDrop::Standard(ITEM_DRAGON_EGG)),
        BlockId::PointedDripstone => Some(BlockDrop::Standard(ITEM_POINTED_DRIPSTONE)),
        _ => None,
    }
}

/// Returns the item dropped when a falling block breaks on landing or timeout.
pub(crate) fn falling_block_drop_item(block_state: u16) -> Option<u16> {
    block_drop(block_state).standard_item()
}

fn vertical_neighbor(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
    dy: i32,
) -> Result<u16, PlacementResolveFailure> {
    let Some(y) = pos.y().checked_add(dy) else {
        return Ok(AIR);
    };
    if !(-64..320).contains(&y) {
        return Ok(AIR);
    }
    view.observation(dimension, BlockPos::new(pos.x(), y, pos.z()))
        .map(|obs| obs.block)
        .ok_or(PlacementResolveFailure::Refused(
            RejectReason::ChunkNotReady,
        ))
}

pub(super) fn resolve_gravity_placement(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    target: BlockPos,
    target_observed: BlockObservation,
    form: u16,
    facing: HorizontalFacing,
    hit_face: RayFace,
    look: LookAngles,
) -> Result<Option<u16>, PlacementResolveFailure> {
    match block_id(form) {
        Some(BlockId::WhiteConcretePowder) => {
            if world::is_water(target_observed.block)
                || crate::rules::falling_blocks::concrete_touches_water(view, dimension, target)
            {
                Ok(Some(WHITE_CONCRETE))
            } else {
                Ok(Some(WHITE_CONCRETE_POWDER))
            }
        }
        Some(id @ (BlockId::Anvil | BlockId::ChippedAnvil | BlockId::DamagedAnvil)) => {
            let placed = BlockState::anvil(id, world::anvil_placement_facing(facing))
                .expect("anvil state")
                .id();
            Ok(Some(placed))
        }
        Some(BlockId::PointedDripstone) => {
            let above = vertical_neighbor(view, dimension, target, 1)?;
            let below = vertical_neighbor(view, dimension, target, -1)?;
            let preferred = match hit_face {
                RayFace::PosY => VerticalDirection::Up,
                RayFace::NegY => VerticalDirection::Down,
                _ => {
                    if look.pitch() > 0.0 {
                        VerticalDirection::Up
                    } else {
                        VerticalDirection::Down
                    }
                }
            };
            let behind_for = |dir: VerticalDirection| match dir {
                VerticalDirection::Up => below,
                VerticalDirection::Down => above,
            };
            let front_for = |dir: VerticalDirection| match dir {
                VerticalDirection::Up => above,
                VerticalDirection::Down => below,
            };
            let dir = if world::pointed_dripstone_can_survive(preferred, behind_for(preferred)) {
                preferred
            } else if world::pointed_dripstone_can_survive(
                preferred.opposite(),
                behind_for(preferred.opposite()),
            ) {
                preferred.opposite()
            } else {
                return Err(PlacementResolveFailure::Refused(RejectReason::InvalidBlock));
            };
            let thickness =
                world::pointed_dripstone_thickness(dir, front_for(dir), behind_for(dir), true);
            let placed = BlockState::pointed_dripstone(
                dir,
                thickness,
                target_observed.block == WATER_SOURCE,
            )
            .id();
            Ok(Some(placed))
        }
        _ => Ok(None),
    }
}
