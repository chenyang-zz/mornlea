use super::*;

impl AuthorityState {
    pub fn advance_tick(&mut self, work: TickBudget) -> Result<TickPublication, ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        work.validate()?;
        // Providers execute with the pre-bump tick: the reducer reads the
        // current counter as the executing tick, and the bump lands only
        // after it returns, so staged event ticks name the tick the
        // publication carries.
        let publication = super::super::step::reduce_tick(self, work)?;
        self.next_tick = self.next_tick.saturating_add(1);
        Ok(publication)
    }

    /// Validation precedence for the automatic source caller: the ordinary
    /// sticky-failure, Running and budget checks, then live acquisition,
    /// all before any provider is driven.
    pub(crate) fn check_source_tick(&self, work: TickBudget) -> Result<(), ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        work.validate()?;
        self.require_live_chunks(true)
    }

    /// The automatic source tick: the same ordinary validation, the source
    /// reducer threading the private goal book, and the successful counter
    /// bump only after the reducer returns. Errors leave the counter
    /// unchanged and ordinary `advance_tick` semantics untouched.
    pub(crate) fn advance_source_tick(
        &mut self,
        work: TickBudget,
        goals: &mut SourceGoals,
    ) -> Result<TickPublication, ServerError> {
        self.begin_source_tick(work, goals)?.complete()
    }
}
