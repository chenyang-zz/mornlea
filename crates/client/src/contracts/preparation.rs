use super::*;
use crate::preparation::{
    InvalidationReport, PreparationJob, PreparationResult, PreparationTicket, RejectedPreparation,
};

/// The bounded shared preparation port. Implementations never block; a
/// rejected admission returns the complete owned job and issues no ticket,
/// and stale results are counted and released exactly once.
pub trait PreparationPort {
    fn try_submit(&mut self, job: PreparationJob)
    -> Result<PreparationTicket, RejectedPreparation>;
    fn poll_ready(&mut self) -> Option<PreparationResult>;
    fn invalidate(&mut self, epoch: SessionEpoch) -> InvalidationReport;
}
