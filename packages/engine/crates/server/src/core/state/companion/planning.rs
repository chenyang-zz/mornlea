use super::*;

impl AuthorityState {
    /// Installs the immutable configured companion chat address book.
    ///
    /// At most four id/name pairs, validated atomically: duplicates or an
    /// over-count refuses everything. Configuration is allowed only before
    /// the first tick with no staged chat or task activity; an explicit
    /// empty configuration freezes the same way. Repeating the identical
    /// configuration is idempotent, while any later differing configuration
    /// is refused. It may run after login before the first tick.
    pub fn configure_companion_chat(
        &mut self,
        definitions: &[(CompanionId, CompanionName)],
    ) -> Result<(), ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if self.companion.chat.ever_configured
            && self.companion.chat.same_configuration(definitions)
        {
            return Ok(());
        }
        let sealed = self.next_tick != 0
            || !self.companion.chat_queue.is_empty()
            || self.companion.chat.has_activity()
            || self.companion.chat.ever_configured;
        if sealed {
            return Err(ServerError::InvalidInput {
                field: "companion_chat_config",
            });
        }
        self.companion.chat.apply_configuration(definitions)
    }

    /// Clones the bounded queue view for one configured companion.
    pub fn companion_chat_queue(&self, id: CompanionId) -> Option<CompanionChatQueueView> {
        self.companion.chat.queue_view(id)
    }

    /// Slot generation for dialogue dispatch when no current task is held.
    pub fn companion_chat_generation(&self, id: CompanionId) -> Option<u64> {
        self.companion.chat.slot_generation(id)
    }

    /// Publishes one companion speech line as a broadcast chat fact.
    ///
    /// Expression-plane only: does not mutate tasks, FIFO, path, or world.
    /// The issuer names the chat envelope; the companion speaks the line.
    pub fn publish_companion_speech(
        &mut self,
        companion: CompanionId,
        line: &str,
        issuer: &CompanionChatIssuer,
    ) -> Result<(), ServerError> {
        let text = domain::SpeechText::try_from_canonical(line.to_owned()).map_err(|_| {
            ServerError::InvalidInput {
                field: "dialogue_line",
            }
        })?;
        let speaker = self
            .companion
            .chat
            .speaker(companion)
            .ok_or(ServerError::InvalidInput {
                field: "companion_speech",
            })?;
        self.companion.chat.push_decided(DecidedChatFact::broadcast(
            issuer.player_id,
            issuer.player_name.clone(),
            ChatBody::Speech {
                companion: speaker,
                text,
            },
        ))
    }

    /// Takes the current queued task into planning, returning it exactly once.
    ///
    /// Only a current `Queued` task with a live `Active` companion actor
    /// promotes to `Planning`. The returned receipt keeps the original
    /// generation, command, captured issuer, and source tick for the
    /// caller's planning snapshot and dispatch; no network or model work
    /// happens here.
    pub fn take_companion_chat_planning(
        &mut self,
        id: CompanionId,
    ) -> Result<Option<CompanionChatTask>, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        let live = self.residents.actors.iter().any(|actor| {
            actor.key == ActorKey::Companion(id) && actor.lifecycle == ActorLifecycle::Active
        });
        if !live {
            return Ok(None);
        }
        Ok(self.companion.chat.take_queued_for_planning(id))
    }

    /// Installs an already validated agent plan onto a planning chat task.
    ///
    /// Requires a configured companion with a current `Planning` task of the
    /// same generation, a live `Active` companion actor, and an existing
    /// companion runtime; stale or duplicate installs return `false` without
    /// mutation. The public plan is revalidated through `AgentPlan::try_new`
    /// before any mutation, and the input must already be PlanHost validated:
    /// provenance and reachability validation stay the caller's obligation.
    /// On success the task runs with the checked plan, the runtime records
    /// the generation and the mapped stored task (the provider-owned attempt
    /// is left unchanged), and the original captured issuer and command emit
    /// a broadcast started fact. No model, deadline, or task-runner policy is
    /// invented here and the storage wire format is unchanged.
    ///
    /// Test fixture seam only: it installs no task runner and stamps no
    /// deadline, so a task installed here never moves or expires. Production
    /// installs go through [`Self::install_companion_chat_plan_with_timeout`]
    /// with the startup-frozen timeout. It compiles only for this crate's
    /// unit tests and for integration tests through the `test-support`
    /// feature, never into a production build.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_companion_chat_plan(
        &mut self,
        id: CompanionId,
        generation: u64,
        plan: AgentPlan,
    ) -> Result<bool, ServerError> {
        self.install_companion_chat_plan_inner(id, generation, plan, None)
    }

    /// Installs a validated plan and stamps the task deadline at Running
    /// entry from the timeout frozen at startup: the entry world time
    /// plus the minutes converted at 1200 ticks per minute, with a
    /// follow-tail plan keeping the zero exemption. This is the only
    /// install the runtime assembly drives; the runner state starts here.
    pub fn install_companion_chat_plan_with_timeout(
        &mut self,
        id: CompanionId,
        generation: u64,
        plan: AgentPlan,
        timeout: super::super::super::companion_runner::TaskTimeoutMinutes,
    ) -> Result<bool, ServerError> {
        self.install_companion_chat_plan_inner(id, generation, plan, Some(timeout.get()))
    }

    pub(in super::super) fn install_companion_chat_plan_inner(
        &mut self,
        id: CompanionId,
        generation: u64,
        plan: AgentPlan,
        timeout_minutes: Option<u32>,
    ) -> Result<bool, ServerError> {
        if self.phase != ServerPhase::Running {
            return Err(ServerError::InvalidState { phase: self.phase });
        }
        if !self.companion.chat.is_configured(id) {
            return Ok(false);
        }
        if self
            .companion
            .chat
            .peek_installable(id, generation)
            .is_none()
        {
            return Ok(false);
        }
        if !self.residents.actors.iter().any(|actor| {
            actor.key == ActorKey::Companion(id) && actor.lifecycle == ActorLifecycle::Active
        }) {
            return Ok(false);
        }
        if !matches!(
            self.residents.runtimes.get(&ActorKey::Companion(id)),
            Some(runtime) if matches!(runtime.aux, ActorAux::Companion { .. })
        ) {
            return Ok(false);
        }
        let checked = AgentPlan::try_new(plan.summary.clone(), plan.steps.clone())?;
        // The start tick reads the settled world clock the expiry check
        // reads, so stamping and expiry can never disagree. It is read
        // before any reservation or commit, so a failed read leaves the
        // task, the chat record and the lifecycle quota untouched.
        let start_tick = self.settled_read()?.world_time();
        self.reserve_chat_lifecycle_slot()?;
        let Some(installed) = self
            .companion
            .chat
            .commit_install(id, generation, checked.clone())
        else {
            return Ok(false);
        };
        let deadline_ticks = timeout_minutes.map(|minutes| {
            super::super::super::companion_runner::task_deadline_ticks(
                start_tick,
                minutes,
                super::super::super::companion_runner::plan_follow_tail(&checked.steps),
            )
        });
        let stored = Self::map_chat_plan_to_stored(
            &checked,
            &installed.command,
            start_tick,
            deadline_ticks.unwrap_or(0),
        );
        if deadline_ticks.is_some() {
            self.companion.runners.insert(
                id,
                TaskRunner::installed(generation, deadline_ticks.unwrap_or(0)),
            );
        }
        if let Some(runtime) = self.residents.runtimes.get_mut(&ActorKey::Companion(id))
            && let ActorAux::Companion {
                generation: current,
                task: running,
                ..
            } = &mut runtime.aux
        {
            *current = generation;
            *running = stored;
        }
        let companion = self
            .companion
            .chat
            .speaker(id)
            .expect("configured companion has a speaker");
        self.companion
            .chat
            .push_decided(DecidedChatFact::broadcast(
                installed.issuer.player_id,
                installed.issuer.player_name,
                ChatBody::Task {
                    companion,
                    command: installed.command,
                    state: TaskState::Started,
                },
            ))?;
        self.companion.chat.reserve_external_lifecycle()?;
        Ok(true)
    }
}
