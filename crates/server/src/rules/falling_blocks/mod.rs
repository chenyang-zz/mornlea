//! Gravity block scheduling, concrete solidification, falling entity motion,
//! landing impacts, and block placement or item drop settlement.

use crate::core::contracts::{PhaseReport, RuleCall, RulePhase, ServerError};
use crate::core::state::TickContext;

mod advance;
mod concrete;
mod impact;
mod landing;
mod schedule;
mod spawn;

pub use advance::{FallingBlockOutcome, advance};
pub use concrete::{concrete_touches_water, settle_changed_concrete_reactions};
pub use schedule::GravitySchedule;

pub fn run(_ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::FallingBlockStep
        || call.actor.is_some()
        || call.command.is_some()
        || call.internal.is_some()
    {
        return Err(ServerError::InvalidInput {
            field: "falling_block_call",
        });
    }
    Ok(PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    })
}
