use super::*;

impl AuthorityState {
    /// Converts a stored running task's steps back to checked plan
    /// steps for the runner, in their original order and positions, so
    /// the stored step index keeps naming the same step for any step
    /// mix, mine and place steps included; unknown kinds are skipped
    /// rather than invented.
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
                    block: Self::plan_block_from_stored_id(block)?,
                }),
                StoredPlanStep::Follow(player_id) => Some(PlanStep::Follow {
                    player_id: PlayerId::try_from_bytes(player_id.to_bytes()).ok()?,
                }),
            })
            .collect()
    }

    /// Reverse of the place-block table: the stored block id back to
    /// the checked plan block. Ids outside the table have no plan
    /// form, matching the forward table's closed registry.
    pub(in super::super) fn plan_block_from_stored_id(block: u16) -> Option<PlanBlock> {
        Some(match block {
            21 => PlanBlock::Brick,
            11 => PlanBlock::Chest,
            24 => PlanBlock::Clay,
            13 => PlanBlock::Cobblestone,
            3 => PlanBlock::Dirt,
            9 => PlanBlock::Furnace,
            20 => PlanBlock::Glass,
            4 => PlanBlock::Grass,
            16 => PlanBlock::Gravel,
            10 => PlanBlock::IronBlock,
            19 => PlanBlock::Leaves,
            12 => PlanBlock::LightBlock,
            26 => PlanBlock::MossyCobblestone,
            17 => PlanBlock::OakLog,
            18 => PlanBlock::OakPlanks,
            23 => PlanBlock::RoofTile,
            15 => PlanBlock::Sand,
            14 => PlanBlock::SmoothStone,
            25 => PlanBlock::SnowBlock,
            2 => PlanBlock::Stone,
            6 => PlanBlock::StoneBrick,
            22 => PlanBlock::WhiteWool,
            45 => PlanBlock::Workbench,
            _ => return None,
        })
    }

    /// Finishes a chat task with a terminal lifecycle state.
    ///
    /// Only completed and timed-out finish a `Running` task while failed
    /// finishes a `Planning` or `Running` task; any other state is refused
    /// before mutation and stale generations return `false`. The original
    /// captured issuer and command emit the terminal broadcast even when the
    /// issuer has since retired. Success clears the current task, this
    /// companion's held controls, path, mining target and progress, running
    /// task state, and already queued action envelopes, while the pending
    /// FIFO is preserved for the next tick's promotion. No deadline policy
    /// or model outcome is fabricated here.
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
        // Unlike install, the terminal hook needs no live companion actor or
        // runtime: a matching phase and generation terminates the current
        // task, emits the original issuer fact, and clears whatever runtime
        // is still present on a best-effort basis.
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

    /// Reserves one external lifecycle fact slot before any task mutation.
    ///
    /// Checks the four-fact quota, the decided buffer ceiling for the already
    /// staged chat plus the new fact, and the event-id headroom for the same
    /// bound. Stale or invalid callers never reach this reservation, so they
    /// consume no quota.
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

    /// Maps a checked agent plan into the stored companion task shape.
    ///
    /// Go-to, mine, place, and terminal-follow steps become stored kinds
    /// 1..4 through the shared place-block table. The caller stamps the
    /// deadline: the install seam without timeout minutes keeps zero,
    /// the runner seam passes the Running-entry deadline.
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

    /// Clears one companion's terminal-scoped runtime and queued envelopes.
    ///
    /// Reuses the stop-scoped clearing, then records the exact terminal
    /// stored task state and failure reason: completed and timed-out keep a
    /// zero reason while each closed failure maps to its stored reason.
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
