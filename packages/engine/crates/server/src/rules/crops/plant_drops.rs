use super::*;

/// The flood and footprint branches use one source-compatible plant policy.
/// Human mining has different mature root yields and is deliberately separate.
pub(crate) fn environment_plant_outputs(
    seed: i64,
    tick: u64,
    dimension: Dimension,
    pos: BlockPos,
    block: u16,
) -> Option<Vec<ItemStack>> {
    let stack = |item, count| ItemStack {
        item,
        count,
        durability: 0,
    };
    Some(match block {
        37..=43 => vec![stack(34, 1)],
        WHEAT_MATURE => {
            let (wheat, seeds) = harvest::wheat(seed, tick, dimension.get().into(), pos);
            vec![stack(35, wheat), stack(34, seeds)]
        }
        46..=53 => vec![stack(40, 1)],
        54..=61 => vec![stack(41, 1)],
        89 => vec![stack(57, 1)],
        _ => return None,
    })
}
pub(super) fn plant_drop_batch(
    ctx: &TickContext<'_>,
    observed: BlockObservation,
    stacks: Vec<ItemStack>,
) -> Option<DropBatch> {
    let delay = ctx.read().environment()?.tunables.drop_pickup_delay_ticks();
    let pos = observed.pos;
    DropBatch::try_new(
        DropSource::System {
            rule: SystemRule::Footprint,
            tick: ctx.read().tick(),
            target: pos,
        },
        observed.key.dimension,
        FiniteVec3::try_new([
            pos.x() as f32 + 0.5,
            pos.y() as f32 + 0.5,
            pos.z() as f32 + 0.5,
        ])
        .ok()?,
        stacks,
        delay,
    )
    .ok()
}
