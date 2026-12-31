use world::SupportFace;

use super::placement::{PlacementResolveFailure, placement_write};
use super::support::placement_support_block;
use super::*;

pub(super) fn resolve_flint_and_steel(
    actor: ActorKey,
    intent: &PlacementIntent,
    view: &AuthorityReadView<'_>,
    basis: ActorBasis,
    inventory: InventoryRecord,
    slot: usize,
    held: ItemStack,
) -> Result<ResolvedPlacement, PlacementResolveFailure> {
    use PlacementResolveFailure::{Refused, Trusted};

    if held.count != 1 || held.durability == 0 {
        return Err(Refused(RejectReason::InvalidBlock));
    }
    if crate::rules::cooldowns::is_storage_stack_on_cooldown(view, actor, &held) {
        return Err(Refused(RejectReason::InvalidInput));
    }
    let look = intent.look();
    let direction = look_direction(look.yaw(), look.pitch());
    let hit = cast_interaction_ray(
        view,
        basis.dimension,
        basis.eye,
        direction,
        basis.reach,
        RuleReject::Wire(RejectReason::ChunkNotReady),
    )
    .map_err(PlacementResolveFailure::from_preflight)?
    .ok_or(Refused(RejectReason::NoTarget))?;
    if hit.inside {
        return Err(Refused(RejectReason::Occupied));
    }

    let mut after = inventory.clone();
    after.slots[slot] = if held.durability > 1 {
        ItemStack {
            durability: held.durability - 1,
            ..held.clone()
        }
    } else {
        ItemStack::EMPTY
    };

    let sneaking = view
        .runtime(actor)
        .and_then(|runtime| runtime.controls)
        .is_some_and(|control| control.actions().sneaking);
    if !sneaking && block_id(hit.observed.block) == Some(BlockId::Tnt) {
        let write = placement_write(hit.observed, AIR)?;
        let txn = BlockTxn {
            producer: MutationProducer::Actor(actor),
            tick: view.tick(),
            read_basis: None,
            writes: vec![write],
            inventory: Some(
                InventoryPatch::try_new(actor, inventory.clone(), after.clone())
                    .map_err(Trusted)?,
            ),
            containers: Vec::new(),
            drops: None,
            mining: None,
        };
        return Ok(ResolvedPlacement {
            txn,
            primed_tnt: Some((basis.dimension, hit.observed.pos, actor)),
        });
    }
    if !sneaking
        && let Some(state) = state_of(hit.observed.block)
        && matches!(state.block(), BlockId::Campfire | BlockId::SoulCampfire)
        && state.lit() == Some(false)
        && state.waterlogged() == Some(false)
    {
        let lit = state
            .with_lit(true)
            .ok_or(Refused(RejectReason::InvalidBlock))?
            .id();
        let write = placement_write(hit.observed, lit)?;
        let txn = BlockTxn {
            producer: MutationProducer::Actor(actor),
            tick: view.tick(),
            read_basis: None,
            writes: vec![write],
            inventory: Some(
                InventoryPatch::try_new(actor, inventory.clone(), after.clone())
                    .map_err(Trusted)?,
            ),
            containers: Vec::new(),
            drops: None,
            mining: None,
        };
        return Ok(ResolvedPlacement::new(txn));
    }

    let target = adjacent(hit.observed.pos, hit.face);
    if !basis
        .dimension
        .facts()
        .height()
        .contains_logical(target.y())
    {
        return Err(Refused(RejectReason::InvalidBlock));
    }
    let target_observed = view
        .observation(basis.dimension, target)
        .ok_or(Refused(RejectReason::ChunkNotReady))?;
    if target_observed.block != AIR {
        return Err(Refused(RejectReason::Occupied));
    }

    let mut neighbors = [AIR; 6];
    for (slot_cell, face) in neighbors.iter_mut().zip(SupportFace::ALL) {
        let (dx, dy, dz) = face.offset();
        let Some(nx) = target.x().checked_add(dx) else {
            return Err(Refused(RejectReason::ChunkNotReady));
        };
        let Some(ny) = target.y().checked_add(dy) else {
            *slot_cell = AIR;
            continue;
        };
        let Some(nz) = target.z().checked_add(dz) else {
            return Err(Refused(RejectReason::ChunkNotReady));
        };
        *slot_cell = placement_support_block(view, basis.dimension, BlockPos::new(nx, ny, nz))
            .map_err(PlacementResolveFailure::from_preflight)?;
    }
    let below = neighbors[0];
    let placed =
        world::resolve_fire_block(below, neighbors).ok_or(Refused(RejectReason::InvalidBlock))?;
    let write = placement_write(target_observed, placed)?;
    let txn = BlockTxn {
        producer: MutationProducer::Actor(actor),
        tick: view.tick(),
        read_basis: None,
        writes: vec![write],
        inventory: Some(InventoryPatch::try_new(actor, inventory, after).map_err(Trusted)?),
        containers: Vec::new(),
        drops: None,
        mining: None,
    };
    Ok(ResolvedPlacement::new(txn))
}
