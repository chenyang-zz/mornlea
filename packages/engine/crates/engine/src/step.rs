mod edge_backoff;
mod fluid;
mod input;
mod mob;
mod sprint_pose;
mod travel;

pub use fluid::{FluidImmersion, sample_fluid_immersion};
pub use input::movement_target;
pub use mob::step_mob_world;
pub use travel::step_player_world;

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;
