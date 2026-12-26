use super::*;

impl CompanionChatBook {
    pub(crate) fn take_queued_for_planning(
        &mut self,
        id: CompanionId,
    ) -> Option<CompanionChatTask> {
        let slot = self.slots.get_mut(&id)?;
        let current = slot.current.as_mut()?;
        if current.phase != CompanionChatPhase::Queued {
            return None;
        }
        current.phase = CompanionChatPhase::Planning;
        Some(current.clone())
    }

    pub(crate) fn pending_has_capacity(&self, id: CompanionId) -> bool {
        self.slots
            .get(&id)
            .is_some_and(|slot| slot.pending.len() < MAX_PENDING_COMMANDS)
    }

    pub(crate) fn try_admit(
        &mut self,
        id: CompanionId,
        command: CommandText,
        issuer: CompanionChatIssuer,
        source_tick: u64,
    ) -> Result<bool, ServerError> {
        let slot = self.slots.get_mut(&id).ok_or(ServerError::InvalidInput {
            field: "companion_chat_slot",
        })?;
        if slot.pending.len() >= MAX_PENDING_COMMANDS {
            return Ok(false);
        }
        slot.pending.push_back((command, issuer, source_tick));
        Ok(true)
    }

    pub(crate) fn promote_heads(&mut self) -> Result<(), ServerError> {
        for slot in self.slots.values_mut() {
            if slot.current.is_some() || slot.pending.is_empty() {
                continue;
            }
            let next = slot
                .generation
                .checked_add(1)
                .ok_or(ServerError::Capacity {
                    resource: super::super::contracts::Resource::Commands,
                    limit: usize::MAX,
                    observed: usize::MAX,
                })?;
            let (command, issuer, source_tick) =
                slot.pending.pop_front().expect("checked pending head");
            slot.generation = next;
            slot.restored_follow = false;
            slot.current = Some(CompanionChatTask {
                generation: next,
                command,
                issuer,
                source_tick,
                phase: CompanionChatPhase::Queued,
                plan: None,
            });
        }
        Ok(())
    }

    pub(crate) fn peek_stoppable(&self, id: CompanionId) -> Option<CompanionChatTask> {
        let slot = self.slots.get(&id)?;
        let current = slot.current.as_ref()?;
        if current.phase != CompanionChatPhase::Running {
            return None;
        }
        if !slot.restored_follow
            && !matches!(
                current.plan.as_ref().and_then(|plan| plan.steps.last()),
                Some(PlanStep::Follow { .. })
            )
        {
            return None;
        }
        Some(current.clone())
    }

    pub(crate) fn stop_current(&mut self, id: CompanionId) -> Option<CompanionChatTask> {
        self.peek_stoppable(id)?;
        let slot = self.slots.get_mut(&id)?;
        slot.restored_follow = false;
        slot.current.take()
    }

    pub(crate) fn is_running_generation(&self, id: CompanionId, generation: u64) -> bool {
        self.slots.get(&id).is_some_and(|slot| {
            slot.current.as_ref().is_some_and(|current| {
                current.phase == CompanionChatPhase::Running && current.generation == generation
            })
        })
    }

    pub(crate) fn peek_installable(
        &self,
        id: CompanionId,
        generation: u64,
    ) -> Option<CompanionChatTask> {
        let current = self.slots.get(&id)?.current.as_ref()?;
        if current.phase != CompanionChatPhase::Planning || current.generation != generation {
            return None;
        }
        Some(current.clone())
    }

    pub(crate) fn commit_install(
        &mut self,
        id: CompanionId,
        generation: u64,
        plan: AgentPlan,
    ) -> Option<CompanionChatTask> {
        let slot = self.slots.get_mut(&id)?;
        let current = slot.current.as_mut()?;
        if current.phase != CompanionChatPhase::Planning || current.generation != generation {
            return None;
        }
        current.phase = CompanionChatPhase::Running;
        slot.restored_follow = false;
        current.plan = Some(plan);
        Some(current.clone())
    }

    fn finishable_phase(phase: CompanionChatPhase, state: TaskState) -> bool {
        match state {
            TaskState::Completed | TaskState::TimedOut => phase == CompanionChatPhase::Running,
            TaskState::Failed(_) => {
                phase == CompanionChatPhase::Planning || phase == CompanionChatPhase::Running
            }
            TaskState::Started | TaskState::Progress | TaskState::Stopped => false,
        }
    }

    pub(crate) fn peek_finishable(
        &self,
        id: CompanionId,
        generation: u64,
        state: TaskState,
    ) -> Option<CompanionChatTask> {
        let current = self.slots.get(&id)?.current.as_ref()?;
        if current.generation != generation || !Self::finishable_phase(current.phase, state) {
            return None;
        }
        Some(current.clone())
    }

    pub(crate) fn commit_finish(
        &mut self,
        id: CompanionId,
        generation: u64,
        state: TaskState,
    ) -> Option<CompanionChatTask> {
        self.peek_finishable(id, generation, state)?;
        let slot = self.slots.get_mut(&id)?;
        slot.restored_follow = false;
        slot.current.take()
    }
}
