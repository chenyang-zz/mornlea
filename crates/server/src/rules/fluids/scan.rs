use engine::native::contracts::fluid::FluidRescanWorld;

use super::*;

pub(super) fn is_uniform_section(
    view: &crate::core::state::AuthorityReadView<'_>,
    work: &RescanWork,
) -> bool {
    if work.next_cell != 0 {
        return false;
    }
    let section_index = (work.section_y + 64).checked_div(SECTION_SIZE);
    if let Some(section) = section_index.filter(|&s| (0..WORLD_SECTIONS as i32).contains(&s))
        && AuthorityFluidRescanReader::new(view, work.key)
            .and_then(|reader| reader.section_has_fluid(section as usize))
            == Some(false)
    {
        return true;
    }
    let first = section_cell(view, work, 0);
    (1..SECTION_CELLS).all(|cell| section_cell(view, work, cell) == first)
        && !matches!(first, Some(block) if world::is_fluid(block))
}

fn section_cell(
    view: &crate::core::state::AuthorityReadView<'_>,
    work: &RescanWork,
    cell: usize,
) -> Option<u16> {
    let local_x = (cell % SECTION_SIZE as usize) as i32;
    let local_z = ((cell / SECTION_SIZE as usize) % SECTION_SIZE as usize) as i32;
    let local_y = (cell / (SECTION_SIZE as usize * SECTION_SIZE as usize)) as i32;
    let x = work
        .key
        .pos
        .x()
        .checked_mul(SECTION_SIZE)?
        .checked_add(local_x)?;
    let y = work.section_y.checked_add(local_y)?;
    let z = work
        .key
        .pos
        .z()
        .checked_mul(SECTION_SIZE)?
        .checked_add(local_z)?;
    view.block(work.key.dimension, BlockPos::new(x, y, z))
}

pub(super) fn scan_section(
    schedule: &mut FluidSchedule,
    view: &crate::core::state::AuthorityReadView<'_>,
    work: &RescanWork,
    start: usize,
    now: u64,
    delay: u64,
) -> usize {
    let mut enqueued = 0usize;
    for cell in start..SECTION_CELLS {
        let Some(block) = section_cell(view, work, cell) else {
            continue;
        };
        let Some((kind, due)) = fluid_schedule_for(work.key.dimension, block, now, delay) else {
            continue;
        };
        let local_x = (cell % SECTION_SIZE as usize) as i32;
        let local_z = ((cell / SECTION_SIZE as usize) % SECTION_SIZE as usize) as i32;
        let local_y = (cell / (SECTION_SIZE as usize * SECTION_SIZE as usize)) as i32;
        let Some(pos) = section_pos(work, local_x, local_y, local_z) else {
            continue;
        };
        if schedule.enqueue_fluid_kind_checked(work.key, pos, kind, due) {
            enqueued += 1;
        }
    }
    enqueued
}

fn section_pos(work: &RescanWork, x: i32, y: i32, z: i32) -> Option<BlockPos> {
    Some(BlockPos::new(
        work.key.pos.x().checked_mul(SECTION_SIZE)?.checked_add(x)?,
        work.section_y.checked_add(y)?,
        work.key.pos.z().checked_mul(SECTION_SIZE)?.checked_add(z)?,
    ))
}

pub(super) fn checked_add_pos(pos: BlockPos, dx: i32, dy: i32, dz: i32) -> Option<BlockPos> {
    Some(BlockPos::new(
        pos.x().checked_add(dx)?,
        pos.y().checked_add(dy)?,
        pos.z().checked_add(dz)?,
    ))
}
