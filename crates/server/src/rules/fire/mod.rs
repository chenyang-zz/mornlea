//! Scheduled regular fire aging, rain extinguishing, neighbor burn-out, and spread.

mod advance;
mod schedule;

pub use advance::advance;
pub use schedule::{FireSchedule, fire_tick_delay};
