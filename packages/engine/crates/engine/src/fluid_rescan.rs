use crate::fluid_eval::{WATER_SOURCE, is_fluid, replaceable};
use crate::native::contracts::KernelError;

const SECTIONS_PER_CHUNK: usize = 24;
const SECTION_SIZE: usize = 16;
const WORLD_MIN_Y: i32 = -64;
const SEALED_OFFSETS: [(i32, i32, i32); 5] =
    [(0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)];

pub(crate) fn chunk_meta_index(dx: i32, dz: i32) -> usize {
    match (dx, dz) {
        (0, 0) => 0,
        (-1, -1) => 1,
        (0, -1) => 2,
        (1, -1) => 3,
        (-1, 0) => 4,
        (1, 0) => 5,
        (-1, 1) => 6,
        (0, 1) => 7,
        (1, 1) => 8,
        _ => unreachable!("metadata table covers fixed 3x3 directions"),
    }
}

pub(crate) fn skirt_column(bx: i32, bz: i32) -> usize {
    match (bx, bz) {
        (0, 1..=16) => (bz - 1) as usize,
        (17, 1..=16) => SECTION_SIZE + (bz - 1) as usize,
        (1..=16, 0) => 2 * SECTION_SIZE + (bx - 1) as usize,
        (1..=16, 17) => 3 * SECTION_SIZE + (bx - 1) as usize,
        (0, 0) => 4 * SECTION_SIZE,
        (17, 0) => 4 * SECTION_SIZE + 1,
        (0, 17) => 4 * SECTION_SIZE + 2,
        (17, 17) => 4 * SECTION_SIZE + 3,
        _ => unreachable!("box column must be within 0..=17"),
    }
}

pub(crate) fn section_cell_index(bx: i32, y: i32, bz: i32) -> usize {
    (bx - 1) as usize
        + (bz - 1) as usize * SECTION_SIZE
        + y as usize % SECTION_SIZE * SECTION_SIZE * SECTION_SIZE
}

pub(crate) fn box_to_world(center: [i32; 2], bx: i32, y: i32, bz: i32) -> [i32; 3] {
    [
        center[0] * SECTION_SIZE as i32 + bx - 1,
        y + WORLD_MIN_Y,
        center[1] * SECTION_SIZE as i32 + bz - 1,
    ]
}

pub(crate) trait RescanSource {
    fn cell(&self, bx: i32, y: i32, bz: i32) -> Result<u16, KernelError>;
    fn section_uniform(&self, section: usize) -> Option<u16>;
    fn meta_uniform(&self, dx: i32, dz: i32, section: usize) -> Option<u16>;
    fn position(&self, bx: i32, y: i32, bz: i32) -> [i32; 3];

    fn source_is_fixed_point(&self, bx: i32, y: i32, bz: i32) -> Result<bool, KernelError> {
        for &(dx, dy, dz) in &SEALED_OFFSETS {
            if replaceable(self.cell(bx + dx, y + dy, bz + dz)?, 1) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn section_is_fixed_point(&self, section: usize) -> Result<bool, KernelError> {
        let below_is_unreplaceable = section == 0
            || matches!(
                self.section_uniform(section - 1),
                Some(id) if !replaceable(id, 1)
            );
        if !below_is_unreplaceable {
            return Ok(false);
        }
        for &(dx, dz) in &[(1, 0), (-1, 0), (0, 1), (0, -1)] {
            match self.meta_uniform(dx, dz, section) {
                Some(id) if !replaceable(id, 1) => {}
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
}

pub(crate) fn rescan_scan<S, F>(
    source: &S,
    span: (usize, usize, usize, usize),
    start_section: usize,
    budget: u32,
    sink: &mut F,
) -> Result<(u64, bool, usize), KernelError>
where
    S: RescanSource,
    F: FnMut([i32; 3]),
{
    let (x0, x1, z0, z1) = span;
    let mut spent: u64 = 0;
    let budget = u64::from(budget);
    let mut done = true;
    let mut section = start_section;
    while section < SECTIONS_PER_CHUNK {
        if spent >= budget {
            done = false;
            break;
        }
        if let Some(id) = source.section_uniform(section) {
            if !is_fluid(id) {
                spent += 1;
                section += 1;
                continue;
            }
            if id == WATER_SOURCE && source.section_is_fixed_point(section)? {
                spent += 1;
                section += 1;
                continue;
            }
        }
        for y16 in 0..SECTION_SIZE {
            let y = (section * SECTION_SIZE + y16) as i32;
            for bz in z0..=z1 {
                for bx in x0..=x1 {
                    spent += 1;
                    let id = source.cell(bx as i32, y, bz as i32)?;
                    if !is_fluid(id) {
                        continue;
                    }
                    if id == WATER_SOURCE
                        && source.source_is_fixed_point(bx as i32, y, bz as i32)?
                    {
                        continue;
                    }
                    sink(source.position(bx as i32, y, bz as i32));
                }
            }
        }
        section += 1;
    }
    debug_assert!(spent <= u32::MAX as u64);
    Ok((spent, done, section))
}

#[cfg(test)]
#[path = "fluid_rescan_tests.rs"]
mod tests;
