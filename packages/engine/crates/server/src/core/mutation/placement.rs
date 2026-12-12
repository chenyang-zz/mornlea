use super::*;

/// Resolves one human placement intent into a complete transaction.
///
/// Preflight order: the actor's pose and reach, the held item's eligibility
/// and a private debit rehearsal, the ray with every traversed cell's
/// observation, the face-dependent placement form, then the target and every
/// footprint cell with its support. The resolved transaction carries each
/// write's exact observed basis and the rehearsed inventory patch; committing
/// it through `MutationTxn::try_place` revalidates those bases and publishes
/// all writes atomically.
pub fn resolve_place(
    actor: ActorKey,
    intent: &PlacementIntent,
    view: &AuthorityReadView<'_>,
) -> Result<ResolvedPlacement, RuleReject> {
    resolve_place_checked(actor, intent, view).map_err(PlacementResolveFailure::into_raw)
}

/// Keeps gameplay preflight refusals distinct from trusted construction failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PlacementResolveFailure {
    Refused(RejectReason),
    Trusted(RuleReject),
}

impl PlacementResolveFailure {
    fn into_raw(self) -> RuleReject {
        match self {
            Self::Refused(reason) => RuleReject::Wire(reason),
            Self::Trusted(error) => error,
        }
    }

    // Only semantic preflight helpers may erase the raw wire wrapper.
    fn from_preflight(error: RuleReject) -> Self {
        match error {
            RuleReject::Wire(reason) => Self::Refused(reason),
            other => Self::Trusted(other),
        }
    }
}

/// Resolves through the same raw provider while preserving failure provenance.
pub(crate) fn resolve_place_checked(
    actor: ActorKey,
    intent: &PlacementIntent,
    view: &AuthorityReadView<'_>,
) -> Result<ResolvedPlacement, PlacementResolveFailure> {
    let trace = RefCell::new(ObservationTrace::default());
    let result = resolve_place_inner(actor, intent, &view.with_observation_trace(&trace));
    let trace = trace.into_inner();
    trace
        .check_capacity()
        .map_err(PlacementResolveFailure::Trusted)?;
    let mut resolved = result?;
    resolved.txn.read_basis = Some(
        view.mutation_basis(actor, &trace)
            .map_err(PlacementResolveFailure::Trusted)?,
    );
    Ok(resolved)
}

// A derived write is trusted even when its constructor returns a wire-shaped error.
pub(super) fn placement_write(
    observed: BlockObservation,
    replacement: u16,
) -> Result<BlockWrite, PlacementResolveFailure> {
    BlockWrite::try_new(observed, replacement).map_err(PlacementResolveFailure::Trusted)
}

