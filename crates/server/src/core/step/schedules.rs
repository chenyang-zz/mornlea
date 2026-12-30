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
        if let Some((kind, due)) = fluids::fluid_schedule_for(dim, observed.block, now, base_delay)
        {
            schedule.enqueue_fluid_kind(observed.key, observed.pos, kind, due);
        } else {
            schedule.cancel_fluid(dim, observed.pos);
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
                && let Some((kind, due)) = fluids::fluid_schedule_for(dim, block, now, base_delay)
            {
                schedule.enqueue_fluid_kind(
                    ChunkKey {
                        dimension: dim,
                        pos: ChunkPos::new(x >> 4, z >> 4),
                    },
                    neighbor,
                    kind,
                    due,
                );
            }
        }
    }
}

pub fn feed_gravity_schedule(
    schedule: &mut falling_blocks::GravitySchedule,
    context: &TickContext<'_>,
    now: u64,
) {
    use domain::blocks::{AIR, BlockId, VerticalDirection, state_of};

    let view = context.read();
    let mut visited = BTreeSet::new();
    for observed in context.changed_blocks() {
        let dim = observed.key.dimension;
        let mut candidates = [None; 7];
        candidates[0] = Some(observed.pos);
        for (slot, (dx, dy, dz)) in candidates[1..].iter_mut().zip(SIX_NEIGHBORS) {
            if let (Some(x), Some(y), Some(z)) = (
                observed.pos.x().checked_add(dx),
                observed.pos.y().checked_add(dy),
                observed.pos.z().checked_add(dz),
            ) && (-64..320).contains(&y)
            {
                *slot = Some(BlockPos::new(x, y, z));
            }
        }
        for candidate in candidates.into_iter().flatten() {
            if !visited.insert((dim, candidate)) {
                continue;
            }
            let Some(block) = view.block(dim, candidate) else {
                continue;
            };
            if let Some(delay) = world::gravity_fall_delay(block) {
                schedule.enqueue(dim, candidate, now.saturating_add(delay));
            } else if let Some(state) = state_of(block)
                && state.block() == BlockId::PointedDripstone
            {
                let dir = state.vertical_direction().expect("dripstone direction");
                let behind_y = match dir {
                    VerticalDirection::Up => candidate.y() - 1,
                    VerticalDirection::Down => candidate.y() + 1,
                };
                let behind = if (-64..320).contains(&behind_y) {
                    view.block(dim, BlockPos::new(candidate.x(), behind_y, candidate.z()))
                        .unwrap_or(AIR)
                } else {
                    AIR
                };
                if !world::pointed_dripstone_can_survive(dir, behind) {
                    let delay = match dir {
                        VerticalDirection::Down => 2,
                        VerticalDirection::Up => 1,
                    };
                    schedule.enqueue(dim, candidate, now.saturating_add(delay));
                } else {
                    schedule.cancel(dim, candidate);
                }
            } else {
                schedule.cancel(dim, candidate);
            }
        }
    }
}

pub fn feed_fire_schedule(schedule: &mut fire::FireSchedule, context: &TickContext<'_>, now: u64) {
    use domain::blocks::{BlockId, block_id};

    let seed = context
        .read()
        .environment()
        .map_or(0, |environment| environment.seed);
    for observed in context.changed_blocks() {
        let dim = observed.key.dimension;
        if block_id(observed.block) == Some(BlockId::Fire) {
            let delay = fire::fire_tick_delay(seed, now, dim, observed.pos);
            let _ = schedule.enqueue_if_absent(dim, observed.pos, now.saturating_add(delay));
        } else {
            schedule.cancel(dim, observed.pos);
        }
    }
}
