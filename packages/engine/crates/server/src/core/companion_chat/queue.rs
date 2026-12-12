use super::*;

impl CompanionChatBook {
    /// Moves the current queued task into planning, returning it exactly once.
    ///
    /// Returns `None` when the companion is unconfigured, has no current
    /// task, or the current task is not queued. The caller owns liveness
    /// gating; the book owns the phase transition and the retained
    /// generation, command, issuer, source tick, and plan.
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

    /// Whether one slot has room for another pending command.
    pub(crate) fn pending_has_capacity(&self, id: CompanionId) -> bool {
        self.slots
            .get(&id)
            .is_some_and(|slot| slot.pending.len() < MAX_PENDING_COMMANDS)
    }

    /// Reserves one pending FIFO entry behind the current task.
    ///
    /// Returns `false` without mutation when the slot already holds
    /// sixteen pending commands. A missing configured slot is a caller
    /// error; FIFO-full is an ordinary refusal.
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

    /// Promotes one pending head per companion that has no current task.
    ///
    /// The generation counter advances under a checked addition before the
    /// head is popped, so exhaustion refuses before any FIFO or current
    /// mutation. The new current task waits in `Queued` for a real planning
    /// take and never pretends to run.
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

    /// Returns the current task when it can be stopped, without mutation.
    ///
    /// A `Running` task is stoppable when its checked installed or restored
    /// plan ends in `Follow`. Restored plans remain in runtime ownership;
    /// a private marker preserves that fact without inventing model text.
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

    /// Clears a stoppable current task, returning the original task facts.
    ///
    /// Returns `None` under the same conditions as [`Self::peek_stoppable`];
    /// the pending FIFO, the generation counter, and every other companion
    /// are untouched.
    pub(crate) fn stop_current(&mut self, id: CompanionId) -> Option<CompanionChatTask> {
        self.peek_stoppable(id)?;
        let slot = self.slots.get_mut(&id)?;
        slot.restored_follow = false;
        slot.current.take()
    }

    /// Whether one companion holds a running task of this generation.
    pub(crate) fn is_running_generation(&self, id: CompanionId, generation: u64) -> bool {
        self.slots.get(&id).is_some_and(|slot| {
            slot.current.as_ref().is_some_and(|current| {
                current.phase == CompanionChatPhase::Running && current.generation == generation
            })
        })
    }

    /// Returns the installable current task without mutation.
    ///
    /// Only a current `Planning` task with a matching generation is
    /// installable; anything else (including unconfigured ids) yields `None`.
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

    /// Marks an installable task running with its checked plan.
    ///
    /// Revalidates the same conditions as [`Self::peek_installable`]; the
    /// pending FIFO, the generation counter, and every other companion are
    /// untouched.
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

    /// Whether one terminal state may finish the current task.
    ///
    /// Completed and timed-out finish only a `Running` task; failed finishes
    /// a `Planning` or `Running` task. Queued tasks never complete or fail
    /// here, and the generation must match.
    fn finishable_phase(phase: CompanionChatPhase, state: TaskState) -> bool {
        match state {
            TaskState::Completed | TaskState::TimedOut => phase == CompanionChatPhase::Running,
            TaskState::Failed(_) => {
                phase == CompanionChatPhase::Planning || phase == CompanionChatPhase::Running
            }
            TaskState::Started | TaskState::Progress | TaskState::Stopped => false,
        }
    }

    /// Returns the finishable current task without mutation.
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

    /// Clears a finishable current task, returning the original task facts.
    ///
    /// Revalidates the same conditions as [`Self::peek_finishable`]; the
    /// pending FIFO, the generation counter, and every other companion are
    /// untouched, so the next tick can promote the pending head.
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
