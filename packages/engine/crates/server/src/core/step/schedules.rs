use super::*;

fn is_farmland(block: u16) -> bool {
    (35..=36).contains(&block)
}

pub fn feed_fluid_schedule(
    schedule: &mut fluids::FluidSchedule,
    context: &TickContext<'_>,
    due: u64,
) {
    let view = context.read();
    for observed in context.changed_blocks() {
        if world::is_water(observed.block) {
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
            if view
                .block(observed.key.dimension, neighbor)
                .is_some_and(world::is_water)
            {
                schedule.enqueue_fluid(
                    ChunkKey {
                        dimension: observed.key.dimension,
                        pos: ChunkPos::new(x >> 4, z >> 4),
                    },
                    neighbor,
                    due,
                );
            }
        }
    }
}

pub fn feed_farmland_schedule(
    schedule: &mut farmland::FarmlandSchedule,
    context: &TickContext<'_>,
    tick: u64,
) {
    for observed in context.changed_blocks() {
        if is_farmland(observed.block) {
            schedule.enqueue_candidate(observed.key, observed.pos, tick);
        }
        if world::is_water(observed.block) {
            schedule.enqueue_candidate_window(observed.key, observed.pos, tick);
        }
    }
}
