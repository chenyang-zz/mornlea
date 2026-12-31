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

    pub(super) fn from_preflight(error: RuleReject) -> Self {
        match error {
            RuleReject::Wire(reason) => Self::Refused(reason),
            other => Self::Trusted(other),
        }
    }
}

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
    let inventory = view
        .inventory(actor)
        .ok_or(Trusted(RuleReject::StaleObservation))?
        .clone();
    let slot = usize::from(intent.slot().get());
    let held = inventory.slots[slot].clone();
    if held.item == ITEM_FLINT_AND_STEEL {
        return flint_and_steel::resolve_flint_and_steel(
            actor, intent, view, basis, inventory, slot, held,
        );
    }
    let placement = item_placement(held.item).ok_or(Refused(RejectReason::InvalidBlock))?;
    let after = consume_hotbar_one(&inventory, slot).ok_or(Refused(RejectReason::InvalidBlock))?;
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
    let form = placement
        .block_at_face(hit.face)
        .ok_or(Refused(RejectReason::InvalidBlock))?;
    let facing = yaw_to_facing(look.yaw());
    let mut writes = Vec::with_capacity(2);
    let target = adjacent(hit.observed.pos, hit.face);
    let merged_hit = arch::try_merge_hit_slab(
        hit.observed,
        hit.face,
        hit.location,
        form,
        basis.position,
        basis.body_height,
    )?;
    if let Some(merged) = merged_hit {
        writes = merged;
    } else {
        let target_observed = view
            .observation(basis.dimension, target)
            .ok_or(Refused(RejectReason::ChunkNotReady))?;
        let arch_ctx = arch::ArchPlaceCtx {
            view,
            dimension: basis.dimension,
            hit_face: hit.face,
            hit_location: hit.location,
            target,
            target_obs: target_observed,
            facing,
            body_pos: basis.position,
            body_height: basis.body_height,
        };
        if let Some(merged) = arch::try_merge_target_slab(&arch_ctx, form)? {
            writes = merged;
        } else {
            if target_observed.block != AIR
                && !is_fluid(target_observed.block)
                && !domain::mining::is_fire(target_observed.block)
            {
                return Err(Refused(RejectReason::Occupied));
            }
            if target_observed.block != AIR && (is_plant(form) || is_torch(form) || is_cactus(form))
            {
                return Err(Refused(RejectReason::InvalidBlock));
            }
            if arch::is_arch_block(form) {
                writes = arch::resolve_arch_single_cell(&arch_ctx, form)?;
            } else if is_door(form) {
                let upper = BlockPos::new(target.x(), target.y() + 1, target.z());
                let upper_observed = view
                    .observation(basis.dimension, upper)
                    .ok_or(Refused(RejectReason::ChunkNotReady))?;
                if target_observed.block != AIR || upper_observed.block != AIR {
                    return Err(Refused(RejectReason::Occupied));
                }
                let hinge = resolve_door_hinge(view, basis.dimension, target, facing, hit.location);
                let lower_id = BlockState::door(facing, DoorHalf::Lower, hinge, false).id();
                let upper_id = BlockState::door(facing, DoorHalf::Upper, hinge, false).id();
                if placement_overlaps_body(lower_id, target, basis.position, basis.body_height)
                    || placement_overlaps_body(upper_id, upper, basis.position, basis.body_height)
                {
                    return Err(Refused(RejectReason::Occupied));
                }
                require_door_support(
                    view,
                    basis.dimension,
                    BlockPos::new(target.x(), target.y() - 1, target.z()),
                )
                .map_err(PlacementResolveFailure::from_preflight)?;
                writes.push(placement_write(target_observed, lower_id)?);
                writes.push(placement_write(upper_observed, upper_id)?);
            } else if is_bed(form) {
                if placement_overlaps_body(form, target, basis.position, basis.body_height) {
                    return Err(Refused(RejectReason::Occupied));
                }
                let (dx, dz) = facing.offset();
                let head = BlockPos::new(
                    target
                        .x()
                        .checked_add(dx)
                        .ok_or(Refused(RejectReason::ChunkNotReady))?,
                    target.y(),
                    target
                        .z()
                        .checked_add(dz)
                        .ok_or(Refused(RejectReason::ChunkNotReady))?,
                );
                let head_observed = view
                    .observation(basis.dimension, head)
                    .ok_or(Refused(RejectReason::ChunkNotReady))?;
                if target_observed.block != AIR || head_observed.block != AIR {
                    return Err(Refused(RejectReason::Occupied));
                }
                require_bed_support(view, basis.dimension, target, head)
                    .map_err(PlacementResolveFailure::from_preflight)?;
                let color = block_id(form)
                    .and_then(DyeColor::from_bed_block)
                    .unwrap_or(DyeColor::White);
                writes.push(placement_write(
                    target_observed,
                    BlockState::bed_of(color, BedPart::Foot, facing).id(),
                )?);
                writes.push(placement_write(
                    head_observed,
                    BlockState::bed_of(color, BedPart::Head, facing).id(),
                )?);
            } else if let Some(survival_writes) = survival::try_resolve_survival_placement(
                &survival::SurvivalPlaceCtx {
                    view,
                    dimension: basis.dimension,
                    hit_observed_block: hit.observed.block,
                    hit_face: hit.face,
                    target,
                    target_obs: target_observed,
                    look,
                    facing,
                    body_pos: basis.position,
                    body_height: basis.body_height,
                },
                form,
            )? {
                writes = survival_writes;
            } else if let Some(placed) = gravity::resolve_gravity_placement(
                view,
                basis.dimension,
                target,
                target_observed,
                form,
                hit.face,
                look,
            )? {
                if placement_overlaps_body(placed, target, basis.position, basis.body_height) {
                    return Err(Refused(RejectReason::Occupied));
                }
                writes.push(placement_write(target_observed, placed)?);
            } else {
                if placement_overlaps_body(form, target, basis.position, basis.body_height) {
                    return Err(Refused(RejectReason::Occupied));
                }
                if is_torch(form)
                    && shape_overlaps_body(
                        [[0.0; 3], [1.0; 3]],
                        target,
                        basis.position,
                        basis.body_height,
                    )
                {
                    return Err(Refused(RejectReason::Occupied));
                }
                require_single_cell_support(view, basis.dimension, target, form)
                    .map_err(PlacementResolveFailure::from_preflight)?;
                match block_id(form) {
                    Some(id) if id.is_log() => {
                        let species = id.wood_species().expect("log wood species");
                        let placed =
                            BlockState::wood_log(species, log_axis_for_face(hit.face)).id();
                        writes.push(placement_write(target_observed, placed)?);
                    }
                    Some(BlockId::Basalt) => {
                        let placed = BlockState::basalt(log_axis_for_face(hit.face)).id();
                        writes.push(placement_write(target_observed, placed)?);
                    }
                    Some(BlockId::Furnace) => {
                        let placed = BlockState::furnace(facing.opposite(), false).id();
                        writes.push(placement_write(target_observed, placed)?);
                    }
                    Some(BlockId::Chest) => {
                        writes.extend(resolve_chest_writes(
                            view,
                            actor,
                            basis.dimension,
                            target,
                            target_observed,
                            facing,
                            hit.face,
                        )?);
                    }
                    Some(id) if id.is_leaves() => {
                        let species = id.wood_species().expect("leaves wood species");
                        let dist = compute_leaf_distance(view, basis.dimension, target);
                        let placed = BlockState::wood_leaves(species, dist, true)
                            .expect("valid leaf distance")
                            .with_waterlogged(target_observed.block == WATER_SOURCE)
                            .expect("waterloggable leaves")
                            .id();
                        writes.push(placement_write(target_observed, placed)?);
                    }
                    _ => {
                        writes.push(placement_write(target_observed, form)?);
                    }
                }
            }
        }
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
    Ok(ResolvedPlacement::new(txn))
}
