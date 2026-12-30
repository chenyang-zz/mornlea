use crate::native::contracts::KernelError;
use crate::native::contracts::fluid::{
    FluidBlockInfo, FluidDirection, FluidKind, FluidRescanWorld, RescanRange, RescanSectionOutcome,
};

const SECTIONS_PER_CHUNK: usize = 24;
const SECTION_EDGE: u8 = 16;
const SEALED_OFFSETS: [(FluidDirection, i32, i32, i32); 5] = [
    (FluidDirection::Down, 0, -1, 0),
    (FluidDirection::East, 1, 0, 0),
    (FluidDirection::West, -1, 0, 0),
    (FluidDirection::South, 0, 0, 1),
    (FluidDirection::North, 0, 0, -1),
];
const HORIZONTAL_CHUNKS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

pub(crate) fn scan_rescan_section<W, F>(
    world: &W,
    section: usize,
    range: RescanRange,
    mut emit: F,
) -> Result<RescanSectionOutcome, KernelError>
where
    W: FluidRescanWorld + ?Sized,
    F: FnMut([i32; 3]),
{
    if section >= SECTIONS_PER_CHUNK
        || range.x0 > range.x1
        || range.x1 >= SECTION_EDGE
        || range.z0 > range.z1
        || range.z1 >= SECTION_EDGE
    {
        return Err(KernelError::InvalidInput);
    }
    if matches!(world.section_uniform(section), Some(info) if !info.is_fluid())
        || world.section_has_fluid(section) == Some(false)
    {
        return Ok(RescanSectionOutcome {
            spent: 1,
            emitted: 0,
        });
    }
    if let Some(info) = world.section_uniform(section)
        && info.is_source()
        && let Some(kind) = info.fluid_kind()
        && section_is_fixed_point(world, section, kind)
    {
        return Ok(RescanSectionOutcome {
            spent: 1,
            emitted: 0,
        });
    }
    let area = (u32::from(range.x1) - u32::from(range.x0) + 1)
        * (u32::from(range.z1) - u32::from(range.z0) + 1);
    let spent = area * u32::from(SECTION_EDGE);
    let mut emitted = 0_usize;
    for ly in 0..i32::from(SECTION_EDGE) {
        let y = (section * usize::from(SECTION_EDGE)) as i32 + ly;
        for lz in i32::from(range.z0)..=i32::from(range.z1) {
            for lx in i32::from(range.x0)..=i32::from(range.x1) {
                let info = world.cell_info(lx, y, lz);
                let Some(kind) = info.fluid_kind() else {
                    continue;
                };
                if info.is_source() && source_is_fixed_point(world, info, lx, y, lz, kind) {
                    continue;
                }
                emit(world.world_pos(lx, y, lz));
                emitted += 1;
            }
        }
    }
    Ok(RescanSectionOutcome { spent, emitted })
}

fn neighbor_seals_fluid(info: FluidBlockInfo, kind: FluidKind, check_spread: bool) -> bool {
    match kind {
        FluidKind::Water => !check_spread || !info.is_source_spread_target(kind),
        FluidKind::Lava => {
            (!check_spread || !info.is_source_spread_target(kind))
                && !info.is_water()
                && !info.lava_catalyst
        }
    }
}

fn source_is_fixed_point<W: FluidRescanWorld + ?Sized>(
    world: &W,
    info: FluidBlockInfo,
    lx: i32,
    y: i32,
    lz: i32,
    kind: FluidKind,
) -> bool {
    for (dir, dx, dy, dz) in SEALED_OFFSETS {
        let neighbor = world.cell_info(lx + dx, y + dy, lz + dz);
        if kind == FluidKind::Lava && (neighbor.is_water() || neighbor.lava_catalyst) {
            return false;
        }
        if info.occludes_face(dir) {
            continue;
        }
        if !neighbor.occludes_face(dir.opposite()) && neighbor.is_source_spread_target(kind) {
            return false;
        }
    }
    if kind == FluidKind::Lava {
        let above = world.cell_info(lx, y + 1, lz);
        if !neighbor_seals_fluid(above, kind, false) {
            return false;
        }
    }
    true
}

fn section_is_fixed_point<W: FluidRescanWorld + ?Sized>(
    world: &W,
    section: usize,
    kind: FluidKind,
) -> bool {
    let below_sealed = section == 0
        || matches!(
            world.section_uniform(section - 1),
            Some(info) if neighbor_seals_fluid(info, kind, true)
        );
    if !below_sealed {
        return false;
    }
    if kind == FluidKind::Lava {
        let above_sealed = section + 1 >= SECTIONS_PER_CHUNK
            || matches!(
                world.section_uniform(section + 1),
                Some(info) if neighbor_seals_fluid(info, kind, false)
            );
        if !above_sealed {
            return false;
        }
    }
    HORIZONTAL_CHUNKS.iter().all(|&(dx, dz)| {
        matches!(
            world.neighbor_section_uniform(dx, dz, section),
            Some(info) if neighbor_seals_fluid(info, kind, true)
        )
    })
}

#[cfg(test)]
#[path = "fluid_rescan_tests.rs"]
mod tests;
