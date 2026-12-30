use super::super::crops::environment_plant_outputs;
use super::*;
use domain::blocks::{BlockState, state_of};
use engine::native::contracts::fluid::FluidState;
use storage::ItemStack;

fn fluid_wash_outputs(
    seed: i64,
    now: u64,
    dimension: Dimension,
    pos: BlockPos,
    block: u16,
) -> Option<Vec<ItemStack>> {
    if let Some(item) = match domain::blocks::block_id(block) {
        Some(domain::blocks::BlockId::Torch) => Some(domain::items::ITEM_TORCH),
        Some(domain::blocks::BlockId::RedstoneTorch) => Some(domain::items::ITEM_REDSTONE_TORCH),
        Some(domain::blocks::BlockId::SoulTorch) => Some(domain::items::ITEM_SOUL_TORCH),
        _ => None,
    } {
        return Some(vec![ItemStack {
            item,
            count: 1,
            durability: 0,
        }]);
    }
    environment_plant_outputs(seed, now, dimension, pos, block)
}

fn chunk_key(dimension: Dimension, pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: chunk_of(pos),
    }
}

pub fn update(
    schedule: &mut FluidSchedule,
    ctx: &mut TickContext<'_>,
    now: u64,
    delay: u64,
) -> Result<PhaseReport, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput { field: "fluid" };
    let Some(environment) = ctx.read().environment().cloned() else {
        return Err(ServerError::InvalidInput {
            field: "environment",
        });
    };
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    let mut batch = std::mem::take(&mut schedule.due_batch);
    let result = (|| -> Result<(), ServerError> {
        for dimension in SORTED_DIMENSIONS {
            batch.clear();
            let slot = dimension_slot(dimension);
            while let Some((pos, item_due, scheduled_kind)) = schedule.fluid[slot].pop_due(now) {
                if ctx.charge(WorkKind::FluidUpdates(dimension), 1).is_err() {
                    schedule.fluid[slot].insert(pos, scheduled_kind, item_due);
                    report.carried += schedule.fluid[slot].count_due(now);
                    break;
                }
                batch.push((pos, scheduled_kind));
            }
            if batch.is_empty() {
                continue;
            }
            report.examined += batch.len();
            let fast_lava = dimension.facts().fast_lava();
            for &(pos, scheduled_kind) in &batch {
                if let Some(expected) = scheduled_kind {
                    let live_kind = ctx
                        .read()
                        .block(dimension, pos)
                        .and_then(|block| world::block_fluid_info(block).fluid_kind());
                    if live_kind != Some(expected) {
                        continue;
                    }
                }
                if settle_lava_reaction_at(ctx, dimension, pos, schedule.active_scope.as_deref())? {
                    report.applied += 1;
                    let view = ctx.read();
                    for (dx, dy, dz) in SIX_NEIGHBORS {
                        let Some(neighbor) = checked_add_pos(pos, dx, dy, dz) else {
                            continue;
                        };
                        if let Some(block) = view.block(dimension, neighbor)
                            && let Some((kind, neighbor_due)) =
                                fluid_schedule_for(dimension, block, now, delay)
                        {
                            schedule.enqueue_fluid_kind(
                                chunk_key(dimension, neighbor),
                                neighbor,
                                kind,
                                neighbor_due,
                            );
                        }
                    }
                    continue;
                }
                let step = {
                    let view = ctx.read();
                    let mut reader = AuthorityFluidReader::new(
                        &view,
                        dimension,
                        schedule.active_scope.as_deref(),
                    );
                    tick_fluid_cell(&mut reader, [pos.x(), pos.y(), pos.z()], fast_lava)
                };
                let mut changed = [pos; 6];
                let mut changed_len = 0_usize;
                let mut retry_self = false;
                let mut non_drop_writes: Vec<BlockWrite> = Vec::new();
                if let Some(next_state) = step.self_write {
                    let next_block = world::fluid_state_to_block(next_state);
                    let observed = ctx.read().observation(dimension, pos);
                    if let Some(obs) = observed
                        && !state_of(obs.block).is_some_and(BlockState::is_waterlogged)
                        && obs.block != next_block
                    {
                        let write = BlockWrite::try_new(obs, next_block).map_err(|_| REFUSAL)?;
                        non_drop_writes.push(write);
                        changed[changed_len] = pos;
                        changed_len += 1;
                    }
                }
                for spread in step.spread_writes() {
                    let target = BlockPos::new(spread.pos[0], spread.pos[1], spread.pos[2]);
                    if !schedule.in_scope(dimension, target) {
                        continue;
                    }
                    let Some(observed) = ctx.read().observation(dimension, target) else {
                        continue;
                    };
                    let observed_state = state_of(observed.block);
                    if observed_state.is_some_and(BlockState::is_waterlogged) {
                        continue;
                    }
                    let (next_block, waterlogged_target) =
                        if let Some(state) = observed_state.filter(|st| st.can_waterlog()) {
                            let FluidTargetAction::SetFluid(FluidState::Source(FluidKind::Water)) =
                                spread.action
                            else {
                                continue;
                            };
                            let Some(waterlogged) = state.flood_with_water() else {
                                continue;
                            };
                            (waterlogged.id(), true)
                        } else {
                            let block = match spread.action {
                                FluidTargetAction::SetFluid(state) => {
                                    world::fluid_state_to_block(state)
                                }
                                FluidTargetAction::SolidifyStone => domain::blocks::STONE,
                            };
                            (block, false)
                        };
                    if observed.block == next_block {
                        continue;
                    }
                    let write = BlockWrite::try_new(observed, next_block).map_err(|_| REFUSAL)?;
                    let wash_stacks = if waterlogged_target {
                        None
                    } else {
                        fluid_wash_outputs(environment.seed, now, dimension, target, observed.block)
                    };
                    if let Some(stacks) = wash_stacks {
                        let drops = DropBatch::try_new(
                            DropSource::System {
                                rule: SystemRule::Fluid,
                                tick: ctx.read().tick(),
                                target,
                            },
                            dimension,
                            FiniteVec3::try_new([
                                target.x() as f32 + 0.5,
                                target.y() as f32 + 0.5,
                                target.z() as f32 + 0.5,
                            ])
                            .map_err(|_| REFUSAL)?,
                            stacks,
                            environment.tunables.drop_pickup_delay_ticks(),
                        )
                        .map_err(|_| REFUSAL)?;
                        match ctx.read().check_drop_batch(&drops) {
                            Ok(()) => {}
                            Err(RuleReject::Wire(RejectReason::DropCapacity)) => {
                                retry_self = true;
                                continue;
                            }
                            Err(_) => return Err(REFUSAL),
                        }
                        match ctx.transaction().try_system_with_drops(
                            SystemRule::Fluid,
                            vec![write],
                            drops,
                        ) {
                            Ok(_) => {}
                            Err(RuleReject::Wire(RejectReason::DropCapacity)) => {
                                retry_self = true;
                                continue;
                            }
                            Err(_) => return Err(REFUSAL),
                        }
                        changed[changed_len] = target;
                        changed_len += 1;
                        report.applied += 1;
                    } else {
                        non_drop_writes.push(write);
                        changed[changed_len] = target;
                        changed_len += 1;
                    }
                }
                if !non_drop_writes.is_empty() {
                    let count = non_drop_writes.len();
                    ctx.transaction()
                        .try_system(SystemRule::Fluid, non_drop_writes)
                        .map_err(|_| REFUSAL)?;
                    report.applied += count;
                }
                let mut reacted = Vec::new();
                for &cell in &changed[..changed_len] {
                    report.applied += settle_reactions_around(
                        ctx,
                        dimension,
                        cell,
                        schedule.active_scope.as_deref(),
                        &mut reacted,
                    )?;
                }
                let view = ctx.read();
                if (step.requeue_self || retry_self)
                    && let Some(block) = view.block(dimension, pos)
                    && let Some((kind, self_due)) = fluid_schedule_for(dimension, block, now, delay)
                {
                    schedule.enqueue_fluid_kind(chunk_key(dimension, pos), pos, kind, self_due);
                }
                for &cell in changed[..changed_len].iter().chain(reacted.iter()) {
                    if let Some(block) = view.block(dimension, cell) {
                        if let Some((kind, cell_due)) =
                            fluid_schedule_for(dimension, block, now, delay)
                        {
                            schedule.enqueue_fluid_kind(
                                chunk_key(dimension, cell),
                                cell,
                                kind,
                                cell_due,
                            );
                        } else {
                            schedule.cancel_fluid(dimension, cell);
                        }
                    }
                    for (dx, dy, dz) in SIX_NEIGHBORS {
                        let Some(neighbor) = checked_add_pos(cell, dx, dy, dz) else {
                            continue;
                        };
                        if let Some(block) = view.block(dimension, neighbor)
                            && let Some((kind, neighbor_due)) =
                                fluid_schedule_for(dimension, block, now, delay)
                        {
                            schedule.enqueue_fluid_kind(
                                chunk_key(dimension, neighbor),
                                neighbor,
                                kind,
                                neighbor_due,
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    })();
    batch.clear();
    schedule.due_batch = batch;
    result?;
    Ok(report)
}
