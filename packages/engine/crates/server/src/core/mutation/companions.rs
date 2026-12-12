use super::*;

/// Resolves one companion placement proposal against current authority: the
/// proposed block must be on the companion placeable registry, the target
/// must be observed air, and the debit comes from the first matching stack
/// in the companion's inventory (`completeCompanionPlacement` and
/// `companionPlaceableBlock`, `packages/server/sim/entity/companion_placement.go`).
/// A stale, unobserved or already-consumed target refuses — never a silent
/// success — and competing claims resolve first-commit-wins through the
/// ordinary revision advance when committed.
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
    let inventory = *view.inventory(key).ok_or(RuleReject::StaleObservation)?;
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
    Ok(ResolvedPlacement { txn })
}

/// Resolves one companion mining proposal against current authority: the ray
/// from the companion's eye to the target center must hit exactly the
/// proposed cell (`advanceCompanionMining`,
/// `packages/server/sim/entity/mining.go`), the block must be on the
/// companion mineable registry (`companionMineableBlock`), and the output
/// batch credits into the companion's inventory instead of staging world
/// drops, refusing whole when no slot can take it.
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
        // Blocked, out of reach or superseded: the proposal no longer
        // matches the authority's geometry.
        return Err(RuleReject::StaleObservation);
    }
    if !companion_mineable_block(hit.observed.block) {
        return Err(RuleReject::StaleObservation);
    }
    let observed = hit.observed;
    let inventory = *view.inventory(key).ok_or(RuleReject::StaleObservation)?;
    let held = inventory.slots[usize::from(inventory.selected.get())];
    let (required, harvestable) = mining_rule(observed.block, held.item);
    if required == 0 {
        return Err(RuleReject::Wire(RejectReason::ProtectedBlock));
    }
    let (writes, _) = mining_writes(view, basis.dimension, observed, true)?;
    let mut stacks = Vec::new();
    let mut containers = Vec::new();
    if harvestable {
        stacks.push(output_stack(
            block_drop(observed.block).ok_or(RuleReject::Wire(RejectReason::ProtectedBlock))?,
            1,
        ));
    }
    if observed.block == CHEST_BLOCK || observed.block == FURNACE_BLOCK {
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
    // Source AddStack settles the output first, then the selected slot wears
    // in that credited copy. An empty selected slot may thus receive a tool
    // from a container and wear it during this same accepted mine.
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

/// The companion placeable registry (`companionPlaceableBlock`,
/// `packages/server/sim/entity/companion_placement.go`): crops, farmland and
/// fluids are explicitly refused; every other block must reverse-map
/// through `BlockDrop` to an item that `ItemPlacement` maps back to the same
/// block. Returns the item a placement consumes.
fn companion_placeable_block(block: u16) -> Option<u16> {
    if is_crop(block) || is_farmland(block) || is_fluid(block) {
        return None;
    }
    let item = block_drop(block)?;
    if item_placement(item) == Some(block) {
        Some(item)
    } else {
        None
    }
}

/// The companion mineable registry (`companionMineableBlock`,
/// `packages/server/sim/entity/mining.go`): crops, farmland, torches, wild
/// grass, snow layers and fluids are explicitly refused; every other block
/// needs a single registered drop.
fn companion_mineable_block(block: u16) -> bool {
    if is_crop(block)
        || is_farmland(block)
        || is_torch(block)
        || is_wild_grass(block)
        || is_snow_layer(block)
        || is_fluid(block)
    {
        return false;
    }
    block_drop(block).is_some()
}
