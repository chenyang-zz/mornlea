use crate::native::contracts::fluid::{FluidStepOutput, FluidWorld};

pub fn tick_fluid_cell<W: FluidWorld + ?Sized>(world: &mut W, pos: [i32; 3]) -> FluidStepOutput {
    crate::fluid_eval::tick_fluid_cell(world, pos)
}
