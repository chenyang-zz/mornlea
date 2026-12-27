use domain::blocks::{AIR, BlockId, state_of};
use domain::items::ITEM_SAPLING;
use domain::{Dimension, FiniteVec3};
use storage::ItemStack;

use crate::core::contracts::{
    BlockObservation, BlockWrite, DropBatch, DropSource, EnvironmentState, SystemRule,
};
use crate::core::state::TickContext;

/// Decays non-persistent leaves at distance 7 on random ticks, rolling an optional sapling drop.
/// Returns `Some(applied)` only when the leaf cell is eligible for decay; non-decaying leaves
/// return `None` so canopy snow rules still run on the cell.
pub(super) fn settle_leaf_decay(
    ctx: &mut TickContext<'_>,
    env: &EnvironmentState,
    dim: Dimension,
    old: BlockObservation,
) -> Option<usize> {
    let state = state_of(old.block)?;
    if state.block() != BlockId::Leaves
        || state.leaf_distance() != Some(7)
        || state.persistent() != Some(false)
    {
        return None;
    }
    let pos = old.pos;
    if crate::rules::harvest::leaf_sapling(env.seed, u32::from(dim.get()), pos)
        && let Ok(clear) = BlockWrite::try_new(old, AIR)
    {
        let drops = DropBatch {
            source: DropSource::System {
                rule: SystemRule::RandomBlock,
                tick: ctx.read().tick(),
                target: pos,
            },
            dimension: dim,
            origin: FiniteVec3::try_new([
                pos.x() as f32 + 0.5,
                pos.y() as f32 + 0.5,
                pos.z() as f32 + 0.5,
            ])
            .expect("finite cell center"),
            stacks: vec![ItemStack {
                item: ITEM_SAPLING,
                count: 1,
                durability: 0,
            }],
            pickup_delay: env.tunables.drop_pickup_delay_ticks(),
        };
        if ctx
            .transaction()
            .try_system_with_drops(SystemRule::RandomBlock, vec![clear], drops)
            .is_ok()
        {
            return Some(1);
        }
    }
    Some(usize::from(super::write(ctx, old, AIR)))
}
