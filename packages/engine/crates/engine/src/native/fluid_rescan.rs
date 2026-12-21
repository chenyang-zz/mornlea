use crate::native::contracts::KernelError;
use crate::native::contracts::fluid::{FluidRescanWorld, RescanRange, RescanSectionOutcome};

pub fn scan_rescan_section<W, F>(
    world: &W,
    section: usize,
    range: RescanRange,
    emit: F,
) -> Result<RescanSectionOutcome, KernelError>
where
    W: FluidRescanWorld + ?Sized,
    F: FnMut([i32; 3]),
{
    crate::fluid_rescan::scan_rescan_section(world, section, range, emit)
}
