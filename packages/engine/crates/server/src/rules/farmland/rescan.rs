use super::*;

/// Full-chunk rescan tail: drops out-of-scope pending chunks without reads,
/// then scans each pending halo head-first with the shared cursor while the
/// read budget left over from the candidate pass lasts.
///
/// Every scanned cell charges one [`WorkKind::FarmlandReads`] unit; a refused
/// charge pauses with the cursor unmoved, so the halo resumes whole next
/// tick. A discovered in-scope Ready farmland cell re-seeds as a candidate
/// due now, which the next tick's candidate pass settles — never the tick
/// that discovered it. A finished halo leaves the queue with the cursor
/// reset, mirroring Go `runFarmlandMoistureRescans` and `pop`.
pub(super) fn run_rescans(
    schedule: &mut FarmlandSchedule,
    ctx: &mut TickContext<'_>,
    scope: &BTreeSet<ChunkKey>,
    now: u64,
) {
    schedule.rescans.drop_out_of_scope(scope);
    while !schedule.rescans.pending.is_empty() {
        let key = schedule.rescans.pending[0];
        while schedule.rescans.cursor < RESCAN_CELLS {
            // The read meter gates the cursor: a refused charge leaves the
            // halo at its cursor for the next tick.
            if ctx.charge(WorkKind::FarmlandReads, 1).is_err() {
                return;
            }
            let Some(pos) = rescan_position(key, schedule.rescans.cursor) else {
                // A position the cursor arithmetic cannot represent is
                // skipped rather than wrapped into another chunk; the cell
                // cannot be read, so it charges nothing.
                schedule.rescans.cursor += 1;
                continue;
            };
            schedule.rescans.cursor += 1;
            let block = ctx.read().block(key.dimension, pos);
            let Some(block) = block else {
                continue;
            };
            if !is_farmland(block) {
                continue;
            }
            let farmland_key = ChunkKey {
                dimension: key.dimension,
                pos: chunk_of(pos),
            };
            if scope.contains(&farmland_key) {
                schedule.candidates[dimension_slot(key.dimension)].insert(farmland_key, pos, now);
            }
        }
        schedule.rescans.pop();
    }
}
/// World position of one halo cell by cursor, mirroring Go
/// `farmlandMoistureRescanPosition`: x fastest, then z, then y from the world
/// floor, with the halo starting radius cells before the chunk origin.
/// Overflowing arithmetic reads as no position rather than wrapping into
/// another chunk.
pub(super) fn rescan_position(key: ChunkKey, cursor: usize) -> Option<BlockPos> {
    let x = (cursor % RESCAN_SIDE) as i32;
    let z = ((cursor / RESCAN_SIDE) % RESCAN_SIDE) as i32;
    let y = (cursor / (RESCAN_SIDE * RESCAN_SIDE)) as i32;
    Some(BlockPos::new(
        key.pos
            .x()
            .checked_mul(SECTION_SIZE)?
            .checked_sub(WET_RADIUS)?
            .checked_add(x)?,
        WORLD_MIN_Y.checked_add(y)?,
        key.pos
            .z()
            .checked_mul(SECTION_SIZE)?
            .checked_sub(WET_RADIUS)?
            .checked_add(z)?,
    ))
}
