use super::*;

/// Water source through level seven, mirrored beside the farmland
/// provider's own range.
fn is_fluid(block: u16) -> bool {
    (27..=34).contains(&block)
}

/// Dry through wet farmland, mirrored beside the farmland provider's own
/// range.
fn is_farmland(block: u16) -> bool {
    (35..=36).contains(&block)
}

/// Feeds the carried fluid update queue from staged block writes, mirroring
/// the source unified enqueue facade (`EnqueueBlockWrite` in
/// `packages/server/sim/realm/environment.go`): every changed cell plus its
/// six neighbors queues due now, so the update phase below evaluates this
/// tick's dirt alongside the carried queue. Due now rather than now plus the
/// flow delay because only carried dues survive the tick: requeues the update
/// stages at now plus the flow delay wait out their ticks on the authority.
pub fn feed_fluid_schedule(
    schedule: &mut fluids::FluidSchedule,
    context: &TickContext<'_>,
    tick: u64,
) {
    for observed in context.changed_blocks() {
        schedule.enqueue_fluid(observed.key, observed.pos, tick);
        for (dx, dy, dz) in SIX_NEIGHBORS {
            let (Some(x), Some(y), Some(z)) = (
                observed.pos.x().checked_add(dx),
                observed.pos.y().checked_add(dy),
                observed.pos.z().checked_add(dz),
            ) else {
                continue;
            };
            schedule.enqueue_fluid(
                ChunkKey {
                    dimension: observed.key.dimension,
                    pos: ChunkPos::new(x >> 4, z >> 4),
                },
                BlockPos::new(x, y, z),
                tick,
            );
        }
    }
}

/// Feeds the carried farmland candidate queue from staged block writes,
/// following the moisture half of the same source facade: a fresh farmland
/// cell queues one candidate, a fluid cell wakes its hydration window, both
/// due now. The facade keys both arms on the (old, new) pair, but the staged
/// overlay carries only the new value, so the arms fire on the new value
/// instead. Over-enqueueing is safe: inspection is exact and every charge
/// stays inside the frozen budgets.
pub fn feed_farmland_schedule(
    schedule: &mut farmland::FarmlandSchedule,
    context: &TickContext<'_>,
    tick: u64,
) {
    for observed in context.changed_blocks() {
        if is_farmland(observed.block) {
            schedule.enqueue_candidate(observed.key, observed.pos, tick);
        }
        if is_fluid(observed.block) {
            schedule.enqueue_candidate_window(observed.key, observed.pos, tick);
        }
    }
}
