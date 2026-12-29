use domain::blocks::{AIR, BlockId, VerticalDirection, state_of};
use domain::{BlockPos, FiniteVec3};
use storage::ItemStack;

use super::concrete::concrete_touches_water;
use crate::core::contracts::{
    BlockTxn, BlockWrite, DropBatch, DropSource, FallingBlockRecord, RuleEffect, ServerError,
    SystemRule,
};
use crate::core::mutation::falling_block_drop_item;
use crate::core::state::TickContext;

fn remove(before: &FallingBlockRecord) -> RuleEffect {
    RuleEffect::FallingBlock {
        before: Some(before.clone()),
        after: None,
    }
}

fn remove_with_optional_drop(
    ctx: &mut TickContext<'_>,
    tick: u64,
    before: &FallingBlockRecord,
    updated: &FallingBlockRecord,
    landing_pos: BlockPos,
) -> Result<(), ServerError> {
    let drop_batch = if updated.drop_item && !updated.cancel_drop {
        falling_block_drop_item(updated.block_state).and_then(|item| {
            let pickup_delay = ctx
                .read()
                .environment()
                .map_or(10, |env| env.tunables.drop_pickup_delay_ticks());
            let origin = FiniteVec3::try_new([
                landing_pos.x() as f32 + 0.5,
                landing_pos.y() as f32 + 0.5,
                landing_pos.z() as f32 + 0.5,
            ])
            .ok()?;
            let batch = DropBatch::try_new(
                DropSource::System {
                    rule: SystemRule::FallingBlock,
                    tick,
                    target: landing_pos,
                },
                updated.dimension,
                origin,
                vec![ItemStack {
                    item,
                    count: 1,
                    durability: 0,
                }],
                pickup_delay,
            )
            .ok()?;
            ctx.read().check_drop_batch(&batch).ok().map(|()| batch)
        })
    } else {
        None
    };

    let effect = match drop_batch {
        Some(batch) => RuleEffect::Compound(vec![remove(before), RuleEffect::Drops(batch)]),
        None => remove(before),
    };
    ctx.stage(effect).map_err(|_| ServerError::Internal {
        invariant: "falling block broken landing stage",
    })
}

/// Settles a falling block that timed out or drifted outside the world bounds.
pub(super) fn settle_timeout(
    ctx: &mut TickContext<'_>,
    tick: u64,
    before: &FallingBlockRecord,
    updated: &FallingBlockRecord,
    landing_pos: BlockPos,
) -> Result<(), ServerError> {
    if updated.drop_item && !updated.cancel_drop && (-64..320).contains(&landing_pos.y()) {
        remove_with_optional_drop(ctx, tick, before, updated, landing_pos)
    } else {
        ctx.stage(remove(before))
            .map_err(|_| ServerError::Internal {
                invariant: "falling block timeout remove",
            })
    }
}

/// Settles a falling block that landed on support or solidified in water.
pub(super) fn settle_landing(
    ctx: &mut TickContext<'_>,
    tick: u64,
    before: &FallingBlockRecord,
    updated: &FallingBlockRecord,
    landing_pos: BlockPos,
    stuck_in_water: bool,
) -> Result<(), ServerError> {
    if updated.cancel_drop {
        return ctx
            .stage(remove(before))
            .map_err(|_| ServerError::Internal {
                invariant: "falling block shattered remove",
            });
    }

    let placement = if (-64..320).contains(&landing_pos.y()) {
        let view = ctx.read();
        view.observation(updated.dimension, landing_pos)
            .and_then(|obs| {
                let below = if landing_pos.y() > -64 {
                    view.block(
                        updated.dimension,
                        BlockPos::new(landing_pos.x(), landing_pos.y() - 1, landing_pos.z()),
                    )
                    .unwrap_or(AIR)
                } else {
                    AIR
                };
                let above = if landing_pos.y() + 1 < 320 {
                    view.block(
                        updated.dimension,
                        BlockPos::new(landing_pos.x(), landing_pos.y() + 1, landing_pos.z()),
                    )
                    .unwrap_or(AIR)
                } else {
                    AIR
                };
                let may_replace = world::can_falling_replace(obs.block);
                let is_concrete = world::concrete_solid_block(updated.block_state).is_some();
                let would_continue =
                    world::is_free_for_falling(below) && !(is_concrete && stuck_in_water);
                let can_survive = match state_of(updated.block_state) {
                    Some(state) if state.block() == BlockId::PointedDripstone => {
                        let dir = state.vertical_direction().expect("dripstone direction");
                        let behind = if dir == VerticalDirection::Down {
                            above
                        } else {
                            below
                        };
                        world::pointed_dripstone_can_survive(dir, behind)
                    }
                    _ => true,
                };
                if !(may_replace && can_survive && !would_continue) {
                    return None;
                }
                let placed = if let Some(solid) = world::concrete_solid_block(updated.block_state) {
                    if world::is_water(obs.block)
                        || concrete_touches_water(&view, updated.dimension, landing_pos)
                    {
                        solid
                    } else {
                        updated.block_state
                    }
                } else if let Some(waterlogged) = state_of(updated.block_state).and_then(|state| {
                    if world::is_water_source(obs.block) {
                        state.with_waterlogged(true)
                    } else {
                        None
                    }
                }) {
                    waterlogged.id()
                } else {
                    updated.block_state
                };
                Some((obs, placed))
            })
    } else {
        None
    };

    if let Some((obs, placed)) = placement {
        let write = BlockWrite::try_new(obs, placed).map_err(|_| ServerError::Internal {
            invariant: "falling block landing write",
        })?;
        let txn = BlockTxn::system(SystemRule::FallingBlock, tick, vec![write]);
        ctx.stage(RuleEffect::Compound(vec![
            remove(before),
            RuleEffect::Blocks(txn),
        ]))
        .map_err(|_| ServerError::Internal {
            invariant: "falling block landing commit",
        })
    } else if (-64..320).contains(&landing_pos.y()) {
        remove_with_optional_drop(ctx, tick, before, updated, landing_pos)
    } else {
        ctx.stage(remove(before))
            .map_err(|_| ServerError::Internal {
                invariant: "falling block out-of-world remove",
            })
    }
}
