use super::*;

/// Resolves one held-primary human mining control into the completed-mine
/// settlement transaction: the block's drop stack, the mined container's
/// captured contents, the human output capacity preflight and the selected
/// tool's wear. Released primary and a ray over observed air resolve to
/// `Ok(None)` — nothing to settle. Snow has an empty output batch and clears
/// without a drop-capacity gate; other outputs follow the harvest rules.
pub fn resolve_mine(
    actor: ActorKey,
    control: &PlayerControl,
    view: &AuthorityReadView<'_>,
) -> Result<Option<ResolvedMining>, RuleReject> {
    resolve_mine_checked(actor, control, view).map_err(MiningResolveFailure::into_raw)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MiningResolveFailure {
    Refused(RejectReason),
    Trusted(RuleReject),
}

impl MiningResolveFailure {
    pub(super) fn into_raw(self) -> RuleReject {
        match self {
            Self::Refused(reason) => RuleReject::Wire(reason),
            Self::Trusted(error) => error,
        }
    }

    fn from_preflight(error: RuleReject) -> Self {
        match error {
            RuleReject::Wire(reason) => Self::Refused(reason),
            other => Self::Trusted(other),
        }
    }
}

pub(crate) fn resolve_mine_checked(
    actor: ActorKey,
    control: &PlayerControl,
    view: &AuthorityReadView<'_>,
) -> Result<Option<ResolvedMining>, MiningResolveFailure> {
    let trace = RefCell::new(ObservationTrace::default());
    let result = resolve_mine_inner(actor, control, &view.with_observation_trace(&trace));
    let trace = trace.into_inner();
    trace
        .check_capacity()
        .map_err(MiningResolveFailure::Trusted)?;
    let mut resolved = result?;
    if let Some(resolved) = &mut resolved {
        resolved.txn.read_basis = Some(
            view.mutation_basis(actor, &trace)
                .map_err(MiningResolveFailure::Trusted)?,
        );
    }
    Ok(resolved)
}

fn resolve_mine_inner(
    actor: ActorKey,
    control: &PlayerControl,
    view: &AuthorityReadView<'_>,
) -> Result<Option<ResolvedMining>, MiningResolveFailure> {
    if !control.actions().primary {
        return Ok(None);
    }
    let basis = actor_basis(view, actor).map_err(MiningResolveFailure::Trusted)?;
    let look = control.look();
    let direction = look_direction(look.yaw(), look.pitch());
    let Some(hit) = cast_interaction_ray(
        view,
        basis.dimension,
        basis.eye,
        direction,
        basis.reach,
        RuleReject::Wire(RejectReason::ChunkNotReady),
    )
    .map_err(MiningResolveFailure::from_preflight)?
    else {
        return Ok(None);
    };
    let observed = hit.observed;
    let inventory = *view
        .inventory(actor)
        .ok_or(MiningResolveFailure::Trusted(RuleReject::StaleObservation))?;
    let held = inventory.slots[usize::from(inventory.selected.get())];
    let spec = block_mining_spec(observed.block);
    if spec.hardness < 0.0 {
        return Err(MiningResolveFailure::Refused(RejectReason::ProtectedBlock));
    }
    let harvestable = has_correct_tool_for_drops(observed.block, held.item);
    let (writes, anchor) = mining_writes_checked(view, basis.dimension, observed)?;
    let mut stacks = Vec::new();
    let mut containers = Vec::new();
    if observed.block == CHEST_BLOCK || observed.block == FURNACE_BLOCK {
        let record = capture_container(
            view,
            basis.dimension,
            observed.pos,
            observed.block,
            RuleReject::Wire(RejectReason::ChunkNotReady),
        )
        .map_err(MiningResolveFailure::from_preflight)?;
        if harvestable {
            stacks.push(output_stack(
                block_drop(observed.block)
                    .standard_item()
                    .expect("registered container"),
                1,
            ));
        }
        stacks.extend(container_stacks(&record));
        containers.push(CapturedContainer {
            key: chunk_key(basis.dimension, observed.pos),
            record,
        });
    } else {
        match block_drop(observed.block) {
            BlockDrop::ShortGrassSeeds => {
                let seed = view
                    .environment()
                    .ok_or(MiningResolveFailure::Trusted(RuleReject::StaleObservation))?
                    .seed;
                if harvest::short_grass(seed, u32::from(basis.dimension.get()), observed.pos) {
                    stacks.push(output_stack(ITEM_WHEAT_SEEDS, 1));
                }
            }
            BlockDrop::LeavesSapling => {
                let seed = view
                    .environment()
                    .ok_or(MiningResolveFailure::Trusted(RuleReject::StaleObservation))?
                    .seed;
                if harvest::leaf_sapling(seed, u32::from(basis.dimension.get()), observed.pos) {
                    stacks.push(output_stack(ITEM_SAPLING, 1));
                }
            }
            BlockDrop::GravelOrFlint if harvestable && spec.drops_without_silk_touch => {
                let seed = view
                    .environment()
                    .ok_or(MiningResolveFailure::Trusted(RuleReject::StaleObservation))?
                    .seed;
                let dimension = u32::from(basis.dimension.get());
                let item = if harvest::gravel_flint(seed, view.tick(), dimension, observed.pos) {
                    ITEM_FLINT
                } else {
                    ITEM_GRAVEL
                };
                stacks.push(output_stack(item, 1));
            }
            BlockDrop::Standard(item) if harvestable && spec.drops_without_silk_touch => {
                let seed = view
                    .environment()
                    .ok_or(MiningResolveFailure::Trusted(RuleReject::StaleObservation))?
                    .seed;
                let dimension = u32::from(basis.dimension.get());
                match observed.block {
                    WHEAT_MATURE => {
                        let (wheat, seeds) =
                            harvest::wheat(seed, view.tick(), dimension, observed.pos);
                        stacks.push(output_stack(item, wheat));
                        stacks.push(output_stack(ITEM_WHEAT_SEEDS, seeds));
                    }
                    POTATO_MATURE => {
                        stacks.push(output_stack(
                            item,
                            harvest::potato(seed, view.tick(), dimension, observed.pos),
                        ));
                        if harvest::poison_potato(seed, view.tick(), dimension, observed.pos) {
                            stacks.push(output_stack(ITEM_POISONOUS_POTATO, 1));
                        }
                    }
                    CARROT_MATURE => stacks.push(output_stack(
                        item,
                        harvest::carrot(seed, view.tick(), dimension, observed.pos),
                    )),
                    COPPER_ORE | DEEPSLATE_COPPER_ORE => stacks.push(output_stack(
                        item,
                        harvest::copper_ore(seed, view.tick(), dimension, observed.pos),
                    )),
                    REDSTONE_ORE | DEEPSLATE_REDSTONE_ORE => stacks.push(output_stack(
                        item,
                        harvest::redstone_ore(seed, view.tick(), dimension, observed.pos),
                    )),
                    LAPIS_ORE | DEEPSLATE_LAPIS_ORE => stacks.push(output_stack(
                        item,
                        harvest::lapis_ore(seed, view.tick(), dimension, observed.pos),
                    )),
                    _ => stacks.push(output_stack(item, 1)),
                }
            }
            BlockDrop::Standard(_) | BlockDrop::GravelOrFlint | BlockDrop::None => {}
        }
    }
    let patch = wear_selected_tool(&inventory, observed.block)
        .map(|after| {
            InventoryPatch::try_new(actor, inventory, after).map_err(MiningResolveFailure::Trusted)
        })
        .transpose()?;
    let drops = if stacks.is_empty() {
        None
    } else {
        let batch = DropBatch::try_new(
            DropSource::Mining {
                actor,
                target: anchor,
                tick: view.tick(),
            },
            basis.dimension,
            block_center(anchor),
            stacks,
            basis.drop_pickup_delay,
        )
        .map_err(MiningResolveFailure::Trusted)?;
        view.check_drop_batch(&batch).map_err(|error| match error {
            RuleReject::Wire(
                reason @ (RejectReason::DropCapacity | RejectReason::ChunkNotReady),
            ) => MiningResolveFailure::Refused(reason),
            other => MiningResolveFailure::Trusted(other),
        })?;
        Some(batch)
    };
    let txn = BlockTxn {
        producer: MutationProducer::Actor(actor),
        tick: view.tick(),
        read_basis: None,
        writes,
        inventory: patch,
        containers,
        drops,
        mining: None,
    };
    Ok(Some(ResolvedMining { txn }))
}
