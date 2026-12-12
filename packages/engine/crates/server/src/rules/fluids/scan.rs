use super::*;

pub(super) struct RescanInput {
    dense: Vec<[u16; SECTION_CELLS]>,
    skirt: Box<[[u16; 384]; 68]>,
    metadata: [Option<u16>; 216],
}
impl RescanInput {
    pub(super) fn new() -> Self {
        Self {
            dense: vec![[0; SECTION_CELLS]; WORLD_SECTIONS],
            skirt: Box::new([[BARRIER; 384]; 68]),
            metadata: [None; 216],
        }
    }

    pub(super) fn capture(
        &mut self,
        view: &crate::core::state::AuthorityReadView<'_>,
        key: ChunkKey,
    ) -> Result<RescanView<'_>, ServerError> {
        let center = view.ready_blocks(key).ok_or(ServerError::Internal {
            invariant: "missing rescan center",
        })?;
        let cx = key.pos.x();
        let cz = key.pos.z();
        let offsets = [
            (0, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ];
        for (chunk, (dx, dz)) in offsets.into_iter().enumerate() {
            let neighbor = view.ready_blocks(ChunkKey {
                dimension: key.dimension,
                pos: ChunkPos::new(cx + dx, cz + dz),
            });
            for section in 0..WORLD_SECTIONS {
                self.metadata[chunk * WORLD_SECTIONS + section] = match neighbor {
                    Some(blocks) => blocks.uniform_section(section),
                    None => Some(BARRIER),
                };
            }
        }
        for (section, cells) in self.dense.iter_mut().enumerate() {
            if self.metadata[section].is_none() {
                center.copy_section(section, cells);
            }
        }
        for (index, column) in self.skirt.iter_mut().enumerate() {
            let t = (index % 16) as i32;
            let (dx, dz) = match index {
                0..16 => (-1, t),
                16..32 => (16, t),
                32..48 => (t, -1),
                48..64 => (t, 16),
                _ => [(-1, -1), (16, -1), (-1, 16), (16, 16)][index - 64],
            };
            let x = cx * SECTION_SIZE + dx;
            let z = cz * SECTION_SIZE + dz;
            let Some(neighbor) = view.ready_blocks(ChunkKey {
                dimension: key.dimension,
                pos: ChunkPos::new(x >> 4, z >> 4),
            }) else {
                column.fill(BARRIER);
                continue;
            };
            for (row, block) in column.iter_mut().enumerate() {
                *block = neighbor
                    .block(BlockPos::new(x, WORLD_MIN_Y + row as i32, z))
                    .unwrap_or(BARRIER);
            }
        }
        let sections = std::array::from_fn(|i| match self.metadata[i] {
            Some(id) => RescanSection::Uniform(id),
            None => RescanSection::Dense(&self.dense[i]),
        });
        RescanView::try_new(sections, &self.skirt, &self.metadata, [cx, cz]).map_err(rescan_error)
    }
}
/// Reports whether every staged cell of a section reads the same, with
/// unobserved cells counting as sealed. Only a section scanned from its first
/// cell can shortcut: a resumed cursor cannot certify the cells before it.
pub(super) fn is_uniform_section(
    view: &crate::core::state::AuthorityReadView<'_>,
    work: &RescanWork,
) -> bool {
    if work.next_cell != 0 {
        return false;
    }
    let first = section_cell(view, work, 0);
    (1..SECTION_CELLS).all(|cell| section_cell(view, work, cell) == first)
        && !matches!(first, Some(block) if is_fluid(block))
}
/// Reads one section cell by cursor, following Go's dense `blockIndex` order
/// (`x + z * 16 + y * 256` in `encodeRescanBox`). Out-of-range arithmetic
/// reads as unobserved rather than wrapping into another chunk.
pub(super) fn section_cell(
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
/// Scans one authorized section from `start`, enqueuing each discovered fluid
/// cell plus its observed-air neighbors at `now + delay`. Returns the number
/// of newly queued fluid items.
pub(super) fn scan_section(
    schedule: &mut FluidSchedule,
    view: &crate::core::state::AuthorityReadView<'_>,
    work: &RescanWork,
    start: usize,
    now: u64,
    delay: u64,
) -> usize {
    let due = now.saturating_add(delay);
    let mut enqueued = 0usize;
    for cell in start..SECTION_CELLS {
        let Some(block) = section_cell(view, work, cell) else {
            continue;
        };
        if !is_fluid(block) {
            continue;
        }
        let local_x = (cell % SECTION_SIZE as usize) as i32;
        let local_z = ((cell / SECTION_SIZE as usize) % SECTION_SIZE as usize) as i32;
        let local_y = (cell / (SECTION_SIZE as usize * SECTION_SIZE as usize)) as i32;
        let Some(pos) = section_pos(work, local_x, local_y, local_z) else {
            continue;
        };
        if schedule.enqueue_fluid_checked(work.key, pos, due) {
            enqueued += 1;
        }
        for (dx, dy, dz) in SIX_NEIGHBORS {
            let Some(neighbor) = checked_add_pos(pos, dx, dy, dz) else {
                continue;
            };
            if view.block(work.key.dimension, neighbor) != Some(AIR) {
                continue;
            }
            let key = ChunkKey {
                dimension: work.key.dimension,
                pos: chunk_of(neighbor),
            };
            if schedule.enqueue_fluid_checked(key, neighbor, due) {
                enqueued += 1;
            }
        }
    }
    enqueued
}
/// World position of one section-local cell, or nothing on arithmetic
/// overflow.
pub(super) fn section_pos(work: &RescanWork, x: i32, y: i32, z: i32) -> Option<BlockPos> {
    Some(BlockPos::new(
        work.key.pos.x().checked_mul(SECTION_SIZE)?.checked_add(x)?,
        work.section_y.checked_add(y)?,
        work.key.pos.z().checked_mul(SECTION_SIZE)?.checked_add(z)?,
    ))
}
/// Adds one offset to a world position, or nothing on arithmetic overflow.
pub(super) fn checked_add_pos(pos: BlockPos, dx: i32, dy: i32, dz: i32) -> Option<BlockPos> {
    Some(BlockPos::new(
        pos.x().checked_add(dx)?,
        pos.y().checked_add(dy)?,
        pos.z().checked_add(dz)?,
    ))
}
