use std::cell::RefCell;

use domain::blocks::{BlockId, BlockState, state_of};
use domain::items::{
    ITEM_BONE_MEAL, ITEM_BROKEN_IRON_SHOVEL, ITEM_BROKEN_STONE_SHOVEL, ITEM_IRON_SHOVEL,
    ITEM_STONE_SHOVEL,
};
use domain::{BlockPos, Dimension, FiniteVec3};
use storage::ItemStack;

use super::{actor_basis, cast_ray};
use crate::core::contracts::{
    ActorKey, AuthorityInteraction, BlockTxn, BlockWrite, DropBatch, DropSource, InventoryPatch,
    MutationProducer, PhaseReport, ResolvedPlacement, ServerError, SystemRule,
};
use crate::core::interaction::look_direction;
use crate::core::state::{ObservationTrace, TickContext};
use crate::rules::harvest;

const REFUSAL: ServerError = ServerError::InvalidInput {
    field: "interaction",
};
pub(crate) const COMPOSTER_READY_TICKS: u64 = 20;

fn no_op_report() -> PhaseReport {
    PhaseReport {
        examined: 1,
        applied: 0,
        carried: 0,
        rejected: 0,
    }
}

fn applied_report() -> PhaseReport {
    PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    }
}

enum SurvivalAction {
    None,
    NoOp,
    ActorTxn(ResolvedPlacement),
    ComposterHarvest { write: BlockWrite, drops: DropBatch },
}

fn prepare_survival_interaction(
    ctx: &TickContext<'_>,
    actor: ActorKey,
    interaction: &AuthorityInteraction,
) -> Result<SurvivalAction, ServerError> {
    let trace = RefCell::new(ObservationTrace::default());
    let base = ctx.read();
    let view = base.with_observation_trace(&trace);
    let basis = actor_basis(&view, actor)?;
    let direction = look_direction(interaction.look.yaw(), interaction.look.pitch());
    let Some(hit) = cast_ray(&view, basis.dimension, basis.eye, direction, basis.reach)? else {
        return Err(REFUSAL);
    };
    let Some(state) = state_of(hit.observed.block) else {
        return Ok(SurvivalAction::None);
    };
    if !matches!(state.block(), BlockId::Campfire | BlockId::Composter) {
        return Ok(SurvivalAction::None);
    }
    if view
        .runtime(actor)
        .and_then(|runtime| runtime.controls)
        .is_some_and(|control| control.actions().sneaking)
    {
        return Err(REFUSAL);
    }
    match state.block() {
        BlockId::Campfire => {
            if state.lit() != Some(true) {
                return Ok(SurvivalAction::NoOp);
            }
            let inventory = *view.inventory(actor).ok_or(REFUSAL)?;
            let slot = usize::from(inventory.selected.get());
            let stack = inventory.slots[slot];
            if !domain::mining::is_intact_shovel(stack.item)
                || stack.count != 1
                || stack.durability == 0
            {
                return Ok(SurvivalAction::NoOp);
            }
            let next_block = state.with_lit(false).ok_or(REFUSAL)?.id();
            let write = BlockWrite::try_new(hit.observed, next_block).map_err(|_| REFUSAL)?;
            let mut after = inventory;
            after.slots[slot] = if stack.durability > 1 {
                ItemStack {
                    item: stack.item,
                    count: 1,
                    durability: stack.durability - 1,
                }
            } else {
                let broken = match stack.item {
                    ITEM_STONE_SHOVEL => ITEM_BROKEN_STONE_SHOVEL,
                    ITEM_IRON_SHOVEL => ITEM_BROKEN_IRON_SHOVEL,
                    _ => return Err(REFUSAL),
                };
                ItemStack {
                    item: broken,
                    count: 1,
                    durability: 0,
                }
            };
            let patch = InventoryPatch::try_new(actor, inventory, after).map_err(|_| REFUSAL)?;
            trace.borrow().check_capacity().map_err(|_| REFUSAL)?;
            let read_basis = view
                .mutation_basis(actor, &trace.borrow())
                .map_err(|_| REFUSAL)?;
            Ok(SurvivalAction::ActorTxn(ResolvedPlacement {
                txn: BlockTxn {
                    producer: MutationProducer::Actor(actor),
                    tick: view.tick(),
                    read_basis: Some(read_basis),
                    writes: vec![write],
                    inventory: Some(patch),
                    containers: Vec::new(),
                    drops: None,
                    mining: None,
                },
            }))
        }
        BlockId::Composter => {
            let level = state.composter_level().ok_or(REFUSAL)?;
            if level == 8 {
                let next_block = BlockState::composter(0).expect("composter level 0").id();
                let write = BlockWrite::try_new(hit.observed, next_block).map_err(|_| REFUSAL)?;
                let env = view.environment().ok_or(REFUSAL)?;
                let pos = hit.observed.pos;
                let drop_target = if pos.y() + 1 < domain::MAX_Y {
                    BlockPos::new(pos.x(), pos.y() + 1, pos.z())
                } else {
                    pos
                };
                let origin = FiniteVec3::try_new([
                    drop_target.x() as f32 + 0.5,
                    drop_target.y() as f32 + 0.5,
                    drop_target.z() as f32 + 0.5,
                ])
                .map_err(|_| REFUSAL)?;
                let drops = DropBatch::try_new(
                    DropSource::System {
                        rule: SystemRule::Support,
                        tick: view.tick(),
                        target: drop_target,
                    },
                    basis.dimension,
                    origin,
                    vec![ItemStack {
                        item: ITEM_BONE_MEAL,
                        count: 1,
                        durability: 0,
                    }],
                    env.tunables.drop_pickup_delay_ticks(),
                )
                .map_err(|_| REFUSAL)?;
                return Ok(SurvivalAction::ComposterHarvest { write, drops });
            }
            if level >= 7 {
                return Ok(SurvivalAction::NoOp);
            }
            let inventory = *view.inventory(actor).ok_or(REFUSAL)?;
            let slot = usize::from(inventory.selected.get());
            let stack = inventory.slots[slot];
            let Some(chance) = domain::mining::compost_chance_percent(stack.item) else {
                return Ok(SurvivalAction::NoOp);
            };
            if stack.count == 0 {
                return Ok(SurvivalAction::NoOp);
            }
            let env = view.environment().ok_or(REFUSAL)?;
            let mut after = inventory;
            after.slots[slot] = if stack.count == 1 {
                ItemStack::default()
            } else {
                ItemStack {
                    item: stack.item,
                    count: stack.count - 1,
                    durability: stack.durability,
                }
            };
            let succeeded = harvest::composter_fill(
                env.seed,
                view.tick(),
                u32::from(basis.dimension.get()),
                hit.observed.pos,
                level,
                chance,
            );
            let writes = if succeeded {
                let next_block = BlockState::composter(level + 1)
                    .expect("composter level <= 7")
                    .id();
                vec![BlockWrite::try_new(hit.observed, next_block).map_err(|_| REFUSAL)?]
            } else {
                Vec::new()
            };
            let patch = InventoryPatch::try_new(actor, inventory, after).map_err(|_| REFUSAL)?;
            trace.borrow().check_capacity().map_err(|_| REFUSAL)?;
            let read_basis = view
                .mutation_basis(actor, &trace.borrow())
                .map_err(|_| REFUSAL)?;
            Ok(SurvivalAction::ActorTxn(ResolvedPlacement {
                txn: BlockTxn {
                    producer: MutationProducer::Actor(actor),
                    tick: view.tick(),
                    read_basis: Some(read_basis),
                    writes,
                    inventory: Some(patch),
                    containers: Vec::new(),
                    drops: None,
                    mining: None,
                },
            }))
        }
        _ => Ok(SurvivalAction::None),
    }
}

