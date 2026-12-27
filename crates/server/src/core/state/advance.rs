use super::super::step::{self, TickMode};
use super::*;

impl AuthorityState {
    pub fn advance_tick(&mut self, work: TickBudget) -> Result<TickPublication, ServerError> {
        let publication = step::reduce_tick(self, work)?;
        self.next_tick = self.next_tick.saturating_add(1);
        Ok(publication)
    }

    pub(crate) fn check_source_tick(&self, work: TickBudget) -> Result<(), ServerError> {
        TickMode::Running.validate(self, work)?;
        self.require_live_chunks(true)
    }

    pub(crate) fn advance_source_tick(
        &mut self,
        work: TickBudget,
        goals: &mut SourceGoals,
    ) -> Result<TickPublication, ServerError> {
        self.begin_source_tick(work, goals)?.complete()
    }
}

impl<'a> TickContext<'a> {
    pub(crate) fn push_system_chat(
        &mut self,
        session: SessionKey,
        message: &str,
    ) -> Result<(), ServerError> {
        self.authority.push_system_chat(session, message)
    }
}
