use super::*;

/// Resolves a companion placement proposal against current authority: the block must be
/// companion-placeable, the target observed air, and debited from the first matching inventory stack.
pub fn resolve_companion_place(
    actor: CompanionId,
    target: BlockPos,
    block: u16,
    view: &AuthorityReadView<'_>,
) -> Result<ResolvedPlacement, RuleReject> {
    let trace = RefCell::new(ObservationTrace::default());
    let result =
        resolve_companion_place_inner(actor, target, block, &view.with_observation_trace(&trace));
    let trace = trace.into_inner();
    trace.check_capacity()?;
    let mut resolved = result?;
    resolved.txn.read_basis = Some(view.mutation_basis(ActorKey::Companion(actor), &trace)?);
    Ok(resolved)
}

fn resolve_companion_place_inner(
    actor: CompanionId,
    target: BlockPos,
    block: u16,
    view: &AuthorityReadView<'_>,
) -> Result<ResolvedPlacement, RuleReject> {
    let key = ActorKey::Companion(actor);
    let basis = actor_basis(view, key)?;
    let item =
        companion_placeable_block(block).ok_or(RuleReject::Wire(RejectReason::InvalidBlock))?;
    let target_observed = require_air(view, basis.dimension, target, RuleReject::StaleObservation)?;
    if placement_overlaps_body(block, target, basis.position, basis.body_height) {
        return Err(RuleReject::Wire(RejectReason::Occupied));
    }
    let inventory = view
        .inventory(key)
        .ok_or(RuleReject::StaleObservation)?
        .clone();
    let after = consume_first_item(&inventory, item).ok_or(RuleReject::StaleObservation)?;

    let txn = BlockTxn {
        producer: MutationProducer::Actor(key),
        tick: view.tick(),
        read_basis: None,
        writes: vec![BlockWrite::try_new(target_observed, block)?],
        inventory: Some(InventoryPatch::try_new(key, inventory, after)?),
        containers: Vec::new(),
        drops: None,
        mining: None,
    };
    Ok(ResolvedPlacement::new(txn))
}

/// Resolves a companion mining proposal against current authority: the eye-to-target ray
/// must hit the proposed mineable cell and outputs credit into companion inventory (refusing whole if full).
pub fn resolve_companion_mine(
    actor: CompanionId,
    target: BlockPos,
    view: &AuthorityReadView<'_>,
) -> Result<ResolvedMining, RuleReject> {
    let trace = RefCell::new(ObservationTrace::default());
    let result = resolve_companion_mine_inner(actor, target, &view.with_observation_trace(&trace));
    let trace = trace.into_inner();
    trace.check_capacity()?;
    let mut resolved = result?;
    resolved.txn.read_basis = Some(view.mutation_basis(ActorKey::Companion(actor), &trace)?);
    Ok(resolved)
}

fn resolve_companion_mine_inner(
    actor: CompanionId,
    target: BlockPos,
    view: &AuthorityReadView<'_>,
) -> Result<ResolvedMining, RuleReject> {
    let key = ActorKey::Companion(actor);
    let basis = actor_basis(view, key)?;
    let center = block_center(target).get();
    let direction = [
        center[0] - basis.eye[0],
        center[1] - basis.eye[1],
        center[2] - basis.eye[2],
    ];
    let hit = cast_interaction_ray(
        view,
        basis.dimension,
        basis.eye,
        direction,
        basis.reach,
        RuleReject::StaleObservation,
    )?
    .ok_or(RuleReject::StaleObservation)?;
    if hit.observed.pos != target {
        return Err(RuleReject::StaleObservation);
    }
    if !companion_mineable_block(hit.observed.block) {
        return Err(RuleReject::StaleObservation);
    }
    let observed = hit.observed;
    let inventory = view
        .inventory(key)
        .ok_or(RuleReject::StaleObservation)?
        .clone();
    let held = &inventory.slots[usize::from(inventory.selected.get())];
    let spec = block_mining_spec(observed.block);
    if spec.hardness < 0.0 {
        return Err(RuleReject::Wire(RejectReason::ProtectedBlock));
    }
    let harvestable = has_correct_tool_for_drops(observed.block, held.item);
    let (writes, _) = mining_writes(view, basis.dimension, observed)?;
    let mut stacks = Vec::new();
    let mut containers = Vec::new();
    if harvestable
        && spec.drops_without_silk_touch
        && let Some(item) = block_drop(observed.block).standard_item()
    {
        let seed = view.environment().ok_or(RuleReject::StaleObservation)?.seed;
        let count = ore_or_single_drop_count(
            observed.block,
            seed,
            view.tick(),
            u32::from(basis.dimension.get()),
            observed.pos,
        );
        stacks.push(output_stack(item, count));
    }
    if is_storage_container(observed.block) || is_furnace(observed.block) {
        let record = capture_container(
            view,
            basis.dimension,
            observed.pos,
            observed.block,
            RuleReject::StaleObservation,
        )?;
        stacks.extend(container_stacks(&record));
        containers.push(CapturedContainer {
            key: chunk_key(basis.dimension, observed.pos),
            record,
        });
    }
    let credited =
        credit_batch(&inventory, &stacks).ok_or(RuleReject::Wire(RejectReason::HotbarFull))?;
    let after = wear_selected_tool(&credited, observed.block).unwrap_or(credited);
    let patch = if after == inventory {
        None
    } else {
        Some(InventoryPatch::try_new(key, inventory, after)?)
    };
    let txn = BlockTxn {
        producer: MutationProducer::Actor(key),
        tick: view.tick(),
        read_basis: None,
        writes,
        inventory: patch,
        containers,
        drops: None,
        mining: None,
    };
    Ok(ResolvedMining { txn })
}

pub(crate) fn companion_placeable_block(block: u16) -> Option<u16> {
    PlanBlock::from_block_id(block).map(PlanBlock::item_id)
}

pub(crate) fn companion_mineable_block(block: u16) -> bool {
    if is_crop(block)
        || is_farmland(block)
        || is_torch(block)
        || is_wild_grass(block)
        || is_snow_layer(block)
        || is_fluid(block)
    {
        return false;
    }
    block_mining_spec(block).hardness >= 0.0
}

pub(crate) fn plan_mineable_block(block: u16) -> bool {
    if is_crop(block) || is_farmland(block) || is_torch(block) || is_wild_grass(block) {
        return false;
    }
    block_mining_spec(block).drops_without_silk_touch && block_drop(block).standard_item().is_some()
}