pub(super) fn try_settle_survival_interaction(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    interaction: &AuthorityInteraction,
) -> Result<Option<PhaseReport>, ServerError> {
    match prepare_survival_interaction(ctx, actor, interaction)? {
        SurvivalAction::None => Ok(None),
        SurvivalAction::NoOp => Ok(Some(no_op_report())),
        SurvivalAction::ActorTxn(resolved) => {
            ctx.transaction().try_place(resolved).map_err(|_| REFUSAL)?;
            ctx.record_inventory_publication_dirty(interaction.session);
            Ok(Some(applied_report()))
        }
        SurvivalAction::ComposterHarvest { write, drops } => {
            ctx.transaction()
                .try_system_with_drops(SystemRule::Support, vec![write], drops)
                .map_err(|_| REFUSAL)?;
            Ok(Some(applied_report()))
        }
    }
}

pub(crate) fn advance_composter_ready(
    ctx: &mut TickContext<'_>,
    tick: u64,
) -> Result<(), ServerError> {
    let mut ready = ctx.take_composter_ready();
    if ready.is_empty() {
        return Ok(());
    }
    let due: Vec<(Dimension, BlockPos)> = ready
        .iter()
        .filter_map(|(&coord, &ready_tick)| (ready_tick <= tick).then_some(coord))
        .collect();
    if due.is_empty() {
        ctx.restore_composter_ready(ready);
        return Ok(());
    }
    let mut writes = Vec::new();
    {
        let view = ctx.read();
        for (dim, pos) in due {
            let Some(obs) = view.observation(dim, pos) else {
                continue;
            };
            ready.remove(&(dim, pos));
            if state_of(obs.block).and_then(BlockState::composter_level) == Some(7) {
                let target = BlockState::composter(8).expect("composter level 8").id();
                if let Ok(write) = BlockWrite::try_new(obs, target) {
                    writes.push(write);
                }
            }
        }
    }
    ctx.restore_composter_ready(ready);
    if !writes.is_empty() {
        ctx.transaction()
            .try_system(SystemRule::Support, writes)
            .map_err(|_| ServerError::Internal {
                invariant: "composter ready advance",
            })?;
    }
    Ok(())
}

pub(crate) fn record_composter_ready(ctx: &mut TickContext<'_>, tick: u64) {
    let changed = ctx.changed_blocks();
    let ready = ctx.composter_ready_mut();
    for observed in changed {
        let coord = (observed.key.dimension, observed.pos);
        if state_of(observed.block).and_then(BlockState::composter_level) == Some(7) {
            ready
                .entry(coord)
                .or_insert_with(|| tick.saturating_add(COMPOSTER_READY_TICKS));
        } else {
            ready.remove(&coord);
        }
    }
}
