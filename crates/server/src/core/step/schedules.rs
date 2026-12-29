use super::*;

pub fn feed_fluid_schedule(
    schedule: &mut fluids::FluidSchedule,
    context: &TickContext<'_>,
    now: u64,
    base_delay: u64,
) {
    let view = context.read();
    for observed in context.changed_blocks() {
        let dim = observed.key.dimension;
        if let Some(due) = fluids::fluid_due_for(dim, observed.block, now, base_delay) {
            schedule.enqueue_fluid(observed.key, observed.pos, due);
        }
        for (dx, dy, dz) in SIX_NEIGHBORS {
            let (Some(x), Some(y), Some(z)) = (
                observed.pos.x().checked_add(dx),
                observed.pos.y().checked_add(dy),
                observed.pos.z().checked_add(dz),
            ) else {
                continue;
            };
            let neighbor = BlockPos::new(x, y, z);
            if let Some(block) = view.block(dim, neighbor)
                && let Some(due) = fluids::fluid_due_for(dim, block, now, base_delay)
            {
                schedule.enqueue_fluid(
                    ChunkKey {
                        dimension: dim,
                        pos: ChunkPos::new(x >> 4, z >> 4),
                    },
                    neighbor,
                    due,
                );
            }
        }
    }
}
