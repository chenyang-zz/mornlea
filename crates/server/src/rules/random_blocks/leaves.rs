use domain::blocks::{AIR, WATER_SOURCE, state_of};
use domain::{Dimension, FiniteVec3};
use storage::ItemStack;

use crate::core::contracts::{
    BlockObservation, BlockWrite, DropBatch, DropSource, EnvironmentState, SystemRule,
};
use crate::core::state::TickContext;

pub(super) enum LeafDecay {
    NotDecaying,
    Deferred,
    Decayed,
}

pub(super) fn settle_leaf_decay(
    ctx: &mut TickContext<'_>,
    env: &EnvironmentState,
    dim: Dimension,
    old: BlockObservation,
) -> LeafDecay {
    let Some(state) = state_of(old.block) else {
        return LeafDecay::NotDecaying;
    };
    if !state.block().is_leaves()
        || state.leaf_distance() != Some(7)
        || state.persistent() != Some(false)
    {
        return LeafDecay::NotDecaying;
    }
    let Some(species) = state.block().wood_species() else {
        return LeafDecay::NotDecaying;
    };
    let replacement = if state.is_waterlogged() {
        WATER_SOURCE
    } else {
        AIR
    };
    let pos = old.pos;
    if crate::rules::harvest::leaf_sapling(env.seed, u32::from(dim.get()), pos) {
        let Ok(clear) = BlockWrite::try_new(old, replacement) else {
            return LeafDecay::Deferred;
        };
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
                item: species.sapling_item(),
                count: 1,
                durability: 0,
            }],
            pickup_delay: env.tunables.drop_pickup_delay_ticks(),
        };
        return if ctx
            .transaction()
            .try_system_with_drops(SystemRule::RandomBlock, vec![clear], drops)
            .is_ok()
        {
            LeafDecay::Decayed
        } else {
            LeafDecay::Deferred
        };
    }
    if super::write(ctx, old, replacement) {
        LeafDecay::Decayed
    } else {
        LeafDecay::Deferred
    }
}
