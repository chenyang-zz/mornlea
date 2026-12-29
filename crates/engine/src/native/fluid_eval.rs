use crate::native::contracts::fluid::{FluidConfig, FluidStepOutput, FluidWorld};

pub fn tick_fluid_cell<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    fast_lava: bool,
) -> FluidStepOutput {
    crate::fluid_eval::tick_fluid_cell(world, pos, fast_lava)
}

pub fn tick_fluid_cell_with_config<W: FluidWorld + ?Sized>(
    world: &mut W,
    pos: [i32; 3],
    config: FluidConfig,
) -> FluidStepOutput {
    crate::fluid_eval::tick_fluid_cell_with_config(world, pos, config)
}
