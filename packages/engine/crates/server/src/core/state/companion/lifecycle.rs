use super::*;

impl AuthorityState {
    pub(in super::super) fn stored_plan_steps(task: &StoredCompanionTask) -> Vec<PlanStep> {
        task.plan_steps
            .iter()
            .filter_map(|step| match *step {
                StoredPlanStep::GoTo(target) => Some(PlanStep::GoTo {
                    x: target.x(),
                    y: target.y(),
                    z: target.z(),
                }),
                StoredPlanStep::Mine(target) => Some(PlanStep::Mine {
                    x: target.x(),
                    y: target.y(),
                    z: target.z(),
                }),
                StoredPlanStep::Place { target, block } => Some(PlanStep::Place {
                    x: target.x(),
                    y: target.y(),
                    z: target.z(),
                    block: PlanBlock::from_block_id(block)?,
                }),
                StoredPlanStep::Follow(player_id) => Some(PlanStep::Follow {
                    player_id: PlayerId::try_from_bytes(player_id.to_bytes()).ok()?,
                }),
            })
            .collect()
    }

    /// Finishes a matching-generation task with a terminal state (`Completed`/`TimedOut` require
    /// `Running`; `Failed` accepts `Planning` or `Running`), clearing runtime state while preserving pending FIFO.
    pub fn finish_companion_chat_task(
        &mut self,
        id: CompanionId,
        generation: u64,
        state: TaskState,
    ) -> Result<bool, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        match state {
            TaskState::Completed | TaskState::TimedOut | TaskState::Failed(_) => {}
            TaskState::Started | TaskState::Progress | TaskState::Stopped => {
                return Err(ServerError::InvalidInput {
                    field: "companion_chat_state",
                });
            }
        }
        if !self.companion.chat.is_configured(id) {
            return Ok(false);
        }
        if self
            .companion
            .chat
            .peek_finishable(id, generation, state)
            .is_none()
        {
            return Ok(false);
        }
        self.reserve_chat_lifecycle_slot()?;
        let Some(finished) = self.companion.chat.commit_finish(id, generation, state) else {
            return Ok(false);
        };
        self.companion.runners.remove(&id);
        self.clear_finished_companion_runtime(id, state);
        let companion = self
            .companion
            .chat
            .speaker(id)
            .expect("configured companion has a speaker");
        self.companion
            .chat
            .push_decided(DecidedChatFact::broadcast(
                finished.issuer.player_id,
                finished.issuer.player_name,
                ChatBody::Task {
                    companion,
                    command: finished.command,
                    state,
                },
            ))?;
        self.companion.chat.reserve_external_lifecycle()?;
        Ok(true)
    }

    pub(in super::super) fn reserve_chat_lifecycle_slot(&self) -> Result<(), ServerError> {
        if self.companion.chat.external_lifecycle_used() >= MAX_EXTERNAL_LIFECYCLE {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: MAX_EXTERNAL_LIFECYCLE,
                observed: self.companion.chat.external_lifecycle_used() + 1,
            });
        }
        let staged = self.companion.chat_queue.len();
        let decided = self.companion.chat.decided.len();
        let total = decided
            .checked_add(staged)
            .and_then(|pending| pending.checked_add(1))
            .ok_or(ServerError::Capacity {
                resource: Resource::Commands,
                limit: MAX_DECIDED_FACTS,
                observed: usize::MAX,
            })?;
        if total > MAX_DECIDED_FACTS {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: MAX_DECIDED_FACTS,
                observed: total,
            });
        }
        let usable = u64::MAX.saturating_sub(self.companion.next_chat_event_id);
        if (total as u64) > usable {
            return Err(ServerError::Capacity {
                resource: Resource::Commands,
                limit: usize::MAX,
                observed: usize::MAX,
            });
        }
        Ok(())
    }

    pub(in super::super) fn map_chat_plan_to_stored(
        plan: &AgentPlan,
        command: &CommandText,
        start_tick: u64,
        deadline_ticks: u64,
    ) -> StoredCompanionTask {
        let steps = plan
            .steps
            .iter()
            .map(|step| match step {
                PlanStep::GoTo { x, y, z } => StoredPlanStep::GoTo(BlockPos::new(*x, *y, *z)),
                PlanStep::Mine { x, y, z } => StoredPlanStep::Mine(BlockPos::new(*x, *y, *z)),
                PlanStep::Place { x, y, z, block } => StoredPlanStep::Place {
                    target: BlockPos::new(*x, *y, *z),
                    block: super::super::super::companion_runner::plan_block_id(*block),
                },
                PlanStep::Follow { player_id } => {
                    StoredPlanStep::Follow(StoredPlayerId::from_bytes(player_id.bytes()))
                }
            })
            .collect();
        StoredCompanionTask {
            command: command.as_str().to_owned(),
            plan_steps: steps,
            step_index: 0,
            state: COMPANION_TASK_RUNNING,
            start_tick,
            deadline_ticks,
            fail_reason: 0,
        }
    }

    pub(in super::super) fn clear_finished_companion_runtime(
        &mut self,
        id: CompanionId,
        state: TaskState,
    ) {
        self.clear_stopped_companion_runtime(id);
        let (stored_state, fail_reason) = match state {
            TaskState::Completed => (COMPANION_TASK_COMPLETED, COMPANION_TASK_FAIL_NONE),
            TaskState::TimedOut => (COMPANION_TASK_TIMED_OUT, COMPANION_TASK_FAIL_NONE),
            TaskState::Failed(TaskFailure::PlannerUnavailable) => (
                COMPANION_TASK_FAILED,
                COMPANION_TASK_FAIL_PLANNER_UNAVAILABLE,
            ),
            TaskState::Failed(TaskFailure::InvalidPlan) => {
                (COMPANION_TASK_FAILED, COMPANION_TASK_FAIL_INVALID_PLAN)
            }
            TaskState::Failed(TaskFailure::PathUnreachable) => {
                (COMPANION_TASK_FAILED, COMPANION_TASK_FAIL_PATH_UNREACHABLE)
            }
            TaskState::Failed(TaskFailure::WorldChanged) => {
                (COMPANION_TASK_FAILED, COMPANION_TASK_FAIL_WORLD_CHANGED)
            }
            TaskState::Failed(TaskFailure::InventoryFull) => {
                (COMPANION_TASK_FAILED, COMPANION_TASK_FAIL_INVENTORY_FULL)
            }
            TaskState::Started | TaskState::Progress | TaskState::Stopped => {
                unreachable!("terminal state validated above")
            }
        };
        if let Some(runtime) = self.residents.runtimes.get_mut(&ActorKey::Companion(id))
            && let ActorAux::Companion { task, .. } = &mut runtime.aux
        {
            task.state = stored_state;
            task.fail_reason = fail_reason;
        }
    }
}