fn resolve_place_inner(
    actor: ActorKey,
    intent: &PlacementIntent,
    view: &AuthorityReadView<'_>,
) -> Result<ResolvedPlacement, PlacementResolveFailure> {
    use PlacementResolveFailure::{Refused, Trusted};
    let basis = actor_basis(view, actor).map_err(Trusted)?;
    let inventory = *view
        .inventory(actor)
        .ok_or(Trusted(RuleReject::StaleObservation))?;
    let slot = usize::from(intent.slot().get());
    let held = inventory.slots[slot];
    // Item eligibility and the private debit precede ray failures. Torch
    // eligibility is independent of the face; its form is resolved below.
    if item_placement(held.item).is_none() && held.item != ITEM_TORCH {
        return Err(Refused(RejectReason::InvalidBlock));
    }
    let after = consume_hotbar_one(&inventory, slot).ok_or(Refused(RejectReason::InvalidBlock))?;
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
    if hit.face == RayFace::Origin {
        // The ray starts inside a solid cell, so there is no entry face to
        // place against; Go rejects the faceless hit as `Occupied`.
        return Err(Refused(RejectReason::Occupied));
    }
    let form =
        placeable_block_at_face(held.item, hit.face).ok_or(Refused(RejectReason::InvalidBlock))?;
    let target = adjacent(hit.observed.pos, hit.face);
    let target_observed = view
        .observation(basis.dimension, target)
        .ok_or(Refused(RejectReason::ChunkNotReady))?;
    // Admission uses the source item form before yaw expands door/bed writes.
    if (target_observed.block != AIR && !is_fluid(target_observed.block))
        || placement_overlaps_player(form, target, basis.position)
    {
        return Err(Refused(RejectReason::Occupied));
    }
    // Paired forms read their partner before strict occupancy; plants and
    // torches reject a fluid destination before support admission.
    if target_observed.block != AIR && (is_crop(form) || is_sapling(form) || is_torch(form)) {
        return Err(Refused(RejectReason::InvalidBlock));
    }
    // Door and bed footprint cells and supports are prefetched before any
    // write is built (`tryPlaceDoor`, `packages/server/sim/entity/door.go`;
    // `tryPlaceBed`, `packages/server/sim/entity/bed.go`).
    let facing = yaw_to_facing(look.yaw());
    let mut writes = Vec::with_capacity(2);
    if is_door(form) {
        let upper = BlockPos::new(target.x(), target.y() + 1, target.z());
        let upper_observed = view
            .observation(basis.dimension, upper)
            .ok_or(Refused(RejectReason::ChunkNotReady))?;
        if target_observed.block != AIR || upper_observed.block != AIR {
            return Err(Refused(RejectReason::Occupied));
        }
        require_support(
            view,
            basis.dimension,
            BlockPos::new(target.x(), target.y() - 1, target.z()),
        )
        .map_err(PlacementResolveFailure::from_preflight)?;
        writes.push(placement_write(target_observed, door_lower_closed(facing))?);
        writes.push(placement_write(upper_observed, DOOR_UPPER)?);
    } else if is_bed(form) {
        let (dx, dz) = bed_head_offset(facing);
        let head = BlockPos::new(target.x() + dx, target.y(), target.z() + dz);
        let head_observed = view
            .observation(basis.dimension, head)
            .ok_or(Refused(RejectReason::ChunkNotReady))?;
        if target_observed.block != AIR || head_observed.block != AIR {
            return Err(Refused(RejectReason::Occupied));
        }
        // Both support reads precede eligibility, including an unsuitable first cell.
        let foot_support = placement_support_block(
            view,
            basis.dimension,
            BlockPos::new(target.x(), target.y() - 1, target.z()),
        )
        .map_err(PlacementResolveFailure::from_preflight)?;
        let head_support = placement_support_block(
            view,
            basis.dimension,
            BlockPos::new(head.x(), head.y() - 1, head.z()),
        )
        .map_err(PlacementResolveFailure::from_preflight)?;
        if !solid_support(foot_support) || !solid_support(head_support) {
            return Err(Refused(RejectReason::InvalidBlock));
        }
        writes.push(placement_write(target_observed, bed_foot_id(facing))?);
        writes.push(placement_write(head_observed, bed_head_id(facing))?);
    } else {
        // Torches have no generic collision boxes but reserve their full cell
        // before support admission (`torchCellOverlapsPlayer` in Go).
        if is_torch(form) && shape_overlaps_player([[0.0; 3], [1.0; 3]], target, basis.position) {
            return Err(Refused(RejectReason::Occupied));
        }
        require_single_cell_support(view, basis.dimension, target, form)
            .map_err(PlacementResolveFailure::from_preflight)?;
        writes.push(placement_write(target_observed, form)?);
    }
    let txn = BlockTxn {
        producer: MutationProducer::Actor(actor),
        tick: view.tick(),
        read_basis: None,
        writes,
        inventory: Some(InventoryPatch::try_new(actor, inventory, after).map_err(Trusted)?),
        containers: Vec::new(),
        drops: None,
        mining: None,
    };
    Ok(ResolvedPlacement { txn })
}
